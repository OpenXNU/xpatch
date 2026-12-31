use abi::{DecodedFn, Shared, Surroundings};
use anyhow::Result;
use arm64::{DecodeError, INSN_BYTES};
use isa::Insn;
use isa::branch::Branch;
use macho::Image;
use std::collections::BTreeSet;

type Code = Vec<(u64, Result<Insn, DecodeError>)>;

/// Unsupported instructions become traps.
pub fn decode_function(image: &Image, start: u64) -> Result<DecodedFn> {
    let insns = decode(image, start)?;
    let around = Surroundings {
        section: image.section_at(start).map_or(start..start, |s| s.addr..s.addr + s.size),
        next: next_function(image, start, &insns),
        shared: shared_code(image, start, &insns)?,
    };
    Ok(DecodedFn::new(start, without_errors(insns), image.exceptions.get(&start), around))
}

fn without_errors(insns: Code) -> Vec<(u64, Insn)> {
    let trap = Insn::Branch(Branch::Trap);
    insns.into_iter().map(|(addr, insn)| (addr, insn.unwrap_or(trap))).collect()
}

/// The functions that this one jumps into the middle of.
fn shared_code(image: &Image, start: u64, insns: &Code) -> Result<Vec<Shared>> {
    let mut found = BTreeSet::from([start]);
    let mut out = Vec::new();
    let mut targets = shared_targets(image, insns);
    while let Some(target) = targets.pop() {
        let next = image.functions.partition_point(|&function| function < target);
        let Some(&function) = next.checked_sub(1).and_then(|index| image.functions.get(index))
        else {
            continue;
        };
        if image.section_at(function).is_none_or(|s| s.addr + s.size <= target)
            || image.exceptions.contains_key(&function)
            || !found.insert(function)
        {
            continue;
        }
        let code = decode(image, function)?;
        targets.extend(shared_targets(image, &code));
        let next = next_function(image, function, &code);
        out.push(Shared { insns: without_errors(code), next });
    }
    Ok(out)
}

fn shared_targets(image: &Image, insns: &Code) -> Vec<u64> {
    let (Some(&(first, _)), Some(&(last, _))) = (insns.first(), insns.last()) else {
        return Vec::new();
    };
    let targets = insns.iter().filter_map(|(_, insn)| match insn {
        Ok(Insn::Branch(
            Branch::Uncond { target }
            | Branch::Cond { target, .. }
            | Branch::CompareZero { target, .. }
            | Branch::TestBit { target, .. },
        )) => Some(*target),
        _ => None,
    });
    let outside = targets.filter(|target| !(first..=last).contains(target));
    outside.filter(|&target| image.in_text(target) && !image.is_function(target)).collect()
}

/// The function that comes next, if this one runs into it. Calls at the end never return.
fn next_function(image: &Image, start: u64, insns: &Code) -> Option<u64> {
    let (last, Ok(insn)) = insns.last()? else {
        return None;
    };
    let is_end = matches!(
        insn,
        Insn::Branch(
            Branch::Uncond { .. }
                | Branch::Call { .. }
                | Branch::CallReg { .. }
                | Branch::JumpReg { .. }
                | Branch::Ret { .. }
                | Branch::Trap
        )
    );
    let next = Some(last + INSN_BYTES).filter(|&next| !is_end && image.is_function(next))?;
    reachable(image, start, insns)?.contains(last).then_some(next)
}

/// Functions written in assembly can contain data, which also becomes traps.
pub fn decode(image: &Image, start: u64) -> Result<Code> {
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
fn reachable(image: &Image, start: u64, insns: &Code) -> Option<BTreeSet<u64>> {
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
