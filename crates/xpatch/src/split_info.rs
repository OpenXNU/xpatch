//! The linker writes down which sections refer to each other, so that a shared cache can move the
//! segments of a library.
use anyhow::{Context, Result, ensure};
use object::LittleEndian as LE;
use object::macho::LinkeditDataCommand;

/// The newer format, the only one with numbers of sections.
const FORMAT_2: u8 = 0x7f;
const MORE: u8 = 0x80;

/// Gives all sections their new numbers. Offsets stay, because the parts of a former section keep
/// their distances.
pub fn renumber_sections(
    file: &mut [u8],
    command: &LinkeditDataCommand<LE>,
    numbers: &[Vec<(usize, u64)>],
) -> Result<()> {
    let start = command.dataoff.get(LE) as usize;
    let range = start..start + command.datasize.get(LE) as usize;
    let bytes = file.get_mut(range).context("split info outside the file")?;
    if bytes.first() != Some(&FORMAT_2) {
        return Ok(());
    }
    let mut info = Info { bytes, at: 1 };
    for _ in 0..info.number()? {
        info.renumber(numbers)?;
        info.renumber(numbers)?;
        for _ in 0..info.number()? {
            info.number()?;
            for _ in 0..info.number()? {
                info.number()?;
                for _ in 0..info.number()? {
                    info.number()?;
                }
            }
        }
    }
    Ok(())
}

struct Info<'a> {
    bytes: &'a mut [u8],
    at: usize,
}

impl Info<'_> {
    fn number(&mut self) -> Result<u64> {
        let mut value = 0;
        for shift in (0..u64::BITS).step_by(7) {
            let byte = *self.bytes.get(self.at).context("split info is too short")?;
            self.at += 1;
            value |= u64::from(byte & !MORE) << shift;
            if byte & MORE == 0 {
                return Ok(value);
            }
        }
        anyhow::bail!("number in split info is too long")
    }

    /// Section 0 is the header.
    fn renumber(&mut self, numbers: &[Vec<(usize, u64)>]) -> Result<()> {
        let at = self.at;
        let old = usize::try_from(self.number()?)?;
        if old == 0 {
            return Ok(());
        }
        let &(new, _) = numbers.get(old).and_then(|parts| parts.first()).context("no section")?;
        let new = u8::try_from(new)?;
        ensure!(self.at == at + 1 && new & MORE == 0, "too many sections for split info");
        self.bytes[at] = new;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use object::U32;
    use object::macho::LC_SEGMENT_SPLIT_INFO;

    #[test]
    fn sections_get_their_new_numbers_and_offsets_stay() {
        let mut file = [FORMAT_2, 1, 2, 3, 1, 0x90, 0x02, 1, 2, 1, 3, 0];
        let command = LinkeditDataCommand {
            cmd: U32::new(LE, LC_SEGMENT_SPLIT_INFO),
            cmdsize: U32::new(LE, 0),
            dataoff: U32::new(LE, 0),
            datasize: U32::new(LE, 12),
        };
        let numbers = [vec![], vec![(1, 0)], vec![(2, 0), (3, 8)], vec![(4, 16)]];
        renumber_sections(&mut file, &command, &numbers).unwrap();
        assert_eq!(file, [FORMAT_2, 1, 2, 4, 1, 0x90, 0x02, 1, 2, 1, 3, 0]);
    }
}
