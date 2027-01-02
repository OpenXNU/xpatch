//! Mangled names in metadata contain references to other metadata.
use super::Metadata;
use super::generics::INVERTED_PROTOCOLS;
use super::references::{References, WORD};
use crate::parse::{MachoError, Section};

const DIRECT_CONTEXT: u8 = 1;
const INDIRECT_CONTEXT: u8 = 2;
const LAST_RELATIVE: u8 = 0x17;
const LAST_ABSOLUTE: u8 = 0x1f;
const UNIQUE_SHAPE: u8 = 0xa;
const SHAPE: u8 = 0xb;
const RELATIVE_BYTES: u64 = 4;
const POINTER_BYTES: u64 = 8;

const ENVIRONMENT_ALIGN: u64 = 4;
const LEVELS_BITS: u32 = 12;
const LEVELS: u32 = (1 << LEVELS_BITS) - 1;
const COUNT_BYTES: u64 = 2;
const REQUIREMENT_FLAGS: u32 = 0x1ff;
/// Real code has much less.
const MAX_LEVELS: u64 = 16;
const MAX_PARAMS: u16 = 255;
const MAX_REQUIREMENTS: u32 = 255;

/// The length of a mangled name without the zero at its end.
pub(super) fn name_length(refs: &References<'_>, start: u64) -> Result<usize, MachoError> {
    let mut at = start;
    loop {
        let [kind] = refs.bytes(at)?;
        at += match kind {
            0 => return Ok((at - start) as usize),
            DIRECT_CONTEXT..=LAST_RELATIVE => 1 + RELATIVE_BYTES,
            _ if kind <= LAST_ABSOLUTE => 1 + POINTER_BYTES,
            _ => 1,
        };
    }
}

impl Metadata<'_> {
    pub(super) fn read_names(&mut self, section: &Section) -> Result<(), MachoError> {
        let mut at = section.addr;
        while at < section.addr + section.size {
            at = match self.environment_params(at)? {
                Some(params) => self.read_environment(at, params)?,
                None => self.read_name(at)?,
            };
        }
        Ok(())
    }

    /// Generic environments are stored between the names. Returns the number of parameters if there
    /// is one at this address. As a reference in a name, its numbers would be larger.
    fn environment_params(&self, start: u64) -> Result<Option<u64>, MachoError> {
        if !start.is_multiple_of(ENVIRONMENT_ALIGN) || self.refs.word(start).is_err() {
            return Ok(None);
        }
        let flags = self.refs.word(start)?;
        let levels = u64::from(flags & LEVELS);
        if levels == 0 || levels > MAX_LEVELS || flags >> LEVELS_BITS > MAX_REQUIREMENTS {
            return Ok(None);
        }
        let mut params = 0;
        for level in 0..levels {
            let count = self.refs.half(start + WORD + level * COUNT_BYTES)?;
            if count <= params || count > MAX_PARAMS {
                return Ok(None);
            }
            params = count;
        }
        Ok(Some(params.into()))
    }

    fn read_environment(&mut self, start: u64, params: u64) -> Result<u64, MachoError> {
        let flags = self.refs.word(start)?;
        let levels = u64::from(flags & LEVELS);
        let requirements = start + WORD + levels * COUNT_BYTES + params;
        let requirements = requirements.next_multiple_of(WORD);
        let mut at = requirements;
        // Swift also counts some that it does not store.
        for _ in 0..flags >> LEVELS_BITS {
            if !self.is_requirement(at) {
                break;
            }
            at = self.read_requirements(at, 1)?;
        }
        while self.is_inverted_requirement(at)? {
            at = self.read_requirements(at, 1)?;
        }
        Ok(at)
    }

    /// The names after the requirements have more bits.
    fn is_requirement(&self, at: u64) -> bool {
        self.refs.word(at).is_ok_and(|flags| flags & !REQUIREMENT_FLAGS == 0)
    }

    /// Swift does not always count the ones for `~Copyable` and `~Escapable`. As a reference in a
    /// name, this kind is not used.
    fn is_inverted_requirement(&self, at: u64) -> Result<bool, MachoError> {
        Ok(self.refs.word(at).is_ok_and(|kind| kind == INVERTED_PROTOCOLS)
            && self.refs.peek(at + WORD)?.is_some_and(|name| name < at))
    }

    /// Returns the address after the name.
    pub(super) fn read_name(&mut self, start: u64) -> Result<u64, MachoError> {
        let mut at = start;
        loop {
            let [kind] = self.refs.bytes(at)?;
            at += 1;
            match kind {
                0 => return Ok(at),
                DIRECT_CONTEXT..=LAST_RELATIVE => {
                    self.read_symbol(at, kind)?;
                    at += RELATIVE_BYTES;
                }
                _ if kind <= LAST_ABSOLUTE => at += POINTER_BYTES,
                _ => {}
            }
        }
    }

    fn read_symbol(&mut self, at: u64, kind: u8) -> Result<(), MachoError> {
        let context = match kind {
            DIRECT_CONTEXT => self.refs.direct(at)?,
            INDIRECT_CONTEXT => self.refs.indirect(at)?,
            UNIQUE_SHAPE | SHAPE => {
                if let Some(shape) = self.refs.direct(at)? {
                    self.read_shape(shape, kind == UNIQUE_SHAPE)?;
                }
                None
            }
            _ => {
                self.refs.direct(at)?;
                None
            }
        };
        context.map_or(Ok(()), |context| self.read_context(context))
    }
}
