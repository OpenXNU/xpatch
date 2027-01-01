use crate::parse::MachoError;
use object::LittleEndian;
use object::macho::{
    BindDylib, FileType, LC_ID_DYLIB, LC_LOAD_UPWARD_DYLIB, LC_LOAD_WEAK_DYLIB, LC_REEXPORT_DYLIB,
    LoadCommandType, MH_BUNDLE, MH_DYLIB, MH_EXECUTE,
};
use object::read::macho::{LoadCommandData, LoadCommandVariant};

const SYSTEM_DIRECTORIES: [&str; 2] = ["/usr/lib/", "/System/"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileKind {
    Program {
        main: u64,
        stack_bytes: u64,
    },
    /// Has the name that other files use to load it.
    Library(String),
    Plugin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    Required,
    /// The functions are null if the library does not exist.
    Optional,
    /// Users of this library can also use the functions of the other one.
    Exported,
    /// The other library needs this one too, so it is initialized later.
    Upward,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedLibrary {
    pub name: String,
    pub kind: LinkKind,
}

impl LinkedLibrary {
    #[must_use]
    pub fn is_from_macos(&self) -> bool {
        SYSTEM_DIRECTORIES.iter().any(|directory| self.name.starts_with(directory))
    }
}

/// What a file is, and what it needs from other files.
#[derive(Debug, Clone)]
pub struct Linkage {
    pub kind: FileKind,
    pub libraries: Vec<LinkedLibrary>,
    /// Where to look for libraries whose names start with `@rpath`.
    pub search_paths: Vec<String>,
    /// The version of the SDK. Frameworks behave differently for programs with an old one.
    pub sdk: u32,
}

impl Linkage {
    pub(crate) fn new(kind: FileType) -> Result<Self, MachoError> {
        let kind = match kind {
            MH_EXECUTE => FileKind::Program { main: 0, stack_bytes: 0 },
            MH_DYLIB => FileKind::Library(String::new()),
            MH_BUNDLE => FileKind::Plugin,
            other => {
                let reason = format!("expected a program or library, got file type {}", other.0);
                return Err(MachoError::invalid(reason));
            }
        };
        Ok(Self { kind, libraries: Vec::new(), search_paths: Vec::new(), sdk: 0 })
    }

    pub(crate) fn read(
        &mut self,
        command: LoadCommandData<'_, LittleEndian>,
    ) -> Result<(), MachoError> {
        let endian = LittleEndian;
        let text = |string| -> Result<String, MachoError> {
            Ok(String::from_utf8_lossy(command.string(endian, string)?).into_owned())
        };
        match command.variant()? {
            LoadCommandVariant::Dylib(library) => {
                let name = text(library.dylib.name)?;
                self.libraries.push(LinkedLibrary { name, kind: link_kind(command.cmd()) });
            }
            LoadCommandVariant::IdDylib(library) if command.cmd() == LC_ID_DYLIB => {
                self.kind = FileKind::Library(text(library.dylib.name)?);
            }
            LoadCommandVariant::Rpath(path) => self.search_paths.push(text(path.path)?),
            LoadCommandVariant::BuildVersion(version, _) => self.sdk = version.sdk.get(endian).0,
            LoadCommandVariant::EntryPoint(entry) => {
                let (main, stack_bytes) = (entry.entryoff.get(endian), entry.stacksize.get(endian));
                self.kind = FileKind::Program { main, stack_bytes };
            }
            LoadCommandVariant::EncryptionInfo64(info) if info.cryptid.get(endian) != 0 => {
                return Err(MachoError::invalid("the file is encrypted"));
            }
            _ => {}
        }
        Ok(())
    }

    /// Ordinals start at 1. Smaller ones stand for other ways to search.
    #[must_use]
    pub fn library(&self, library: BindDylib) -> Option<&LinkedLibrary> {
        self.libraries.get(usize::try_from(library.0).ok()?.checked_sub(1)?)
    }
}

fn link_kind(command: LoadCommandType) -> LinkKind {
    match command {
        LC_LOAD_WEAK_DYLIB => LinkKind::Optional,
        LC_REEXPORT_DYLIB => LinkKind::Exported,
        LC_LOAD_UPWARD_DYLIB => LinkKind::Upward,
        _ => LinkKind::Required,
    }
}
