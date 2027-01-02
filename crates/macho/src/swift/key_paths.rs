use super::Metadata;
use super::references::{WORD, section_words};
use crate::parse::{MachoError, Section};

const KIND_SHIFT: u32 = 24;
const KIND: u32 = 0x7f;
const EXTERNAL: u32 = 0;
const COMPUTED: u32 = 2;
const OPTIONAL: u32 = 4;

/// Such a property has no other data. In a key path this header means `EXTERNAL`.
const TRIVIAL_PROPERTY: u32 = 0;

const PAYLOAD: u32 = 0xff_ffff;
const STORED_PAYLOAD: u32 = 0x7f_ffff;
const OFFSET_FOLLOWS: u32 = 0x7f_fffe;
const OFFSET_IN_POINTER: u32 = 0x7f_fffd;

const SETTABLE: u32 = 0x40_0000;
const ID_IS_NUMBER: u32 = 0x30_0000;
const HAS_ARGUMENTS: u32 = 0x8_0000;
const ID_RESOLUTION: u32 = 0xf;
const ID_IS_ABSOLUTE: u32 = 3;

const ONCE_ALIGN: u64 = 8;
const COMPONENTS_OFFSET: u64 = 6 * WORD;
const BUFFER_BYTES: u32 = 0xff_ffff;
/// Always zero in the word with the number of bytes.
const BUFFER_RESERVED: u32 = 0x1f00_0000;

impl Metadata<'_> {
    /// Nothing but code refers to key paths. They start with a variable for the finished key
    /// path or a generic environment, and the names of two types.
    pub(super) fn find_key_paths(
        &mut self,
        section: &Section,
        names: &Section,
    ) -> Result<(), MachoError> {
        for start in section_words(section).step_by(2) {
            if start + COMPONENTS_OFFSET > section.addr + section.size {
                break;
            }
            let is_name = |target: u64| (names.addr..names.addr + names.size).contains(&target);
            let environment = self.refs.peek(start + WORD)?;
            let starts_key_path = match self.refs.peek(start)? {
                Some(once) => {
                    once.is_multiple_of(ONCE_ALIGN)
                        && self.refs.is_data(once)
                        && environment.is_none_or(is_name)
                }
                None => environment.is_some_and(is_name),
            };
            let is_key_path = starts_key_path
                && self.refs.peek(start + 2 * WORD)?.is_some_and(is_name)
                && self.refs.peek(start + 3 * WORD)?.is_some_and(is_name)
                && self.refs.word(start + COMPONENTS_OFFSET - WORD)? & BUFFER_RESERVED == 0;
            if is_key_path {
                self.read_key_path(start)?;
            }
        }
        Ok(())
    }

    fn read_key_path(&mut self, start: u64) -> Result<(), MachoError> {
        self.read_list(start, 5, 1)?;
        let mut at = start + COMPONENTS_OFFSET;
        let bytes = self.refs.word(at - WORD)? & BUFFER_BYTES;
        let end = at + u64::from(bytes);
        while at < end {
            at = self.read_component(at)?;
            if at < end {
                self.refs.direct(at)?;
                at += WORD;
            }
        }
        Ok(())
    }

    pub(super) fn read_property(&mut self, start: u64) -> Result<(), MachoError> {
        if self.refs.word(start)? != TRIVIAL_PROPERTY {
            self.read_component(start)?;
        }
        Ok(())
    }

    /// Returns the address after the component.
    fn read_component(&mut self, start: u64) -> Result<u64, MachoError> {
        let header = self.refs.word(start)?;
        let mut at = start + WORD;
        match header >> KIND_SHIFT & KIND {
            EXTERNAL => {
                self.refs.indirectable(at)?;
                at = self.read_list(at + WORD, header & PAYLOAD, 1)?;
                // This is used if the other library does not have the property.
                at = self.read_component(at)?;
            }
            COMPUTED => {
                let is_pointer =
                    header & ID_IS_NUMBER == 0 && header & ID_RESOLUTION != ID_IS_ABSOLUTE;
                if is_pointer {
                    self.refs.direct(at)?;
                }
                let functions = 1 + u32::from(header & SETTABLE != 0);
                at = self.read_list(at + WORD, functions, 1)?;
                if header & HAS_ARGUMENTS != 0 {
                    at = self.read_list(at, 3, 1)?;
                }
            }
            OPTIONAL => {}
            _ => match header & STORED_PAYLOAD {
                OFFSET_IN_POINTER => at = self.read_list(at, 1, 1)?,
                OFFSET_FOLLOWS | STORED_PAYLOAD => at += WORD,
                _ => {}
            },
        }
        Ok(at)
    }
}
