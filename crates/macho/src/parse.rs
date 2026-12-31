use crate::dyld_info;
use crate::exceptions::{ExceptionTable, Tables};
use crate::fat::arm64_part;
use crate::fixups::{self, Fixup};
use crate::init;
use crate::linkage::{FileKind, Linkage};
use crate::objc::ObjC;
use crate::shared_types::SharedType;
use crate::swift::{self, Swift};
use crate::symbols;
use crate::thread_vars::ThreadVars;
use object::LittleEndian;
use object::macho::{
    self, DyldInfoCommand, DysymtabCommand, LinkeditDataCommand, MachHeader64, Section64,
    SegmentCommand64, SymtabCommand,
};
use object::read::macho::{LoadCommandVariant, MachHeader, Section as _, Segment as _};
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

const MAX_SEGMENT_BYTES: u64 = 256 * 1024 * 1024;
const INSN_BYTES: usize = 4;
const SELECTOR_STUBS: &str = "__objc_stubs";
const SELECTOR_STUB_BYTES: usize = 32;
/// The name for the start of a program, which the linker defines.
const PROGRAM_HEADER: &str = "_mh_execute_header";
const MAIN: &str = "main";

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
}

#[derive(Debug, Clone)]
pub struct Image {
    pub segments: Vec<Segment>,
    pub sections: Vec<Section>,
    pub text_addr: u64,
    pub text_size: u64,
    pub functions: Vec<u64>,
    pub exports: BTreeMap<String, u64>,
    pub stubs: BTreeMap<u64, String>,
    pub fixups: Vec<Fixup>,
    pub has_imports: bool,
    pub foreign_imports: BTreeSet<String>,
    /// Imports that are null if they do not exist.
    pub optional_imports: BTreeSet<String>,
    /// Symbols of types that other files can define too, by their address.
    pub shared_types: BTreeMap<u64, SharedType>,
    pub linkage: Linkage,
    /// The address of the header.
    pub start: u64,
    pub initializers: Vec<u64>,
    pub exceptions: BTreeMap<u64, ExceptionTable>,
    pub thread_vars: ThreadVars,
    pub objc: ObjC,
    pub swift: Swift,
}

pub(crate) struct Commands<'a> {
    pub segments: Vec<Segment>,
    pub sections: Vec<Section>,
    /// Also of the segments that are left out above.
    segment_addrs: Vec<u64>,
    text_base: u64,
    linkage: Linkage,
    func_starts: Option<&'a LinkeditDataCommand<LittleEndian>>,
    exports_trie: Option<&'a LinkeditDataCommand<LittleEndian>>,
    chained_fixups: Option<&'a LinkeditDataCommand<LittleEndian>>,
    dyld_info: Option<&'a DyldInfoCommand<LittleEndian>>,
    pub symtab: Option<&'a SymtabCommand<LittleEndian>>,
    dysymtab: Option<&'a DysymtabCommand<LittleEndian>>,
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
        let cmds = parse_commands(header, data)?;
        let text = find_text(&cmds.sections)?;
        let mut functions =
            symbols::parse_function_starts(data, cmds.func_starts, cmds.text_base, text)?;
        functions.extend(selector_stubs(&cmds.sections));
        functions.sort_unstable();
        let exports = find_exports(data, &cmds)?;
        let stubs = symbols::parse_stubs(data, &cmds.sections, cmds.symtab, cmds.dysymtab)?;
        let (fixups, mut optional_imports) = find_fixups(data, &cmds)?;
        optional_imports.extend(fixups::optional_libraries(&fixups, &cmds.linkage));
        let has_imports =
            !stubs.is_empty() || fixups.iter().any(|f| matches!(f, Fixup::Bind { .. }));
        let foreign_imports = fixups::foreign_imports(&fixups, &cmds.linkage);
        let initializers =
            init::find_initializers(&cmds.sections, &cmds.segments, &fixups, cmds.text_base)?;
        let exceptions =
            Tables::new(&cmds.segments, &fixups, cmds.text_base).read(&cmds.sections)?;
        let thread_vars = ThreadVars::read(&cmds.sections, &cmds.segments, &fixups, &cmds.linkage)?;
        let objc = ObjC::read(&cmds.sections, &cmds.segments, &fixups)?;
        let mut swift = swift::read(&cmds.sections, &cmds.segments, &fixups, &exports, &functions)?;
        swift.local_names = symbols::local_functions(data, cmds.symtab)?;
        Ok(Self {
            swift,
            objc,
            thread_vars,
            initializers,
            exceptions,
            segments: cmds.segments,
            sections: cmds.sections,
            text_addr: text.0,
            text_size: text.1,
            functions,
            exports,
            stubs,
            fixups,
            has_imports,
            foreign_imports,
            optional_imports,
            shared_types: BTreeMap::new(),
            linkage: cmds.linkage,
            start: cmds.text_base,
        })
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

    pub fn rename_import(&mut self, name: &str, new_name: &str) {
        let bound = self.fixups.iter_mut().filter_map(|fixup| match fixup {
            Fixup::Bind { symbol, .. } => Some(symbol),
            Fixup::Rebase { .. } => None,
        });
        for symbol in self.stubs.values_mut().chain(bound).filter(|symbol| *symbol == name) {
            *symbol = new_name.to_string();
        }
    }

    pub fn function_words(&self, start: u64) -> Result<Vec<(u64, u32)>, MachoError> {
        let pos = self
            .functions
            .iter()
            .position(|&a| a == start)
            .ok_or_else(|| MachoError::invalid(format!("unknown function {start:#x}")))?;
        let section_end = self
            .sections
            .iter()
            .map(|section| section.addr..section.addr + section.size)
            .find(|range| range.contains(&start))
            .map_or(start, |range| range.end);
        let end = self.functions.get(pos + 1).map_or(section_end, |&next| next.min(section_end));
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
        Ok(out)
    }
}

pub(crate) fn parse_commands<'a>(
    header: &MachHeader64<LittleEndian>,
    data: &'a [u8],
) -> Result<Commands<'a>, MachoError> {
    let endian = LittleEndian;
    let mut cmds = Commands {
        segments: Vec::new(),
        sections: Vec::new(),
        text_base: 0,
        segment_addrs: Vec::new(),
        linkage: Linkage::new(header.filetype(endian))?,
        func_starts: None,
        exports_trie: None,
        chained_fixups: None,
        dyld_info: None,
        symtab: None,
        dysymtab: None,
    };
    let mut iter = header.load_commands(endian, data, 0)?;
    while let Some(cmd) = iter.next()? {
        match cmd.variant()? {
            LoadCommandVariant::Segment64(seg, sec_data) => {
                add_segment(data, seg, sec_data, &mut cmds)?;
            }
            LoadCommandVariant::DyldInfo(info) => cmds.dyld_info = Some(info),
            LoadCommandVariant::Symtab(sym) => cmds.symtab = Some(sym),
            LoadCommandVariant::Dysymtab(dysym) => cmds.dysymtab = Some(dysym),
            LoadCommandVariant::LinkeditData(ld) => match ld.cmd.get(endian) {
                macho::LC_FUNCTION_STARTS => cmds.func_starts = Some(ld),
                macho::LC_DYLD_EXPORTS_TRIE => cmds.exports_trie = Some(ld),
                macho::LC_DYLD_CHAINED_FIXUPS => cmds.chained_fixups = Some(ld),
                _ => {}
            },
            _ => cmds.linkage.read(cmd)?,
        }
    }
    Ok(cmds)
}

/// Includes `main` of a program, although nothing has to export it.
fn find_exports(data: &[u8], cmds: &Commands<'_>) -> Result<BTreeMap<String, u64>, MachoError> {
    let mut exports =
        symbols::parse_exports(data, cmds.exports_trie, cmds.dyld_info, cmds.text_base)?;
    if let FileKind::Program { main, .. } = cmds.linkage.kind {
        if main == 0 {
            return Err(MachoError::invalid("the program has no main function"));
        }
        exports.remove(PROGRAM_HEADER);
        exports.insert(MAIN.to_string(), cmds.text_base + main);
    }
    Ok(exports)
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

fn add_segment(
    data: &[u8],
    seg: &SegmentCommand64<LittleEndian>,
    sec_data: &[u8],
    cmds: &mut Commands<'_>,
) -> Result<(), MachoError> {
    let endian = LittleEndian;
    let name = String::from_utf8_lossy(seg.name()).into_owned();
    let vmaddr = seg.vmaddr(endian);
    let vmsize = seg.vmsize(endian);
    let fileoff = seg.fileoff(endian);
    let filesize = seg.filesize(endian);
    cmds.segment_addrs.push(vmaddr);
    if name == macho::SEG_TEXT {
        cmds.text_base = vmaddr;
    }
    if name != macho::SEG_LINKEDIT && name != macho::SEG_PAGEZERO && vmsize > 0 {
        if vmsize > MAX_SEGMENT_BYTES {
            return Err(MachoError::invalid(format!("segment {name} too large")));
        }
        let vmsize_usize =
            usize::try_from(vmsize).map_err(|_| MachoError::invalid("vmsize overflow"))?;
        let copy_len = usize::try_from(filesize.min(vmsize))
            .map_err(|_| MachoError::invalid("filesize overflow"))?;
        let start =
            usize::try_from(fileoff).map_err(|_| MachoError::invalid("fileoff overflow"))?;
        let src = data
            .get(start..start.saturating_add(copy_len))
            .ok_or_else(|| MachoError::invalid("segment extends past end of file"))?;
        let mut content = vec![0u8; vmsize_usize];
        content[..copy_len].copy_from_slice(src);
        cmds.segments.push(Segment {
            name,
            vmaddr,
            vmsize,
            fileoff,
            filesize,
            writable: (seg.initprot.get(endian).0 & macho::VM_PROT_WRITE.0) != 0,
            content,
        });
    }
    let secs: &[Section64<LittleEndian>] = seg.sections(endian, sec_data)?;
    for s in secs {
        cmds.sections.push(Section {
            sectname: String::from_utf8_lossy(s.name()).into_owned(),
            segname: String::from_utf8_lossy(s.segment_name()).into_owned(),
            addr: s.addr.get(endian),
            size: s.size.get(endian),
            align: 1u64.checked_shl(s.align.get(endian)).unwrap_or(1),
            offset: s.offset.get(endian),
            flags: s.flags.get(endian).0,
            reserved1: s.reserved1.get(endian),
            reserved2: s.reserved2.get(endian),
        });
    }
    Ok(())
}

fn selector_stubs(sections: &[Section]) -> impl Iterator<Item = u64> {
    sections.iter().filter(|section| section.sectname == SELECTOR_STUBS).flat_map(|section| {
        (section.addr..section.addr + section.size).step_by(SELECTOR_STUB_BYTES)
    })
}

fn find_text(sections: &[Section]) -> Result<(u64, u64), MachoError> {
    for s in sections {
        if s.segname == macho::SEG_TEXT && s.sectname == macho::SECT_TEXT {
            return Ok((s.addr, s.size));
        }
    }
    Err(MachoError::invalid("missing __TEXT,__text section"))
}
