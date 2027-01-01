use super::references::{WORD, section_words};
use super::{CONSTANTS, Metadata};
use crate::parse::{MachoError, Section};

/// Kinds of fields that the runtime copies with the help of a function: types of other libraries
/// and enums with one or several payloads.
const KINDS_WITH_FUNCTION: [u8; 3] = [0x0f, 0x11, 0x14];
const RECORD_ALIGN: u64 = 8;
const DISTANCE_OFFSET: u64 = 8;
const RECORD_BYTES: u64 = 16;
const MAX_SKIPPED_BYTES: u64 = 1 << 32;

impl Metadata<'_> {
    /// Layout strings describe how to copy the values of a type. Code and metadata of generic types
    /// refer to them in several ways, so this looks for the records in them.
    pub(super) fn find_layout_functions(
        &mut self,
        sections: &[Section],
        functions: &[u64],
    ) -> Result<(), MachoError> {
        let constants = sections.iter().filter(|section| section.sectname == CONSTANTS);
        for section in constants.filter(|section| section.size >= RECORD_BYTES) {
            let last = section.addr + section.size - RECORD_BYTES;
            let aligned = section_words(section).filter(|at| at % RECORD_ALIGN == 0);
            for at in aligned.take_while(|&at| at <= last) {
                if self.calls_function(at, functions)? {
                    self.refs.direct(at + DISTANCE_OFFSET)?;
                }
            }
        }
        Ok(())
    }

    /// A record has its kind in the highest byte, the bytes before the field, and the distance to
    /// the function in 64 bits.
    fn calls_function(&self, at: u64, functions: &[u64]) -> Result<bool, MachoError> {
        let [skipped @ .., kind] = self.refs.bytes::<8>(at)?;
        let skipped = skipped.iter().rev().fold(0, |sum, &byte| sum << 8 | u64::from(byte));
        if !KINDS_WITH_FUNCTION.contains(&kind) || skipped >= MAX_SKIPPED_BYTES {
            return Ok(false);
        }
        let slot = at + DISTANCE_OFFSET;
        let high = self.refs.word(slot + WORD)?.cast_signed();
        let is_extended = high == self.refs.word(slot)?.cast_signed() >> 31;
        let target = self.refs.peek(slot)?;
        Ok(is_extended && target.is_some_and(|target| functions.binary_search(&target).is_ok()))
    }
}

#[cfg(test)]
mod tests {
    use super::super::references::References;
    use super::*;
    use crate::parse::Segment;

    const TEXT: u64 = 0x1000;
    const FUNCTION: u64 = 0x1040;
    const STRINGS: u64 = 0x2000;

    #[test]
    fn finds_functions_in_layout_strings() {
        let distance = |slot: u64| FUNCTION.wrapping_sub(STRINGS + slot);
        let records = [
            (0x14 << 56 | 8, distance(8)),
            (0x11 << 56, distance(24) + 4),
            (0x02 << 56, distance(40)),
            (0x14 << 56, distance(56) & 0xffff_ffff),
            (0x11 << 56, distance(72)),
        ];
        let words = records.iter().flat_map(|&(kind, distance)| [kind, distance]);
        let content: Vec<u8> = words.flat_map(u64::to_le_bytes).collect();
        let size = content.len() as u64;
        let segment = Segment {
            name: "__TEXT".to_string(),
            vmaddr: STRINGS,
            vmsize: size,
            fileoff: 0,
            filesize: size,
            writable: false,
            content,
        };
        let section = Section {
            segname: "__TEXT".to_string(),
            sectname: CONSTANTS.to_string(),
            addr: STRINGS,
            size,
            align: 8,
            offset: 0,
            flags: 0,
            reserved1: 0,
            reserved2: 0,
        };
        let segments = [segment];
        let mut metadata = Metadata { refs: References::new(&segments, &[]), witnesses: vec![] };
        metadata.find_layout_functions(&[section], &[TEXT, FUNCTION]).unwrap();
        let found: Vec<u64> = metadata.refs.found.keys().copied().collect();
        assert_eq!(found, [STRINGS + 8, STRINGS + 72]);
    }
}
