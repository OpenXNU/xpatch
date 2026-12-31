use crate::parse::MachoError;
use std::collections::BTreeMap;

const VERSION: u32 = 1;
const INDEX_ENTRY_BYTES: u32 = 12;
const LSDA_ENTRY_BYTES: u32 = 8;
const REGULAR_PAGE: u32 = 2;
const COMPRESSED_PAGE: u32 = 3;
/// A compressed entry is the number of its encoding and the offset of the function.
const OFFSET_BITS: u32 = 24;
/// Bits of an encoding with the number of the personality function, starting at 1.
const PERSONALITY_SHIFT: u32 = 28;
const PERSONALITY_MASK: u32 = 3;
/// The function is described in `__eh_frame` instead, at the offset in the lower bits.
const MODE_MASK: u32 = 0x0f00_0000;
const MODE_DWARF: u32 = 0x0300_0000;
const DWARF_OFFSET_MASK: u32 = 0x00ff_ffff;

pub(crate) enum Personality {
    Pointer(u32),
    Dwarf(u32),
}

pub(crate) struct ThrowingFunction {
    pub function: u32,
    pub table: u32,
    pub personality: Personality,
}

pub(crate) fn read_functions(
    word: impl Fn(u32) -> Result<u32, MachoError>,
) -> Result<Vec<ThrowingFunction>, MachoError> {
    if word(0)? != VERSION {
        return Err(MachoError::invalid("unknown version of __unwind_info"));
    }
    let (index, count) = (word(20)?, word(24)?);
    let mut out = Vec::new();
    for i in 1..count {
        let entry = index + (i - 1) * INDEX_ENTRY_BYTES;
        let next = entry + INDEX_ENTRY_BYTES;
        let tables = word(entry + 8)?..word(next + 8)?;
        if tables.is_empty() {
            continue;
        }
        let encodings = read_page(&word, word(entry + 4)?, word(entry)?)?;
        for table in tables.step_by(LSDA_ENTRY_BYTES as usize) {
            let function = word(table)?;
            let encoding = encodings.get(&function).copied().unwrap_or(0);
            let personality = match (encoding >> PERSONALITY_SHIFT) & PERSONALITY_MASK {
                0 if encoding & MODE_MASK == MODE_DWARF => {
                    Personality::Dwarf(encoding & DWARF_OFFSET_MASK)
                }
                0 => return Err(MachoError::invalid("exception table without a personality")),
                number => Personality::Pointer(word(word(12)? + (number - 1) * 4)?),
            };
            out.push(ThrowingFunction { function, table: word(table + 4)?, personality });
        }
    }
    Ok(out)
}

fn read_page(
    word: &impl Fn(u32) -> Result<u32, MachoError>,
    page: u32,
    first_function: u32,
) -> Result<BTreeMap<u32, u32>, MachoError> {
    let halves = |offset: u32| word(offset).map(|value| (value & 0xffff, value >> 16));
    let kind = word(page)?;
    let (entries, count) = halves(page + 4)?;
    let entries = page + entries;
    match kind {
        REGULAR_PAGE => {
            (0..count).map(|i| Ok((word(entries + i * 8)?, word(entries + i * 8 + 4)?))).collect()
        }
        COMPRESSED_PAGE => {
            let (own, _) = halves(page + 8)?;
            let (common, common_count) = (word(4)?, word(8)?);
            (0..count)
                .map(|i| {
                    let entry = word(entries + i * 4)?;
                    let number = entry >> OFFSET_BITS;
                    let encoding = match number.checked_sub(common_count) {
                        None => word(common + number * 4)?,
                        Some(number) => word(page + own + number * 4)?,
                    };
                    Ok((first_function + (entry & ((1 << OFFSET_BITS) - 1)), encoding))
                })
                .collect()
        }
        _ => Err(MachoError::invalid("unknown page in __unwind_info")),
    }
}
