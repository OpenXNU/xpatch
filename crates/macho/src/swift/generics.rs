use super::Metadata;
use super::references::WORD;
use crate::parse::MachoError;

pub(super) const REQUIREMENT_BYTES: u64 = 12;
const HEADER_BYTES: u64 = 8;
const SHAPE_BYTES: u64 = 8;
const VALUE_BYTES: u64 = 4;
const HAS_PACKS: u16 = 1;
const HAS_CONDITIONAL_PROTOCOLS: u16 = 2;
const HAS_VALUES: u16 = 4;

const REQUIREMENT_KIND: u32 = 0x1f;
const PROTOCOL: u32 = 0;
const SAME_CONFORMANCE: u32 = 3;
pub(super) const INVERTED_PROTOCOLS: u32 = 5;
const LAYOUT: u32 = 0x1f;

const PATTERN_HAS_EXTRA_DATA: u32 = 1;
const PATTERN_HAS_MEMBERS: u32 = 1 << 31;
const PATTERN_BYTES: u64 = 12;
const CLASS_PATTERN_BYTES: u64 = 32;
const VALUE_PATTERN_BYTES: u64 = 16;
const PARTIAL_PATTERN_BYTES: u64 = 8;

impl Metadata<'_> {
    /// Returns the address after the parameters and requirements of a generic context.
    pub(super) fn read_generics(&mut self, start: u64) -> Result<u64, MachoError> {
        let params = u64::from(self.refs.half(start)?);
        let requirements = self.refs.half(start + 2)?;
        let flags = self.refs.half(start + 6)?;
        let mut at = start + HEADER_BYTES + params.next_multiple_of(WORD);
        at = self.read_requirements(at, requirements.into())?;
        if flags & HAS_PACKS != 0 {
            at += WORD + u64::from(self.refs.half(at)?) * SHAPE_BYTES;
        }
        if flags & HAS_CONDITIONAL_PROTOCOLS != 0 {
            at = self.read_conditional_protocols(at)?;
        }
        if flags & HAS_VALUES != 0 {
            at += WORD + u64::from(self.refs.word(at)?) * VALUE_BYTES;
        }
        Ok(at)
    }

    /// A set of protocols, the end of the requirements of each one, and the requirements.
    fn read_conditional_protocols(&mut self, start: u64) -> Result<u64, MachoError> {
        let protocols = u64::from(self.refs.half(start)?.count_ones());
        let end = start + 2 + protocols * 2;
        let requirements = if protocols == 0 { 0 } else { self.refs.half(end - 2)? };
        self.read_requirements(end.next_multiple_of(WORD), requirements.into())
    }

    pub(super) fn read_requirements(&mut self, start: u64, count: u32) -> Result<u64, MachoError> {
        let mut at = start;
        for _ in 0..count {
            self.refs.direct(at + WORD)?;
            let value = at + 2 * WORD;
            match self.refs.word(at)? & REQUIREMENT_KIND {
                PROTOCOL => {
                    self.refs.indirectable_with_flag(value)?;
                }
                SAME_CONFORMANCE => {
                    self.refs.indirectable(value)?;
                }
                INVERTED_PROTOCOLS | LAYOUT => {}
                _ => {
                    self.refs.direct(value)?;
                }
            }
            at += REQUIREMENT_BYTES;
        }
        Ok(at)
    }

    pub(super) fn read_pattern(&mut self, start: u64, is_class: bool) -> Result<(), MachoError> {
        self.refs.direct(start)?;
        self.refs.direct(start + WORD)?;
        let flags = self.refs.word(start + 2 * WORD)?;
        let mut at = start + PATTERN_BYTES;
        if is_class {
            self.refs.direct(at)?;
            self.refs.direct(at + WORD)?;
            at = start + CLASS_PATTERN_BYTES;
        } else {
            self.refs.indirectable(at)?;
            at = start + VALUE_PATTERN_BYTES;
        }
        if flags & PATTERN_HAS_EXTRA_DATA != 0 {
            self.refs.direct(at)?;
            at += PARTIAL_PATTERN_BYTES;
        }
        if is_class && flags & PATTERN_HAS_MEMBERS != 0 {
            self.refs.direct(at)?;
        }
        Ok(())
    }
}
