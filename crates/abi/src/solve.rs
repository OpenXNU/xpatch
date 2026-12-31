//! Finds the registers that hold arguments and results, by following them through all functions.
use crate::function::DecodedFn;
use crate::liveness::{FnInfo, Outside, SWIFT_ERROR};
use arm64::RegSet;
use isa::{BranchKind, Effects};
use std::collections::{BTreeMap, BTreeSet};

/// The frame pointer and return address of the caller.
const LINKS: RegSet = RegSet::gp(29..=30);

pub(crate) fn iterate_liveness(
    funcs: &BTreeMap<u64, DecodedFn>,
    outside: &Outside<'_>,
    noreturn: &BTreeSet<u64>,
    info: &mut BTreeMap<u64, FnInfo>,
) {
    let mut changed = true;
    while changed {
        changed = false;
        for (&start, f) in funcs {
            let entry_in = solve_function(f, outside, noreturn, info, &mut changed);
            if info[&start].live_in != entry_in {
                if let Some(fi) = info.get_mut(&start) {
                    fi.live_in = entry_in;
                }
                changed = true;
            }
        }
    }
}

struct SolveCtx<'a> {
    f: &'a DecodedFn,
    idx_by_addr: &'a BTreeMap<u64, usize>,
    outside: &'a Outside<'a>,
    noreturn: &'a BTreeSet<u64>,
}

fn solve_function(
    f: &DecodedFn,
    outside: &Outside<'_>,
    noreturn: &BTreeSet<u64>,
    info: &mut BTreeMap<u64, FnInfo>,
    outer_changed: &mut bool,
) -> RegSet {
    let n = f.insns.len();
    if n == 0 {
        return RegSet::EMPTY;
    }
    let idx_by_addr = f.index();
    let ctx = SolveCtx { f, idx_by_addr: &idx_by_addr, outside, noreturn };
    let clobbered = outside.convention.clobbered;
    let restored = info[&f.start].restored;
    let mut ins = vec![RegSet::EMPTY; n];
    let mut outs = vec![RegSet::EMPTY; n];
    let mut inner = true;
    while inner {
        inner = false;
        for i in (0..n).rev() {
            let eff = info[&f.start].effects[i];
            let out_s = step_out(i, eff, &ins, &ctx, info, outer_changed);
            let mut in_s = if matches!(eff.branch, BranchKind::CallIndirect { .. }) {
                let is_kept = info[&f.start].calls.keeps_error.contains(&f.insns[i].0);
                let clobbered = if is_kept { clobbered - SWIFT_ERROR } else { clobbered };
                info[&f.start].possible_args[i] | eff.trace.reads | (out_s - clobbered)
            } else {
                step_in(eff, out_s, restored, outside, info, outer_changed)
            };
            if let Some(pad) = f.landing_pads.get(&f.insns[i].0)
                && let Some(&j) = idx_by_addr.get(&pad.target)
            {
                in_s |= ins[j] - clobbered;
            }
            if out_s != outs[i] || in_s != ins[i] {
                outs[i] = out_s;
                ins[i] = in_s;
                inner = true;
            }
        }
    }
    let entry_in = ins[0] - info[&f.start].undefined;
    if let Some(own) = info.get_mut(&f.start) {
        own.links |= ins[0] & LINKS;
    }
    entry_in - LINKS
}

fn step_out(
    i: usize,
    eff: Effects,
    ins: &[RegSet],
    ctx: &SolveCtx<'_>,
    info: &mut BTreeMap<u64, FnInfo>,
    outer_changed: &mut bool,
) -> RegSet {
    let fall = ctx.f.next(i, eff.branch).map_or(RegSet::EMPTY, |j| ins[j]);
    match eff.branch {
        BranchKind::Trap | BranchKind::CallIndirect { returns: false } => RegSet::EMPTY,
        BranchKind::Call(t) if ctx.noreturn.contains(&t) => RegSet::EMPTY,
        BranchKind::Fallthrough | BranchKind::Call(_) | BranchKind::CallIndirect { .. } => fall,
        BranchKind::JumpIndirect => match ctx.f.jump_tables.get(&ctx.f.insns[i].0) {
            Some(targets) => targets
                .iter()
                .filter_map(|target| ctx.idx_by_addr.get(target))
                .fold(RegSet::EMPTY, |all, &j| all | ins[j]),
            None => {
                let own = &info[&ctx.f.start];
                let is_kept = own.calls.keeps_error.contains(&ctx.f.insns[i].0);
                let kept = if is_kept { own.live_out & SWIFT_ERROR } else { RegSet::EMPTY };
                own.possible_args[i] | kept
            }
        },
        BranchKind::Ret => info[&ctx.f.start].live_out,
        BranchKind::CondJump(t) => {
            fall | ctx.idx_by_addr.get(&t).map_or(RegSet::EMPTY, |&j| ins[j])
        }
        BranchKind::Jump(t) => {
            if let Some(&j) = ctx.idx_by_addr.get(&t) {
                ins[j]
            } else if let Some(nat) = ctx.outside.natives.get(&t) {
                nat.arg_regs | (info[&ctx.f.start].live_out - nat.clobbered)
            } else if info.contains_key(&t) {
                let all_results = info[&ctx.f.start].live_out;
                let want = all_results - info[&t].no_results;
                if let Some(callee) = info.get_mut(&t)
                    && !want.is_subset(callee.live_out)
                {
                    callee.live_out |= want;
                    *outer_changed = true;
                }
                info[&t].live_in | (all_results - info[&t].live_out)
            } else {
                RegSet::ALL
            }
        }
    }
}

fn step_in(
    eff: Effects,
    out_s: RegSet,
    restored: RegSet,
    outside: &Outside<'_>,
    info: &mut BTreeMap<u64, FnInfo>,
    outer_changed: &mut bool,
) -> RegSet {
    if let BranchKind::Call(target) = eff.branch {
        let clobbered = outside.convention.clobbered;
        if let Some(nat) = outside.natives.get(&target) {
            return nat.arg_regs | (out_s - nat.clobbered);
        }
        if !info.contains_key(&target) {
            return RegSet::ALL;
        }
        let needed = (out_s & clobbered) - info[&target].no_results;
        if let Some(callee) = info.get_mut(&target)
            && !needed.is_subset(callee.live_out)
        {
            callee.live_out |= needed;
            *outer_changed = true;
        }
        return info[&target].live_in | (out_s - info[&target].live_out);
    }
    let saved_for_caller = eff.trace.sp.spilled & restored;
    ((eff.trace.reads - saved_for_caller) | (out_s - eff.trace.writes)) - RegSet::SP
}
