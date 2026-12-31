use super::Metadata;
use super::references::WORD;
use crate::parse::{MachoError, Section};
use std::collections::BTreeMap;

/// The lower bits of the second word are flags, the others are the number of words after it.
const HAS_UNUSED_BITS: u32 = 1;
const DIRECT_CONTEXT: u8 = 1;
const DESCRIPTOR_SUFFIX: &str = "Mn";
/// Libraries export a symbol for each case of an enum that they can still change.
const CASE_SUFFIX: &str = "WC";
const TOP_BYTE: u32 = 0xff00_0000;
/// Pointers to objects have four unused bits at the top on arm64, but eight on `x86_64`.
pub(super) const UNUSED_ON_ARM64: u32 = 0xf000_0000;
pub(crate) const UNUSED_ON_X86_64: u32 = 0xff00_0000;

impl Metadata<'_> {
    /// Finds public enums that are stored in unused bits of pointers, if other code can rely on
    /// that. Compilers for the two architectures choose different values.
    pub(super) fn read_enums(
        &mut self,
        section: &Section,
        exports: &BTreeMap<String, u64>,
        unused_bits: u32,
    ) -> Result<Vec<String>, MachoError> {
        let mut enums = Vec::new();
        let mut at = section.addr;
        while at < section.addr + section.size {
            let name = self.refs.direct(at)?;
            let flags = self.refs.word(at + WORD)?;
            let words = u64::from(flags >> u16::BITS);
            let mut differs = false;
            for i in 2..words * u64::from(flags & HAS_UNUSED_BITS) {
                let top = self.refs.word(at + WORD + i * WORD)? & TOP_BYTE;
                // The mask consists of pairs of words for pointers.
                differs |= i % 2 == 1 && top == unused_bits;
            }
            at += WORD + words.max(1) * WORD;
            if let Some(name) = name.filter(|_| differs)
                && self.refs.bytes::<1>(name)? == [DIRECT_CONTEXT]
                && let Some(descriptor) = self.refs.peek(name + 1)?
            {
                enums.extend(fixed_name(exports, descriptor));
            }
        }
        Ok(enums)
    }
}

fn fixed_name(exports: &BTreeMap<String, u64>, descriptor: u64) -> Option<String> {
    let mut names = exports.iter().filter(|&(_, &addr)| addr == descriptor);
    let name = names.find_map(|(name, _)| name.strip_suffix(DESCRIPTOR_SUFFIX))?;
    let mut parts =
        exports.range(name.to_string()..).take_while(|(part, _)| part.starts_with(name));
    let can_change = parts.any(|(part, _)| part.ends_with(CASE_SUFFIX));
    (!can_change).then(|| name.to_string())
}
