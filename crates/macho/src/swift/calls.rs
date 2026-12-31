//! What is known about the arguments and results of functions from other libraries.
use super::mangling::first;
use super::{OwnTypes, RUNTIME_PREFIX, SwiftArgs, mangling};
use crate::parse::Image;
use arm64::RegSet;
use std::collections::BTreeMap;

/// How many arguments the runtime functions have that programs call most. They return at most one
/// result and no error.
const RUNTIME_ARGS: [(&str, usize); 13] = [
    ("swift_allocObject", 3),
    ("swift_arrayDestroy", 3),
    ("swift_arrayInitWithCopy", 4),
    ("swift_beginAccess", 4),
    ("swift_bridgeObjectRelease", 1),
    ("swift_bridgeObjectRetain", 1),
    ("swift_deallocClassInstance", 3),
    ("swift_endAccess", 1),
    ("swift_isUniquelyReferenced_native", 1),
    ("swift_isUniquelyReferenced_nonNull_native", 1),
    ("swift_once", 3),
    ("swift_release_n", 2),
    ("swift_retain_n", 2),
];
/// No function of the runtime has more.
const MAX_RUNTIME_ARGS: usize = 6;
/// Larger numbers of arguments use the stack on x86_64.
const MAX_ARGS: usize = 6;
const RUNTIME_RESULTS: RegSet = RegSet::gp(0..=1).union(RegSet::gp(21..=21));
/// The result pointer, `self` and the error. Names do not count them as arguments.
const OTHER_ARGS: RegSet = RegSet::gp(8..=8).union(RegSet::gp(20..=21));

impl Image {
    /// The registers that can hold arguments of the functions behind stubs. Only functions that
    /// get all of them in registers on both architectures are included.
    #[must_use]
    pub fn swift_stub_args(&self, args: &BTreeMap<u64, SwiftArgs>) -> BTreeMap<u64, RegSet> {
        let async_stubs = self.async_stubs();
        let stubs = self
            .swift_stubs()
            .into_iter()
            .filter(|(addr, name)| !async_stubs.contains(addr) && !self.exports.contains_key(name));
        let regs = |addr: &u64, name: &str| {
            if let Some(count) = runtime_args(name) {
                return Some(first(count, RegSet::gp));
            }
            if name.starts_with(RUNTIME_PREFIX) {
                return Some(first(MAX_RUNTIME_ARGS, RegSet::gp) | OTHER_ARGS);
            }
            let args = args.get(addr)?;
            let count = args.most.filter(|&most| most <= MAX_ARGS)?;
            Some(first(count, RegSet::gp) | first(args.floats, RegSet::vec) | OTHER_ARGS)
        };
        stubs.filter_map(|(addr, name)| Some((addr, regs(&addr, &name)?))).collect()
    }

    /// The registers with results of the functions and stubs whose names tell them.
    #[must_use]
    pub fn swift_results(&self, inputs: impl Fn(u64) -> RegSet) -> BTreeMap<u64, RegSet> {
        if !self.has_swift() {
            return BTreeMap::new();
        }
        let types = OwnTypes::new(self, &inputs);
        let local = &self.swift.local_names;
        let own = self.exports.iter().map(|(name, &addr)| (addr, name.as_str()));
        let other = local.iter().chain(&self.stubs).map(|(&addr, name)| (addr, name.as_str()));
        let named = other.chain(own).chain(self.named_methods());
        let results = |name: &str| {
            if runtime_args(name).is_some() {
                return Some(RegSet::gp(0..=0));
            }
            if name.starts_with(RUNTIME_PREFIX) {
                return Some(RUNTIME_RESULTS);
            }
            mangling::results(name, &types)
        };
        named.filter_map(|(addr, name)| Some((addr, results(name)?))).collect()
    }
}

fn runtime_args(name: &str) -> Option<usize> {
    RUNTIME_ARGS.iter().find(|(function, _)| *function == name).map(|&(_, count)| count)
}
