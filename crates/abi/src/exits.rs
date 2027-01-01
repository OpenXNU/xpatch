use crate::function::{COPY_START, DecodedFn};
use crate::liveness::Outside;
use crate::plan_error::PlanError;
use arm64::INSN_BYTES;
use isa::branch::Branch;
use isa::{BranchKind, Effects, Insn};
use std::collections::BTreeMap;
use std::ops::Range;

/// What is around the instructions of a function.
#[derive(Debug, Clone)]
pub struct Surroundings {
    /// The section with the function. Code never gets to an address after it.
    pub section: Range<u64>,
    /// The function that this one runs into at its end.
    pub next: Option<u64>,
    /// Other functions that this one jumps into. It gets its own copy of them.
    pub shared: Vec<Shared>,
}

#[derive(Debug, Clone)]
pub struct Shared {
    pub insns: Vec<(u64, Insn)>,
    pub next: Option<u64>,
}

/// Functions written in assembly can leave with a conditional branch, by running into the next
/// one, or by a jump into the middle of another one.
pub(crate) fn leave_by_jumps(insns: &mut Vec<(u64, Insn)>, around: Surroundings) {
    let (Some(&(first, _)), Some(&(last, _))) = (insns.first(), insns.last()) else {
        return;
    };
    let mut free = COPY_START;
    if let Some(next) = around.next {
        let copy = insns.pop().map(|(_, end)| end);
        insns.push((last, jump(free)));
        insns.extend(copy.map(|end| (free, end)));
        insns.push((free + INSN_BYTES, jump(next)));
        free += 2 * INSN_BYTES;
    }
    let mut copies = Vec::new();
    for Shared { insns: code, next } in around.shared {
        let (Some(&(start, _)), Some(&(end, _))) = (code.first(), code.last()) else {
            continue;
        };
        let begin = insns.len();
        insns.extend(code.into_iter().map(|(addr, insn)| (addr - start + free, insn)));
        let moved = |target: &mut u64| {
            if (start..=end).contains(target) {
                *target = *target - start + free;
            }
        };
        insns[begin..].iter_mut().filter_map(|(_, insn)| target(insn)).for_each(moved);
        copies.push((start + INSN_BYTES..end + INSN_BYTES, free));
        free += end - start + INSN_BYTES;
        insns.extend(next.map(|next| (free, jump(next))));
        free += 2 * INSN_BYTES;
    }
    let mut jumps = BTreeMap::new();
    for (_, insn) in insns.iter_mut() {
        let is_jump = matches!(insn, Insn::Branch(Branch::Uncond { .. }));
        let Some(target) = target(insn).filter(|target| !(first..=last).contains(target)) else {
            continue;
        };
        if *target >= COPY_START {
            continue;
        }
        if let Some((range, copy)) = copies.iter().find(|(range, _)| range.contains(target)) {
            *target = *target + INSN_BYTES - range.start + copy;
        } else if !is_jump {
            *target = jumps
                .entry(*target)
                .or_insert_with_key(|&target| {
                    let is_code = around.section.contains(&target);
                    let leave = if is_code { jump(target) } else { Insn::Branch(Branch::Trap) };
                    free += INSN_BYTES;
                    (free - INSN_BYTES, leave)
                })
                .0;
        }
    }
    insns.extend(jumps.into_values());
    insns.sort_unstable_by_key(|&(addr, _)| addr);
}

fn jump(target: u64) -> Insn {
    Insn::Branch(Branch::Uncond { target })
}

/// Where a branch inside the function goes.
fn target(insn: &mut Insn) -> Option<&mut u64> {
    match insn {
        Insn::Branch(
            Branch::Uncond { target }
            | Branch::Cond { target, .. }
            | Branch::CompareZero { target, .. }
            | Branch::TestBit { target, .. },
        ) => Some(target),
        _ => None,
    }
}

/// Every branch has to lead to a function, or stay in its own. Returns the functions where one does
/// not.
pub(crate) fn check_targets(
    funcs: &BTreeMap<u64, DecodedFn>,
    effects: &BTreeMap<u64, Vec<Effects>>,
    outside: &Outside<'_>,
) -> BTreeMap<u64, PlanError> {
    let mut errors = BTreeMap::new();
    for (f, effects) in funcs.values().zip(effects.values()) {
        for (&(addr, _), e) in f.insns.iter().zip(effects) {
            let (BranchKind::Call(target) | BranchKind::Jump(target)) = e.branch else {
                continue;
            };
            let is_inside = || f.insns.binary_search_by_key(&target, |&(addr, _)| addr).is_ok();
            let is_function = funcs.contains_key(&target) || outside.natives.contains_key(&target);
            if !is_function && !is_inside() {
                let reason = format!("no function starts at {target:#x}");
                errors.insert(f.start, PlanError::new(addr, reason));
            }
        }
    }
    errors
}
