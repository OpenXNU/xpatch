use crate::cache::jumps;
use crate::commands::{Commands, parse_commands, segment_content};
use crate::dyld_info;
use crate::exceptions::{ExceptionTable, Tables};
use crate::fat::arm64_part;
use crate::fixups::{self, Fixup};
use crate::init;
use crate::lazy::LazyLibrary;
use crate::linkage::{FileKind, Linkage};
use crate::memory::Places;
use crate::objc::ObjC;
use crate::shared_types::SharedType;
use crate::swift::{self, Swift};
use crate::symbols;
use crate::symbols::{Reexport, is_made_by_linker};
use crate::thread_vars::ThreadVars;
use object::LittleEndian;
use object::macho::{self, MachHeader64};
use object::read::macho::MachHeader;
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

const CHECK_STACK: &str = "__chkstk_darwin";
const INSN_BYTES: usize = 4;
pub(crate) const MAIN: &str = "main";

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MachoError {
    #[error("invalid Mach-O file: {0}")]
    Format(#[from] object::Error),
    #[error("{0}")]
    Invalid(String),
}

impl MachoError {
    #[must_use]
    pub fn invalid(reason: impl Into<String>) -> Self {
        Self::Invalid(reason.into())
    }
}

#[derive(Debug, Clone)]
pub struct Segment {
    pub name: String,
    pub vmaddr: u64,
    pub vmsize: u64,
    pub fileoff: u64,
    pub filesize: u64,
    pub writable: bool,
    pub content: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct Section {
    pub segname: String,
    pub sectname: String,
    pub addr: u64,
    pub size: u64,
    pub align: u64,
    pub offset: u32,
    pub flags: u32,
    pub reserved1: u32,
    pub reserved2: u32,
}

impl Section {
    #[must_use]
    pub fn kind(&self) -> macho::SectionType {
        macho::SectionFlags(self.flags).typ()
    }

    /// Whether the section contains functions of the library, and not only stubs.
    #[must_use]
    pub fn has_functions(&self) -> bool {
        self.flags & macho::S_ATTR_PURE_INSTRUCTIONS.0 != 0
            && self.kind() == macho::S_REGULAR
            && !is_made_by_linker(&self.sectname)
    }
}

#[derive(Debug, Clone)]
pub struct Image {
    pub segments: Vec<Segment>,
    pub sections: Vec<Section>,
    pub(crate) segment_places: Places,
    pub(crate) section_places: Places,
    pub text_addr: u64,
    pub text_size: u64,
    pub functions: Vec<u64>,
    /// Where data between the functions starts, like jump tables.
    pub constants: BTreeSet<u64>,
    pub exports: BTreeMap<String, u64>,
    pub weak_exports: BTreeSet<String>,
    /// Numbers that have a name instead of an address.
    pub absolute_exports: BTreeMap<String, u64>,
    pub reexports: Vec<Reexport>,
    pub stubs: BTreeMap<u64, String>,
    /// Stubs of the function that touches the pages of large stack frames, and pointers to it.
    pub stack_checks: BTreeSet<u64>,
    pub fixups: Vec<Fixup>,
    /// Pointers of a library in a cache that lead to something without a name, and where to.
    pub lost_pointers: Vec<(u64, u64)>,
    pub has_imports: bool,
    pub foreign_imports: BTreeSet<String>,
    /// Imports that are null if they do not exist.
    pub optional_imports: BTreeSet<String>,
    /// Symbols of types that other files can define too, by their address.
    pub shared_types: BTreeMap<u64, SharedType>,
    pub lazy_libraries: Vec<LazyLibrary>,
    pub linkage: Linkage,
    /// The address of the header.
    pub start: u64,
    pub initializers: Vec<u64>,
    pub exceptions: BTreeMap<u64, ExceptionTable>,
    pub thread_vars: ThreadVars,
    pub objc: ObjC,
    pub swift: Swift,
}

/// Whether the file is a program or library that `Image` can read.
#[must_use]
pub fn has_arm64_code(file: &[u8]) -> bool {
    let header =
        arm64_part(file).ok().and_then(|part| MachHeader64::<LittleEndian>::parse(part, 0).ok());
    header.is_some_and(|header| {
        header.cputype(LittleEndian) == macho::CPU_TYPE_ARM64
            && Linkage::new(header.filetype(LittleEndian)).is_ok()
    })
}

/// Everything that is read from the file itself.
pub(crate) struct Contents<'a> {
    pub commands: Commands<'a>,
    pub functions: Vec<u64>,
    pub exports: BTreeMap<String, u64>,
    pub weak_exports: BTreeSet<String>,
    pub absolute_exports: BTreeMap<String, u64>,
    pub reexports: Vec<Reexport>,
    pub stubs: BTreeMap<u64, String>,
    pub fixups: Vec<Fixup>,
    pub optional_imports: BTreeSet<String>,
    pub local_names: BTreeMap<u64, String>,
    pub exceptions: BTreeMap<u64, ExceptionTable>,
    pub lazy_libraries: Vec<LazyLibrary>,
    /// See `ObjC`.
    pub direct_selectors: BTreeMap<u64, u64>,
    pub method_offsets: BTreeMap<u64, u64>,
    pub lost_pointers: Vec<(u64, u64)>,
}

impl Image {
    pub fn parse(data: &[u8]) -> Result<Self, MachoError> {
        let data = arm64_part(data)?;
        let header = MachHeader64::<LittleEndian>::parse(data, 0)?;
        let endian = LittleEndian;
        if header.cputype(endian) != macho::CPU_TYPE_ARM64 {
            return Err(MachoError::invalid(format!(
                "expected arm64 cputype, got {:#x}",
                header.cputype(endian).0
            )));
        }
        let cmds = parse_commands(header, data, |segment| segment_content(data, segment))?;
        let mut functions = cmds.functions(data)?;
        functions.extend(symbols::lazy_functions(data, cmds.symtab, &cmds.sections)?);
        functions.sort_unstable();
        let exports = cmds.regular_exports(data)?;
        let weak_exports = symbols::weak_exports(cmds.exports(data)?)?;
        let absolute_exports = symbols::absolute_exports(cmds.exports(data)?)?;
        let reexports = symbols::reexports(cmds.exports(data)?)?;
        let stubs = symbols::parse_stubs(data, &cmds.sections, cmds.symtab, cmds.dysymtab)?;
        let (fixups, optional_imports) = find_fixups(data, &cmds)?;
        let local_names = symbols::local_functions(data, cmds.symtab)?;
        let targets: BTreeMap<u64, &Fixup> =
            fixups.iter().map(|fixup| (fixup.vmaddr(), fixup)).collect();
        let exceptions = Tables::new(&cmds.segments, cmds.text_base, |slot| {
            targets.get(&slot).copied().cloned()
        })
        .read(&cmds.sections, &exports)?;
        let lazy_libraries = cmds.lazy_libraries(data)?;
        Contents {
            commands: cmds,
            functions,
            exports,
            weak_exports,
            absolute_exports,
            reexports,
            stubs,
            fixups,
            optional_imports,
            local_names,
            exceptions,
            lazy_libraries,
            direct_selectors: BTreeMap::new(),
            method_offsets: BTreeMap::new(),
            lost_pointers: Vec::new(),
        }
        .into_image()
    }

    #[must_use]
    pub fn is_main(&self, name: &str) -> bool {
        name == MAIN && matches!(self.linkage.kind, FileKind::Program { .. })
    }

    /// The names of all functions and variables from other libraries.
    #[must_use]
    pub fn imports(&self) -> BTreeSet<String> {
        let bound = self.fixups.iter().filter_map(|fixup| match fixup {
            Fixup::Bind { symbol, .. } => Some(symbol),
            Fixup::Rebase { .. } => None,
        });
        self.stubs.values().chain(bound).cloned().collect()
    }

    /// The function does not follow any calling convention. LLVM adds the calls that x86_64 needs.
    pub fn leave_out_stack_checks(&mut self) {
        let checks = self.stubs.iter().filter(|(_, name)| *name == CHECK_STACK);
        self.stack_checks.extend(checks.map(|(&addr, _)| addr));
        let pointers = self.fixups.iter().filter_map(|fixup| match fixup {
            Fixup::Bind { vmaddr, symbol, .. } if symbol == CHECK_STACK => Some(*vmaddr),
            _ => None,
        });
        self.stack_checks.extend(pointers);
        self.stubs.retain(|addr, _| !self.stack_checks.contains(addr));
    }

    pub fn rename_import(&mut self, name: &str, new_name: &str) {
        let bound = self.fixups.iter_mut().filter_map(|fixup| match fixup {
            Fixup::Bind { symbol, .. } => Some(symbol),
            Fixup::Rebase { .. } => None,
        });
        for symbol in self.stubs.values_mut().chain(bound).filter(|symbol| *symbol == name) {
            *symbol = new_name.to_string();
        }
    }

    /// The files list data in the code as functions. `is_code` gets the first instruction. Exported
    /// functions and those that others call stay, even if it is not known.
    pub fn remove_constants(
        &mut self,
        is_code: impl Fn(u64, u32) -> bool,
    ) -> Result<(), MachoError> {
        let exported: BTreeSet<u64> = self.exports.values().copied().collect();
        for start in std::mem::take(&mut self.functions) {
            let word = self.read_vm(start, INSN_BYTES)?.first_chunk().copied();
            let is_code = word.is_some_and(|word| is_code(start, u32::from_le_bytes(word)));
            if is_code || exported.contains(&start) {
                self.functions.push(start);
            } else {
                self.constants.insert(start);
            }
        }
        let called = self.called_labels()?;
        self.constants.retain(|start| !called.contains(start));
        self.functions.extend(called);
        self.functions.sort_unstable();
        Ok(())
    }

    /// Labels in assembly code that are called like functions, and functions that start with
    /// an unknown instruction.
    fn called_labels(&self) -> Result<BTreeSet<u64>, MachoError> {
        let mut called = BTreeSet::new();
        for &start in &self.functions {
            let words = self.function_words(start)?;
            let own = start + 1..words.last().map_or(start, |&(addr, _)| addr) + 1;
            let found = jumps(words).filter(|&(target, returns)| {
                returns && own.contains(&target) || self.constants.contains(&target)
            });
            called.extend(found.map(|(target, _)| target));
        }
        Ok(called)
    }

    pub fn function_words(&self, start: u64) -> Result<Vec<(u64, u32)>, MachoError> {
        let pos = self
            .functions
            .binary_search(&start)
            .ok()
            .ok_or_else(|| MachoError::invalid(format!("unknown function {start:#x}")))?;
        let section_end = self
            .sections
            .iter()
            .map(|section| section.addr..section.addr + section.size)
            .find(|range| range.contains(&start))
            .map_or(start, |range| range.end);
        let data = self.constants.range(start..).next();
        let next = self.functions.get(pos + 1).into_iter().chain(data);
        let end = next.fold(section_end, |end, &next| end.min(next));
        let len = usize::try_from(end.saturating_sub(start))
            .map_err(|_| MachoError::invalid("function size overflow"))?;
        let bytes = self.read_vm(start, len)?;
        if bytes.len() % INSN_BYTES != 0 {
            return Err(MachoError::invalid(format!("unaligned function {start:#x}")));
        }
        let mut out = Vec::with_capacity(bytes.len() / INSN_BYTES);
        for (i, &chunk) in bytes.as_chunks::<INSN_BYTES>().0.iter().enumerate() {
            out.push((start + (i as u64) * (INSN_BYTES as u64), u32::from_le_bytes(chunk)));
        }
        // The linker fills the space after some functions with zeros.
        let padding = out.iter().rev().take_while(|&&(_, word)| word == 0).count();
        out.truncate((out.len() - padding).max(1));
        Ok(out)
    }
}

impl Contents<'_> {
    pub fn into_image(self) -> Result<Image, MachoError> {
        let Self { commands: cmds, functions, exports, stubs, fixups, .. } = self;
        let mut optional_imports = self.optional_imports;
        let text = find_text(&cmds.sections)?;
        optional_imports.extend(fixups::optional_libraries(&fixups, &cmds.linkage));
        let has_imports =
            !stubs.is_empty() || fixups.iter().any(|f| matches!(f, Fixup::Bind { .. }));
        let foreign_imports = fixups::foreign_imports(&fixups, &cmds.linkage);
        let initializers =
            init::find_initializers(&cmds.sections, &cmds.segments, &fixups, cmds.text_base)?;
        let thread_vars = ThreadVars::read(&cmds.sections, &cmds.segments, &fixups, &cmds.linkage)?;
        let mut objc = ObjC::read(&cmds.sections, &cmds.segments, &fixups, &self.method_offsets)?;
        objc.direct_selectors = self.direct_selectors;
        let mut swift = swift::read(&cmds.sections, &cmds.segments, &fixups, &exports, &functions)?;
        swift.local_names = self.local_names;
        Ok(Image {
            swift,
            objc,
            thread_vars,
            initializers,
            exceptions: self.exceptions,
            lost_pointers: self.lost_pointers,
            segment_places: Places::new(cmds.segments.iter().map(|s| (s.vmaddr, s.vmsize))),
            section_places: Places::new(cmds.sections.iter().map(|s| (s.addr, s.size))),
            segments: cmds.segments,
            sections: cmds.sections,
            text_addr: text.0,
            text_size: text.1,
            functions,
            constants: BTreeSet::new(),
            exports,
            weak_exports: self.weak_exports,
            absolute_exports: self.absolute_exports,
            reexports: self.reexports,
            stubs,
            stack_checks: BTreeSet::new(),
            fixups,
            has_imports,
            foreign_imports,
            optional_imports,
            shared_types: BTreeMap::new(),
            lazy_libraries: self.lazy_libraries,
            linkage: cmds.linkage,
            start: cmds.text_base,
        })
    }
}

fn find_fixups(
    data: &[u8],
    cmds: &Commands<'_>,
) -> Result<(Vec<Fixup>, BTreeSet<String>), MachoError> {
    match (cmds.chained_fixups, cmds.dyld_info) {
        (Some(chained), _) => fixups::parse_chained(data, chained, cmds.text_base, &cmds.segments),
        (None, Some(info)) => dyld_info::parse(data, info, &cmds.segment_addrs, &cmds.segments),
        (None, None) => Ok((Vec::new(), BTreeSet::new())),
    }
}

pub(crate) fn find_text(sections: &[Section]) -> Result<(u64, u64), MachoError> {
    for s in sections {
        if s.segname == macho::SEG_TEXT && s.sectname == macho::SECT_TEXT {
            return Ok((s.addr, s.size));
        }
    }
    Err(MachoError::invalid("missing __TEXT,__text section"))
}
