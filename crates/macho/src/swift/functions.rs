use super::Metadata;
use super::references::WORD;
use crate::parse::{MachoError, Section};

/// Flags and the number of entries.
const LIST_HEADER_BYTES: u64 = 2 * WORD;
const SCOPE_BYTES: u64 = 2 * WORD;
const OPAQUE_REPLACEMENT_BYTES: u64 = 2 * WORD;
const REPLACEMENT_BYTES: u64 = 4 * WORD;
const ACCESSIBLE_BYTES: usize = 5 * WORD as usize;

impl Metadata<'_> {
    /// Functions that replace `dynamic` functions.
    pub(super) fn read_replacements(&mut self, section: &Section) -> Result<(), MachoError> {
        self.for_each(section, SCOPE_BYTES, |metadata, entry| {
            let Some(scope) = metadata.refs.direct(entry)? else {
                return Ok(());
            };
            for i in 0..u64::from(metadata.refs.word(scope + WORD)?) {
                let at = scope + LIST_HEADER_BYTES + i * REPLACEMENT_BYTES;
                if let Some(replaced) = metadata.refs.indirectable(at)? {
                    metadata.refs.direct(replaced)?;
                }
                metadata.read_list(at + WORD, 2, 1)?;
            }
            Ok(())
        })
    }

    pub(super) fn read_opaque_replacements(&mut self, section: &Section) -> Result<(), MachoError> {
        self.for_each(section, OPAQUE_REPLACEMENT_BYTES, |metadata, entry| {
            for at in [entry, entry + WORD] {
                if let Some(context) = metadata.refs.indirectable(at)? {
                    metadata.read_context(context)?;
                }
            }
            Ok(())
        })
    }

    /// Functions that can be called by name, like those of distributed actors.
    pub(super) fn read_accessible(&mut self, section: &Section) -> Result<(), MachoError> {
        for start in (section.addr..section.addr + section.size).step_by(ACCESSIBLE_BYTES) {
            self.read_list(start, 4, 1)?;
        }
        Ok(())
    }

    /// Each library that is linked in has a list of its own.
    fn for_each(
        &mut self,
        section: &Section,
        entry_bytes: u64,
        read: impl Fn(&mut Self, u64) -> Result<(), MachoError>,
    ) -> Result<(), MachoError> {
        let mut at = section.addr;
        while at < section.addr + section.size {
            let count = u64::from(self.refs.word(at + WORD)?);
            at += LIST_HEADER_BYTES;
            for i in 0..count {
                read(self, at + i * entry_bytes)?;
            }
            at += count * entry_bytes;
        }
        Ok(())
    }
}
