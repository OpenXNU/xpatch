use abi::DecodedFn;
use anyhow::Result;
use arm64::{DecodeError, INSN_BYTES};
use isa::Insn;
use isa::branch::Branch;
use macho::Image;
use std::collections::BTreeSet;

/// Unsupported instructions become traps.
pub fn decode_function(image: &Image, start: u64) -> Result<DecodedFn> {
    let insns = decode(image, start)?.into_iter();
    let insns =
        insns.map(|(addr, insn)| (addr, insn.unwrap_or(Insn::Branch(Branch::Trap)))).collect();
    Ok(DecodedFn::new(start, insns, image.exceptions.get(&start)))
}

/// Functions written in assembly can contain data, which also becomes traps.
pub fn decode(image: &Image, start: u64) -> Result<Vec<(u64, Result<Insn, DecodeError>)>> {
    let words = image.function_words(start)?;
    let insns = isa::decode_function(&words);
    let mut insns: Vec<_> = words.iter().map(|&(addr, _)| addr).zip(insns).collect();
    if insns.iter().any(|(_, insn)| insn.is_err())
        && let Some(reachable) = reachable(image, start, &insns)
    {
        for (addr, insn) in &mut insns {
            if !reachable.contains(addr) {
                *insn = Ok(Insn::Branch(Branch::Trap));
            }
        }
    }
    Ok(insns)
}

/// The addresses that the function can get to, if it has no jumps to unknown places.
fn reachable(
    image: &Image,
    start: u64,
    insns: &[(u64, Result<Insn, DecodeError>)],
) -> Option<BTreeSet<u64>> {
    let mut next = vec![start];
    let sites = image.exceptions.get(&start).into_iter().flat_map(|table| &table.call_sites);
    next.extend(sites.filter_map(|site| site.landing_pad));
    let mut seen = BTreeSet::new();
    while let Some(addr) = next.pop() {
        let Some((_, insn)) = addr
            .checked_sub(start)
            .and_then(|offset| insns.get(usize::try_from(offset / INSN_BYTES).ok()?))
        else {
            continue;
        };
        if !seen.insert(addr) {
            continue;
        }
        match insn {
            Ok(Insn::Branch(Branch::Uncond { target })) => next.push(*target),
            Ok(Insn::Branch(
                Branch::Cond { target, .. }
                | Branch::CompareZero { target, .. }
                | Branch::TestBit { target, .. },
            )) => next.extend([*target, addr + INSN_BYTES]),
            Ok(Insn::Branch(Branch::JumpReg { .. })) => return None,
            Ok(Insn::Branch(Branch::Ret { .. } | Branch::Trap)) => {}
            _ => next.push(addr + INSN_BYTES),
        }
    }
    Some(seen)
}
