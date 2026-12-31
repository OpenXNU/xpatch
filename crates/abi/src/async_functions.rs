use crate::function::DecodedFn;
use crate::register_use::{Use, spread};
use arm64::PhysReg;
use isa::Effects;
use std::collections::{BTreeMap, BTreeSet};

/// An async function gets its context here. For other functions it belongs to the caller.
const CONTEXT: PhysReg = PhysReg::Gp(22);
/// Finds all async functions. The compiler does not list the small ones that it adds itself.
pub(crate) fn find_async_functions(
    funcs: &BTreeMap<u64, DecodedFn>,
    effects: &BTreeMap<u64, Vec<Effects>>,
    listed: &BTreeSet<u64>,
    imported: &BTreeSet<u64>,
) -> BTreeSet<u64> {
    let mut found: BTreeSet<u64> = funcs
        .values()
        .filter(|f| listed.contains(&f.start) || f.has_async_frame)
        .map(|f| f.start)
        .collect();
    let others = funcs.values().filter(|f| !found.contains(&f.start));
    let uses: BTreeMap<u64, Use> =
        others.map(|f| (f.start, Use::new(f, &effects[&f.start], CONTEXT))).collect();
    spread(&mut found, &uses, |used, is_async| {
        used.is_read
            || used.jumps.iter().any(|target| imported.contains(target) || is_async(target))
    });
    found
}
