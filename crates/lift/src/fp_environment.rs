use abi::DecodedFn;
use isa::Insn;
use isa::branch::Branch;
use macho::Image;
use std::collections::{BTreeMap, BTreeSet};

/// Functions in which LLVM must not move floating-point instructions. A function that only calls
/// one of them could do so to change the rounding mode.
pub fn strict_functions(image: &Image, decoded: &BTreeMap<u64, DecodedFn>) -> BTreeSet<u64> {
    let uses_it = |f: &DecodedFn| {
        f.insns.iter().any(|&(_, insn)| isa::uses_fp_environment(insn))
            || called(f)
                .any(|target| image.stubs.get(&target).is_some_and(|name| patch::is_fenv(name)))
    };
    let direct: BTreeSet<u64> = decoded.values().filter(|f| uses_it(f)).map(|f| f.start).collect();
    let callers = decoded.values().filter(|f| called(f).any(|target| direct.contains(&target)));
    callers.map(|f| f.start).chain(direct.iter().copied()).collect()
}

fn called(f: &DecodedFn) -> impl Iterator<Item = u64> {
    f.insns.iter().filter_map(|&(_, insn)| match insn {
        Insn::Branch(Branch::Call { target } | Branch::Uncond { target }) => Some(target),
        _ => None,
    })
}
