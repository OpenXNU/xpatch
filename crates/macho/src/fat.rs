use crate::parse::MachoError;
use object::macho::{CPU_TYPE_ARM64, FatArch32, FatArch64};
use object::read::macho::{FatArch, MachOFatFile};

/// The other bits of the subtype are flags.
const SUBTYPE_BITS: u32 = 0x00ff_ffff;

/// Returns the arm64 part of a universal file, or the whole file if it is not one.
pub(crate) fn arm64_part(data: &[u8]) -> Result<&[u8], MachoError> {
    let parts = parts::<FatArch32>(data).or_else(|| parts::<FatArch64>(data));
    match parts {
        // The code for newer processors does the same, but with more instructions.
        Some(parts) => {
            let part = parts.into_iter().min_by_key(|&(subtype, _)| subtype).map(|(_, part)| part);
            part.ok_or_else(|| MachoError::invalid("no arm64 code in universal file"))
        }
        None => Ok(data),
    }
}

fn parts<Arch: FatArch>(data: &[u8]) -> Option<Vec<(u32, &[u8])>> {
    let file = MachOFatFile::<Arch>::parse(data).ok()?;
    let arm64 = file.arches().iter().filter(|arch| arch.cputype() == CPU_TYPE_ARM64);
    let part = |arch: &Arch| Some((arch.cpusubtype().0 & SUBTYPE_BITS, arch.data(data).ok()?));
    Some(arm64.filter_map(part).collect())
}

#[cfg(test)]
mod tests {
    use super::arm64_part;
    use object::macho::{CPU_TYPE_ARM64, FAT_MAGIC};

    const ARM64: u32 = 0;
    const ARM64E: u32 = 0x8000_0002;
    const NEWER_ARM64E: u32 = 0x8000_000c;
    const HEADER_WORDS: u32 = 2;
    const ARCH_WORDS: u32 = 5;

    /// A file whose parts only contain their subtypes.
    fn universal(subtypes: &[u32]) -> Vec<u8> {
        let count = u32::try_from(subtypes.len()).unwrap();
        let data = 4 * (HEADER_WORDS + ARCH_WORDS * count);
        let arches = (0..).zip(subtypes);
        let arches = arches.flat_map(|(i, &ty)| [CPU_TYPE_ARM64.0, ty, data + 4 * i, 4, 0]);
        let words = [FAT_MAGIC, count].into_iter().chain(arches).chain(subtypes.iter().copied());
        words.flat_map(u32::to_be_bytes).collect()
    }

    #[test]
    fn prefers_the_oldest_architecture() {
        for (subtypes, expected) in [
            (vec![ARM64E, NEWER_ARM64E], ARM64E),
            (vec![NEWER_ARM64E, ARM64E], ARM64E),
            (vec![NEWER_ARM64E, ARM64E, ARM64], ARM64),
        ] {
            assert_eq!(arm64_part(&universal(&subtypes)).unwrap(), expected.to_be_bytes());
        }
    }
}
