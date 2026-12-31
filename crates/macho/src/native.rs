use crate::commands::{parse_commands, segment_content};
use crate::parse::MachoError;
use crate::swift;
use object::LittleEndian;
use object::macho::{CPU_TYPE_X86_64, FatArch32, FatArch64, MachHeader64, N_EXT};
use object::read::macho::{FatArch, MachHeader as _, MachOFatFile, Nlist as _};
use std::collections::{BTreeMap, BTreeSet};

/// An `x86_64` program or library that is used together with translated ones.
pub struct NativeFile {
    /// The names of symbols from other libraries.
    pub imports: BTreeSet<String>,
    pub exports: BTreeMap<String, u64>,
    /// Names of public Swift enums whose values are different in translated code.
    pub fixed_enums: Vec<String>,
}

impl NativeFile {
    pub fn parse(data: &[u8]) -> Result<Self, MachoError> {
        let data = part::<FatArch32>(data).or_else(|| part::<FatArch64>(data)).unwrap_or(data);
        let header = MachHeader64::<LittleEndian>::parse(data, 0)?;
        if header.cputype(LittleEndian) != CPU_TYPE_X86_64 {
            return Err(MachoError::invalid("no x86_64 code"));
        }
        let commands = parse_commands(header, data, |segment| segment_content(data, segment))?;
        let mut imports = BTreeSet::new();
        let mut exports = BTreeMap::new();
        if let Some(symtab) = commands.symtab {
            let symbols = symtab.symbols::<MachHeader64<LittleEndian>, _>(LittleEndian, data)?;
            for symbol in symbols.iter().filter(|symbol| symbol.n_type().0 & N_EXT.0 != 0) {
                let name = String::from_utf8_lossy(symbol.name(LittleEndian, symbols.strings())?);
                let name = name.strip_prefix('_').unwrap_or(&name).to_string();
                if symbol.is_undefined() {
                    imports.insert(name);
                } else {
                    exports.insert(name, symbol.n_value(LittleEndian));
                }
            }
        }
        let fixed_enums = swift::native_enums(&commands.sections, &commands.segments, &exports)?;
        Ok(Self { imports, exports, fixed_enums })
    }
}

fn part<Arch: FatArch>(data: &[u8]) -> Option<&[u8]> {
    let file = MachOFatFile::<Arch>::parse(data).ok()?;
    file.arches().iter().find(|arch| arch.cputype() == CPU_TYPE_X86_64)?.data(data).ok()
}
