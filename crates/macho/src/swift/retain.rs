use crate::fixups::Fixup;
use crate::parse::Image;
use std::collections::BTreeMap;

const RETAIN: &str = "swift_retain";
const RELEASE: &str = "swift_release";
const BRIDGE_RETAIN: &str = "swift_bridgeObjectRetain";
const BRIDGE_RELEASE: &str = "swift_bridgeObjectRelease";
const OBJC_RETAIN: &str = "objc_retain";
const OBJC_RELEASE: &str = "objc_release";
const REGISTER_SEPARATOR: &str = "_x";

/// A function of the Swift or Objective-C runtime that counts references. On arm64 there are
/// variants for most registers. Those of Swift only change x0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Retain {
    pub function: &'static str,
    pub returns_object: bool,
    pub register: Option<u8>,
    pub keeps_registers: bool,
}

impl Retain {
    fn from_symbol(name: &str) -> Option<Self> {
        let functions = [
            (RETAIN, true),
            (RELEASE, false),
            (BRIDGE_RETAIN, true),
            (BRIDGE_RELEASE, false),
            (OBJC_RETAIN, true),
            (OBJC_RELEASE, false),
        ];
        functions.into_iter().find_map(|(function, returns_object)| {
            let is_swift = !matches!(function, OBJC_RETAIN | OBJC_RELEASE);
            let suffix = name.strip_prefix(function)?;
            let register = match suffix.strip_prefix(REGISTER_SEPARATOR) {
                Some(number) => Some(number.parse().ok()?),
                None if matches!(function, RETAIN | RELEASE) && suffix.is_empty() => None,
                None => return None,
            };
            let keeps_registers = is_swift && register.is_some();
            Some(Self { function, returns_object, register, keeps_registers })
        })
    }
}

impl Image {
    /// The Swift runtime contains the variants itself. They do not follow any calling convention,
    /// so calls to them are treated like calls of other libraries.
    pub fn leave_out_retain_variants(&mut self) {
        let is_variant =
            |name: &str| Retain::from_symbol(name).is_some_and(|r| r.register.is_some());
        let (variants, others): (BTreeMap<_, _>, _) =
            std::mem::take(&mut self.exports).into_iter().partition(|(name, _)| is_variant(name));
        self.exports = others;
        self.functions.retain(|start| !variants.values().any(|variant| variant == start));
        self.constants.extend(variants.values());
        self.stubs.extend(variants.into_iter().map(|(name, addr)| (addr, name)));
    }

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
