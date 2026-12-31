use super::file::Cache;
use crate::commands::parse_commands;
use crate::fixups::symbol_name;
use crate::linkage::{LinkKind, LinkedLibrary};
use crate::parse::MachoError;
use object::LittleEndian as LE;
use object::macho::{self, BindDylib, MachHeader64, SymtabCommand};
use object::read::macho::{ExportData, MachHeader as _, Nlist as _};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

/// The one for protocols from Swift is second.
const PROTOCOL_PREFIXES: [&str; 2] = ["_OBJC_PROTOCOL_$_", "_PROTOCOL_"];
/// Objects of C++ point behind the first two fields of a table.
const VTABLE_PREFIX: &str = "_ZTV";
const EXCEPTION_TABLE: &str = "objc_ehtype_vtable";
const VTABLE_HEADER_BYTES: u64 = 16;

/// What a library offers to others.
pub(super) struct Library {
    exports: HashMap<String, Export>,
    linked: Vec<LinkedLibrary>,
}

enum Export {
    Here(u64),
    /// The number of another library, and the name there.
    Other(usize, String),
}

pub(super) struct Import {
    pub name: String,
    pub library: BindDylib,
}

/// The functions and variables that a library uses, by their address.
#[derive(Default)]
pub(super) struct Imports {
    places: BTreeMap<u64, Import>,
    pub optional: BTreeSet<String>,
    /// The protocols of Objective-C that the library defines, by their name.
    pub protocols: BTreeMap<String, u64>,
}

impl Imports {
    pub fn at(&self, addr: u64) -> Option<&Import> {
        self.places.get(&addr)
    }

    /// Also returns the distance to the start of the import.
    pub fn around(&self, addr: u64) -> Option<(&Import, u64)> {
        let table = || {
            let table = self.at(addr.checked_sub(VTABLE_HEADER_BYTES)?)?;
            let is_table = table.name.starts_with(VTABLE_PREFIX) || table.name == EXCEPTION_TABLE;
            is_table.then_some((table, VTABLE_HEADER_BYTES))
        };
        self.at(addr).map(|import| (import, 0)).or_else(table)
    }
}

impl Cache {
    /// The header and load commands of a library.
    pub(super) fn header(&self, name: &str) -> Result<Vec<u8>, MachoError> {
        let start = self.start_of(name)?;
        let len = size_of::<MachHeader64<LE>>() as u64;
        let bytes = self.read(start, len)?;
        let header = MachHeader64::<LE>::parse(bytes.as_slice(), 0)?;
        self.read(start, len + u64::from(header.sizeofcmds.get(LE)))
    }

    fn library(&self, name: &str) -> Result<Rc<Library>, MachoError> {
        if let Some(library) = self.libraries.borrow().get(name) {
            return Ok(library.clone());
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
        let library = Rc::new(Library { exports, linked: commands.linkage.libraries });
        self.libraries.borrow_mut().insert(name.to_string(), library.clone());
        Ok(library)
    }

    fn find_export(
        &self,
        library: &str,
        name: &str,
        seen: &mut BTreeSet<String>,
    ) -> Result<Option<u64>, MachoError> {
        if !self.contains(library) || !seen.insert(library.to_string()) {
            return Ok(None);
        }
        let found = self.library(library)?;
        match found.exports.get(name) {
            Some(Export::Here(addr)) => return Ok(Some(*addr)),
            Some(Export::Other(number, name)) => {
                let other = number.checked_sub(1).and_then(|index| found.linked.get(index));
                let other = other.ok_or_else(|| MachoError::invalid("unknown library number"))?;
                return self.find_export(&other.name, name, &mut BTreeSet::new());
            }
            None => {}
        }
        for other in found.linked.iter().filter(|other| other.kind == LinkKind::Exported) {
            if let Some(addr) = self.find_export(&other.name, name, seen)? {
                return Ok(Some(addr));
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
        let mut out = Imports::default();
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
            match found {
                Some(addr) => _ = out.places.insert(addr, Import { name, library }),
                // Nothing can use it then.
                None => _ = out.optional.insert(name),
            }
        }
        Ok(out)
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
