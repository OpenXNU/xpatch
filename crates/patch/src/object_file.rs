use crate::PatchError;
use crate::compiler::read;
use object::read::macho::MachOFile64;
use object::{LittleEndian, Object as _, ObjectSection as _, ObjectSymbol as _};
use std::collections::BTreeSet;
use std::path::Path;

pub struct ObjectFile {
    pub info: Vec<u8>,
    pub undefined: BTreeSet<String>,
}

impl ObjectFile {
    pub fn read(path: &Path) -> Result<Self, PatchError> {
        let error = |e: object::Error| PatchError::new(path, e.to_string());
        let data = read(path)?;
        let file = MachOFile64::<LittleEndian>::parse(&*data).map_err(error)?;
        let info = match file.section_by_name("__xpatch") {
            Some(section) => section.data().map_err(error)?.to_vec(),
            None => Vec::new(),
        };
        let undefined = file
            .symbols()
            .filter(|symbol| symbol.is_undefined())
            .filter_map(|symbol| symbol.name().ok()?.strip_prefix('_').map(str::to_string))
            .collect();
        Ok(Self { info, undefined })
    }
}
