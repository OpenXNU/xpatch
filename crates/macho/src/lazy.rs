//! Libraries that are only loaded when one of their functions is called for the first time.
use crate::parse::MachoError;
use crate::reader::Reader;
use object::macho::{LinkeditDataCommand, LoadCommandType};
use object::{LittleEndian, ReadRef};

pub(crate) const LC_LAZY_LOAD_DYLIB_INFO: LoadCommandType = LoadCommandType(0x3a);
/// Between the address of the flag and the one of the pointers.
const UNUSED_BYTES: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LazyLibrary {
    pub path: String,
    /// The code checks this number, which is not zero after the library was loaded.
    pub flag: u64,
    /// Where the addresses of the functions and variables are stored.
    pub pointers: u64,
    pub names: Vec<String>,
}

pub(crate) fn read<'a>(
    data: impl ReadRef<'a>,
    command: &LinkeditDataCommand<LittleEndian>,
    text_base: u64,
) -> Result<LazyLibrary, MachoError> {
    let data = command.data(LittleEndian, data)?;
    let text = |offset: u32| {
        let bytes = data.get(offset as usize..).unwrap_or_default();
        let bytes = bytes.split(|&byte| byte == 0).next().unwrap_or_default();
        String::from_utf8_lossy(bytes).into_owned()
    };
    let mut reader = Reader::new(data, 0);
    let (path, flag) = (reader.u32()?, reader.u32()?);
    reader.pos += UNUSED_BYTES;
    let (pointers, count, names) = (reader.u32()?, reader.u32()?, reader.u32()?);
    reader.pos = names as usize;
    let names = (0..count).map(|_| {
        let name = text(reader.u32()?);
        Ok(name.strip_prefix('_').unwrap_or(&name).to_string())
    });
    Ok(LazyLibrary {
        names: names.collect::<Result<_, MachoError>>()?,
        path: text(path),
        flag: text_base + u64::from(flag),
        pointers: text_base + u64::from(pointers),
    })
}
