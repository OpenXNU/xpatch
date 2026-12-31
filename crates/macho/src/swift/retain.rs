use crate::fixups::Fixup;
use crate::parse::Image;
use std::collections::BTreeMap;

const RETAIN: &str = "swift_retain";
const RELEASE: &str = "swift_release";
const REGISTER_SEPARATOR: &str = "_x";

/// A function of the Swift runtime that counts references. On arm64 there are variants for most
/// registers, which only change x0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Retain {
    pub function: &'static str,
    pub returns_object: bool,
    pub register: Option<u8>,
}

impl Retain {
    fn from_symbol(name: &str) -> Option<Self> {
        [(RETAIN, true), (RELEASE, false)].into_iter().find_map(|(function, returns_object)| {
            let suffix = name.strip_prefix(function)?;
            let register = match suffix.strip_prefix(REGISTER_SEPARATOR) {
                Some(number) => Some(number.parse().ok()?),
                None if suffix.is_empty() => None,
                None => return None,
            };
            Some(Self { function, returns_object, register })
        })
    }
}

impl Image {
    /// The variants for a register do not exist on x86_64. The stubs keep their names.
    pub fn bind_plain_retains(&mut self) {
        for fixup in &mut self.fixups {
            if let Fixup::Bind { symbol, .. } = fixup
                && let Some(Retain { function, register: Some(_), .. }) =
                    Retain::from_symbol(symbol)
                && !self.exports.contains_key(symbol)
            {
                *symbol = function.to_owned();
            }
        }
    }

    #[must_use]
    pub fn retain_stubs(&self) -> BTreeMap<u64, Retain> {
        let stubs = self.stubs.iter().filter(|(_, name)| !self.exports.contains_key(*name));
        stubs.filter_map(|(&addr, name)| Some((addr, Retain::from_symbol(name)?))).collect()
    }
}
