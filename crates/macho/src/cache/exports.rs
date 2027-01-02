use super::file::{Cache, Contents};
use crate::commands::parse_commands;
use crate::fixups::symbol_name;
use crate::linkage::{LinkKind, LinkedLibrary};
use crate::parse::MachoError;
use object::LittleEndian as LE;
use object::macho::{self, BindDylib, MachHeader64, SymtabCommand};
use object::read::macho::{ExportData, MachHeader as _, Nlist as _};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::sync::{Arc, OnceLock, PoisonError};

/// The one for protocols from Swift is second.
const PROTOCOL_PREFIXES: [&str; 2] = ["_OBJC_PROTOCOL_$_", "_PROTOCOL_"];
/// Objects of C++ point behind the first two fields of a table.
const VTABLE_PREFIX: &str = "_ZTV";
const EXCEPTION_TABLE: &str = "objc_ehtype_vtable";
/// The linker of the cache replaces the function in the descriptors of thread variables.
const THREAD_VAR_FUNCTION: &str = "_tlv_bootstrap";
const NEW_THREAD_VAR_FUNCTION: &str = "__tlv_get_addr";
const DYLD_LIBRARY: &str = "/usr/lib/system/libdyld.dylib";
const SEND_FUNCTION: &str = "objc_msgSend";
/// These libraries contain copies of the function, so that all code is near one of them.
const SEND_COPIES: &str = "/usr/lib/objc/libobjcMsgSend";
const VTABLE_HEADER_BYTES: u64 = 16;
/// `Any` and `AnyObject` of Swift. Their symbols are in front of the address that pointers use.
const EXISTENTIAL_TYPES: [&str; 2] = ["$sypN", "$syXlN"];
const EXISTENTIAL_HEADER_BYTES: u64 = 8;

/// What a library offers to others.
pub(super) struct Library {
    exports: HashMap<String, Export>,
    linked: Vec<LinkedLibrary>,
    /// Where its functions are. Constants can be next to them.
    code: Vec<Range<u64>>,
    names: OnceLock<HashMap<u64, String>>,
}

enum Export {
    Here(u64),
    /// The number of another library, and the name there.
    Other(usize, String),
}

#[derive(Clone)]
pub(super) struct Import {
    pub name: String,
    pub library: BindDylib,
}

/// The functions and variables that a library uses, by their address.
#[derive(Default)]
pub(super) struct Imports {
    places: BTreeMap<u64, Import>,
    pub optional: BTreeSet<String>,
    libraries: Vec<LinkedLibrary>,
    /// The protocols of Objective-C that the library defines, by their name.
    pub protocols: BTreeMap<String, u64>,
}

impl Imports {
    fn at(&self, addr: u64) -> Option<&Import> {
        self.places.get(&addr)
    }

    /// Also returns the distance to the start of the import.
    pub fn around(&self, addr: u64) -> Option<(&Import, u64)> {
        let table = || {
            let table = self.at(addr.checked_sub(VTABLE_HEADER_BYTES)?)?;
            let is_table = table.name.starts_with(VTABLE_PREFIX) || table.name == EXCEPTION_TABLE;
            is_table.then_some((table, VTABLE_HEADER_BYTES))
        };
        let existential = || {
            let ty = self.at(addr.checked_sub(EXISTENTIAL_HEADER_BYTES)?)?;
            let is_type = EXISTENTIAL_TYPES.contains(&ty.name.as_str());
            is_type.then_some((ty, EXISTENTIAL_HEADER_BYTES))
        };
        self.at(addr).map(|import| (import, 0)).or_else(table).or_else(existential)
    }
}

impl Contents {
    /// The header and load commands of the library that starts here.
    pub(super) fn header(&self, start: u64) -> Result<Vec<u8>, MachoError> {
        let len = size_of::<MachHeader64<LE>>() as u64;
        let bytes = self.read(start, len)?;
        let header = MachHeader64::<LE>::parse(bytes.as_slice(), 0)?;
        self.read(start, len + u64::from(header.sizeofcmds.get(LE)))
    }
}

impl Cache {
    /// The header and load commands of a library.
    pub(super) fn header(&self, name: &str) -> Result<Vec<u8>, MachoError> {
        self.contents.header(self.start_of(name)?)
    }

    pub(super) fn areas_of(&self, name: &str) -> Result<Vec<Range<u64>>, MachoError> {
        let bytes = self.header(name)?;
        let header = MachHeader64::<LE>::parse(bytes.as_slice(), 0)?;
        let commands = parse_commands(header, bytes.as_slice(), |_| Ok(Vec::new()))?;
        let segments = commands.segments.iter();
        Ok(segments.map(|segment| segment.vmaddr..segment.vmaddr + segment.vmsize).collect())
    }

    pub fn code_bytes(&self, name: &str) -> Result<u64, MachoError> {
        let bytes = self.header(name)?;
        let header = MachHeader64::<LE>::parse(bytes.as_slice(), 0)?;
        let commands = parse_commands(header, bytes.as_slice(), |_| Ok(Vec::new()))?;
        let code = commands.sections.iter().filter(|section| section.has_functions());
        Ok(code.map(|section| section.size).sum())
    }

    fn library(&self, name: &str) -> Result<Arc<Library>, MachoError> {
        let known =
            self.libraries.read().unwrap_or_else(PoisonError::into_inner).get(name).cloned();
        if let Some(library) = known {
            return Ok(library);
        }
        let bytes = self.header(name)?;
        let header = MachHeader64::<LE>::parse(bytes.as_slice(), 0)?;
        let commands = parse_commands(header, bytes.as_slice(), |_| Ok(Vec::new()))?;
        let data = self.part(commands.linkedit)?;
        let mut exports = HashMap::new();
        for symbol in commands.exports(data)?.into_iter().flatten() {
            let symbol = symbol?;
            let is_absolute = symbol.flags().kind() == macho::EXPORT_SYMBOL_FLAGS_KIND_ABSOLUTE;
            let name = symbol_name(symbol.name())?;
            let export = match *symbol.data() {
                ExportData::Regular { address } if is_absolute => Export::Here(address),
                ExportData::Regular { address } => Export::Here(commands.text_base + address),
                ExportData::StubAndResolver { stub_address, .. } => {
                    Export::Here(commands.text_base + stub_address)
                }
                ExportData::Reexport { dylib_ordinal, import_name } => {
                    let other = symbol_name(import_name)?;
                    let other = if other.is_empty() { name.clone() } else { other };
                    Export::Other(dylib_ordinal as usize, other)
                }
            };
            exports.insert(name, export);
        }
        let code = commands.sections.iter().filter(|section| section.has_functions());
        let library = Arc::new(Library {
            code: code.map(|section| section.addr..section.addr + section.size).collect(),
            exports,
            linked: commands.linkage.libraries,
            names: OnceLock::new(),
        });
        self.libraries
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(name.to_string(), library.clone());
        Ok(library)
    }

    pub(super) fn is_function(&self, library: &str, addr: u64) -> Result<bool, MachoError> {
        Ok(self.library(library)?.code.iter().any(|code| code.contains(&addr)))
    }

    fn find_export(
        &self,
        library: &str,
        name: &str,
        seen: &mut BTreeSet<String>,
    ) -> Result<Option<u64>, MachoError> {
        Ok(self.find_definition(library, name, seen)?.map(|(_, addr)| addr))
    }

    /// Also returns the name of the library that the function or variable is in.
    pub(super) fn find_definition(
        &self,
        library: &str,
        name: &str,
        seen: &mut BTreeSet<String>,
    ) -> Result<Option<(String, u64)>, MachoError> {
        if !self.contains(library) || !seen.insert(library.to_string()) {
            return Ok(None);
        }
        let found = self.library(library)?;
        match found.exports.get(name) {
            Some(Export::Here(addr)) => return Ok(Some((library.to_string(), *addr))),
            Some(Export::Other(number, name)) => {
                let other = number.checked_sub(1).and_then(|index| found.linked.get(index));
                let other = other.ok_or_else(|| MachoError::invalid("unknown library number"))?;
                return self.find_definition(&other.name, name, &mut BTreeSet::new());
            }
            None => {}
        }
        for other in found.linked.iter().filter(|other| other.kind == LinkKind::Exported) {
            if let Some(found) = self.find_definition(&other.name, name, seen)? {
                return Ok(Some(found));
            }
        }
        Ok(None)
    }

    /// The linker of the cache has replaced all names by addresses, but the symbol table still has
    /// them.
    pub(super) fn imports(
        &self,
        symtab: Option<&SymtabCommand<LE>>,
        linkedit: u64,
        libraries: &[LinkedLibrary],
    ) -> Result<Imports, MachoError> {
        let mut out = Imports { libraries: libraries.to_vec(), ..Imports::default() };
        let Some(symtab) = symtab else {
            return Ok(out);
        };
        let table = symtab.symbols::<MachHeader64<LE>, _>(LE, self.part(linkedit)?)?;
        for symbol in table.iter().filter(|symbol| !symbol.is_stab()) {
            let name = symbol_name(symbol.name(LE, table.strings())?)?;
            if !symbol.is_undefined() {
                let mut prefixes = PROTOCOL_PREFIXES.iter();
                if let Some(protocol) = prefixes.find_map(|prefix| name.strip_prefix(prefix)) {
                    out.protocols.insert(protocol.to_string(), symbol.n_value(LE));
                }
                continue;
            }
            let flags = symbol.n_desc(LE);
            let library = BindDylib(symbol.library_ordinal(LE).0.into());
            if flags.0 & macho::N_WEAK_REF.0 != 0 {
                out.optional.insert(name.clone());
            }
            let number = usize::try_from(library.0).ok().and_then(|number| number.checked_sub(1));
            let found = match number.and_then(|index| libraries.get(index)) {
                Some(library) => self.find_export(&library.name, &name, &mut BTreeSet::new())?,
                None => self.find_anywhere(&name, libraries)?,
            };
            if name == THREAD_VAR_FUNCTION {
                let used = self.find_symbol(DYLD_LIBRARY, NEW_THREAD_VAR_FUNCTION)?;
                let import = Import { name: name.clone(), library };
                out.places.extend(used.map(|addr| (addr, import)));
            }
            if name == SEND_FUNCTION {
                for copy in self.names().filter(|name| name.starts_with(SEND_COPIES)) {
                    let addr = self.find_export(copy, &name, &mut BTreeSet::new())?;
                    let import = Import { name: name.clone(), library };
                    out.places.extend(addr.map(|addr| (addr, import)));
                }
            }
            match found {
                Some(addr) => _ = out.places.insert(addr, Import { name, library }),
                // Nothing can use it then.
                None => _ = out.optional.insert(name),
            }
        }
        Ok(out)
    }

    fn find_symbol(&self, library: &str, name: &str) -> Result<Option<u64>, MachoError> {
        let bytes = self.header(library)?;
        let header = MachHeader64::<LE>::parse(bytes.as_slice(), 0)?;
        let commands = parse_commands(header, bytes.as_slice(), |_| Ok(Vec::new()))?;
        let Some(symtab) = commands.symtab else {
            return Ok(None);
        };
        let table = symtab.symbols::<MachHeader64<LE>, _>(LE, self.part(commands.linkedit)?)?;
        let found = table.iter().find(|symbol| {
            symbol.name(LE, table.strings()).is_ok_and(|found| found == name.as_bytes())
        });
        Ok(found.map(|symbol| symbol.n_value(LE)))
    }

    /// Also finds functions and variables that lack an entry in the symbol table.
    pub(super) fn import_at(&self, addr: u64, imports: &Imports) -> Option<Import> {
        imports.places.get(&addr).cloned().or_else(|| {
            imports.libraries.iter().zip(1..).find_map(|(linked, number)| {
                let name = self.name_at(&linked.name, addr, &mut BTreeSet::new())?;
                Some(Import { name, library: BindDylib(number) })
            })
        })
    }

    /// Strings are between the code of other libraries if they are equal to the end of their data.
    pub(super) fn is_empty_string(&self, addr: u64, imports: &Imports) -> Result<bool, MachoError> {
        if self.is_data(addr) || self.is_constant(addr) {
            return Ok(false);
        }
        // No function starts with such an instruction.
        let is_zero = self.read(addr, 4)?.iter().all(|&byte| byte == 0);
        Ok(is_zero && self.import_at(addr, imports).is_none())
    }

    fn name_at(&self, library: &str, addr: u64, seen: &mut BTreeSet<String>) -> Option<String> {
        if !self.contains(library) || !seen.insert(library.to_string()) {
            return None;
        }
        let found = self.library(library).ok()?;
        let names = found.names.get_or_init(|| self.names_of(library, &found));
        names.get(&addr).cloned().or_else(|| {
            let mut others = found.linked.iter().filter(|other| other.kind == LinkKind::Exported);
            others.find_map(|other| self.name_at(&other.name, addr, seen))
        })
    }

    /// If something has several names, the first one in the order of the alphabet.
    fn names_of(&self, library: &str, found: &Library) -> HashMap<u64, String> {
        let mut names: HashMap<u64, String> = HashMap::new();
        for (name, export) in &found.exports {
            let addr = match export {
                Export::Here(addr) => Some(*addr),
                Export::Other(..) => {
                    self.find_export(library, name, &mut BTreeSet::new()).ok().flatten()
                }
            };
            let Some(addr) = addr else {
                continue;
            };
            let known = names.entry(addr).or_insert_with(|| name.clone());
            if name < known {
                known.clone_from(name);
            }
        }
        names
    }

    fn find_anywhere(
        &self,
        name: &str,
        libraries: &[LinkedLibrary],
    ) -> Result<Option<u64>, MachoError> {
        for library in libraries {
            if let Some(addr) = self.find_export(&library.name, name, &mut BTreeSet::new())? {
                return Ok(Some(addr));
            }
        }
        Ok(None)
    }
}
