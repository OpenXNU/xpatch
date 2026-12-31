use super::references::{WORD, section_words};
use super::{CONSTANTS, Metadata, Swift};
use crate::parse::{MachoError, Section};

const LISTS: [&str; 3] = ["__swift_as_entry", "__swift_as_ret", "__swift_as_cont"];
const DATA: &str = "__data";
const RECORD_ALIGN: u64 = 8;
const CONTEXT_ALIGN: u32 = 16;
const MAX_CONTEXT_BYTES: u32 = 1 << 24;

impl Metadata<'_> {
    /// Finds the async functions that the compiler listed, and those with a record of their own.
    pub(super) fn find_async_functions(
        &mut self,
        sections: &[Section],
        functions: &[u64],
        swift: &mut Swift,
    ) -> Result<(), MachoError> {
        for section in sections {
            match section.sectname.as_str() {
                name if LISTS.contains(&name) => {
                    for at in section_words(section) {
                        swift.async_functions.extend(self.refs.direct(at)?);
                    }
                }
                CONSTANTS | DATA if section.size > 0 => {
                    for at in section_words(section).filter(|at| at % RECORD_ALIGN == 0) {
                        if self.is_async_record(section, at, functions)? {
                            let function = self.refs.direct(at)?;
                            swift.async_functions.extend(function);
                            swift.async_records.extend(function.map(|function| (at, function)));
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Pointers to async functions point to the distance to the function and the size of its
    /// context.
    fn is_async_record(
        &self,
        section: &Section,
        at: u64,
        functions: &[u64],
    ) -> Result<bool, MachoError> {
        if at + 2 * WORD > section.addr + section.size || self.refs.found.contains_key(&at) {
            return Ok(false);
        }
        let bytes = self.refs.word(at + WORD)?;
        let is_size = bytes > 0 && bytes < MAX_CONTEXT_BYTES && bytes.is_multiple_of(CONTEXT_ALIGN);
        let target = self.refs.peek(at)?;
        Ok(is_size && target.is_some_and(|target| functions.binary_search(&target).is_ok()))
    }
}
