use crate::parse::MachoError;
use object::macho::{CPU_TYPE_ARM64, FatArch32, FatArch64};
use object::read::macho::{FatArch, MachOFatFile};

/// The lower bits of the subtype of arm64e, the others are flags.
const ARM64E: u32 = 2;
const SUBTYPE_BITS: u32 = 0x00ff_ffff;

/// Returns the arm64 part of a universal file, or the whole file if it is not one.
pub(crate) fn arm64_part(data: &[u8]) -> Result<&[u8], MachoError> {
    let parts = parts::<FatArch32>(data).or_else(|| parts::<FatArch64>(data));
    match parts {
        // The code of arm64e does the same, but with more instructions.
        Some(mut parts) => {
            parts.sort_by_key(|&(is_arm64e, _)| is_arm64e);
            let part = parts.first().map(|&(_, part)| part);
            part.ok_or_else(|| MachoError::invalid("no arm64 code in universal file"))
        }
        None => Ok(data),
    }
}

fn parts<Arch: FatArch>(data: &[u8]) -> Option<Vec<(bool, &[u8])>> {
    let file = MachOFatFile::<Arch>::parse(data).ok()?;
    let arm64 = file.arches().iter().filter(|arch| arch.cputype() == CPU_TYPE_ARM64);
    let part =
        |arch: &Arch| Some((arch.cpusubtype().0 & SUBTYPE_BITS == ARM64E, arch.data(data).ok()?));
    Some(arm64.filter_map(part).collect())
}
