use crate::function::DecodedFn;
use crate::register_use::{Use, spread};
use arm64::PhysReg;
use isa::{BranchKind, Effects};
use std::collections::{BTreeMap, BTreeSet};

/// An async function gets its context here. For other functions it belongs to the caller.
const CONTEXT: PhysReg = PhysReg::Gp(22);

/// Finds all async functions. The compiler does not list the small ones that it adds itself. They
/// are only reached by jumps. Code that clang moved out of other functions is called instead, and
/// can also read their context.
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
    let called: BTreeSet<u64> = effects
        .values()
        .flatten()
        .filter_map(|effects| match effects.branch {
            BranchKind::Call(target) => Some(target),
            _ => None,
        })
        .collect();
    let others = funcs.values().filter(|f| !found.contains(&f.start) && !called.contains(&f.start));
    let uses: BTreeMap<u64, Use> = others
        .map(|f| {
            let effects = &effects[&f.start];
            let mut used = Use::new(f, effects, CONTEXT);
            // Some functions of the Swift runtime get their context as an argument.
            used.jumps.extend(tail_calls(f, effects));
            (f.start, used)
        })
        .collect();
    spread(&mut found, &uses, |used, is_async| {
        used.is_read
            || used.jumps.iter().any(|target| imported.contains(target) || is_async(target))
    });
    found
}

/// Only async functions can jump to other ones, because those need a context of their own.
fn tail_calls(f: &DecodedFn, effects: &[Effects]) -> BTreeSet<u64> {
    let index = f.index();
    let jumps = f.insns.iter().zip(effects).filter_map(|(&(addr, _), effects)| {
        let is_jump = matches!(effects.branch, BranchKind::Jump(_));
        is_jump.then(|| f.jump_targets(addr, effects.branch))
    });
    jumps.flatten().filter(|target| !index.contains_key(target)).collect()
}
