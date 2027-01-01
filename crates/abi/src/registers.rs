use crate::function::DecodedFn;
use crate::liveness::{CALLEE_SAVED, Outside};
use arm64::{Reg, RegSet};
use isa::{BranchKind, Effects};
use std::collections::BTreeSet;

const TEMPORARY: RegSet = RegSet::gp(9..=17).union(RegSet::vec(16..=31));

pub(crate) struct RegisterSummary {
    pub used: RegSet,
    pub restored: RegSet,
    /// Registers that are both saved and restored belong to the caller. If they are read before
    /// they are written, the value does not matter.
    pub undefined: RegSet,
    /// Those of the registers for temporary values that are saved and restored anyway.
    pub preserved: RegSet,
}

pub(crate) fn summarize_registers(
    f: &DecodedFn,
    effects: &[Effects],
    outside: &Outside<'_>,
    noreturn: &BTreeSet<u64>,
) -> RegisterSummary {
    let (mut used, mut spilled) = (RegSet::EMPTY, RegSet::EMPTY);
    let mut restored = RegSet::from(Reg::LR);
    // The unwinder leaves the exception and the selector there.
    if !f.landing_pads.is_empty() {
        used |= RegSet::gp(0..=1);
    }
    // A function without a return does not restore anything.
    let mut can_stop = noreturn.contains(&f.start);
    for &e in effects {
        can_stop |= match e.branch {
            BranchKind::Trap | BranchKind::CallIndirect { returns: false } => true,
            BranchKind::Call(t) => noreturn.contains(&t),
            _ => false,
        };
        used |= e.trace.reads | e.trace.writes;
        spilled |= e.trace.sp.spilled;
        restored |= e.trace.sp.restored & CALLEE_SAVED;
        match e.branch {
            BranchKind::Call(t) | BranchKind::Jump(t) => {
                if let Some(nat) = outside.natives.get(&t) {
                    used |= nat.arg_regs | nat.ret_regs;
                }
            }
            BranchKind::CallIndirect { .. } | BranchKind::JumpIndirect => {
                used |= outside.convention.args | outside.convention.results;
            }
            _ => {}
        }
    }
    let undefined = (restored & spilled) - outside.convention.special;
    if can_stop {
        // Registers are saved but not restored before a call that does not return.
        restored |= CALLEE_SAVED;
    }
    let preserved = find_preserved(effects);
    let restored = (restored | preserved) - outside.convention.special;
    RegisterSummary { used, restored, undefined, preserved }
}

/// C++ functions for thread-local variables save all registers, and their callers rely on it.
fn find_preserved(effects: &[Effects]) -> RegSet {
    let is_exit = |branch: BranchKind| branch == BranchKind::Ret;
    let (mut saved, mut written) = (RegSet::EMPTY, RegSet::EMPTY);
    for e in effects.iter().take_while(|e| e.branch == BranchKind::Fallthrough) {
        saved |= (e.trace.sp.spilled & TEMPORARY) - written;
        written |= e.trace.writes;
    }
    if !effects.iter().any(|e| is_exit(e.branch)) {
        return RegSet::EMPTY;
    }
    for (exit, _) in effects.iter().enumerate().filter(|(_, e)| is_exit(e.branch)) {
        let block = effects[..exit].iter().rev();
        let (mut restored, mut written) = (RegSet::EMPTY, RegSet::EMPTY);
        for e in block.take_while(|e| e.branch == BranchKind::Fallthrough) {
            restored |= e.trace.sp.restored - written;
            written |= e.trace.writes;
        }
        saved = saved & restored;
    }
    saved
}
