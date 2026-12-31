use crate::function::DecodedFn;
use arm64::{PhysReg, RegSet};
use isa::{BranchKind, Effects};
use std::collections::{BTreeMap, BTreeSet};

/// What a function does with the value that a register has at its start.
#[derive(Default)]
pub(crate) struct Use {
    pub is_read: bool,
    pub is_saved: bool,
    /// Other functions that still find the value there.
    pub jumps: BTreeSet<u64>,
    pub calls: BTreeSet<u64>,
}

impl Use {
    pub fn new(f: &DecodedFn, effects: &[Effects], reg: PhysReg) -> Self {
        let index = f.index();
        let mut seen = vec![false; f.insns.len()];
        let mut work = vec![0];
        let mut out = Self::default();
        while let Some(i) = work.pop() {
            if i >= seen.len() || core::mem::replace(&mut seen[i], true) {
                continue;
            }
            let Effects { trace, branch } = effects[i];
            if trace.sp.spilled.contains(reg) {
                out.is_saved = true;
                continue;
            }
            out.is_read |= trace.reads.contains(reg);
            if trace.writes.contains(reg) {
                continue;
            }
            for target in f.jump_targets(f.insns[i].0, branch) {
                match index.get(&target) {
                    Some(&j) => work.push(j),
                    None if matches!(branch, BranchKind::Jump(_)) => {
                        out.jumps.insert(target);
                    }
                    None => {}
                }
            }
            if let BranchKind::Call(target) = branch {
                out.calls.insert(target);
            }
            let is_call = matches!(branch, BranchKind::Call(_) | BranchKind::CallIndirect { .. });
            if !is_call {
                work.extend(f.next(i, branch));
            }
        }
        out
    }
}

/// Adds functions until `check` does not find more. It gets a function that tells whether another
/// one was already found.
pub(crate) fn spread(
    found: &mut BTreeSet<u64>,
    uses: &BTreeMap<u64, Use>,
    check: impl Fn(&Use, &dyn Fn(&u64) -> bool) -> bool,
) {
    loop {
        let is_found = |target: &u64| found.contains(target);
        let others = uses.iter().filter(|(start, _)| !found.contains(start));
        let more: Vec<u64> =
            others.filter(|(_, used)| check(used, &is_found)).map(|(&start, _)| start).collect();
        if more.is_empty() {
            return;
        }
        found.extend(more);
    }
}

/// Finds the functions that use each of the registers as an argument. The analysis of all
/// registers cannot tell, because it assumes that unknown functions could use them.
pub(crate) fn find_users(
    funcs: &BTreeMap<u64, DecodedFn>,
    effects: &BTreeMap<u64, Vec<Effects>>,
    regs: RegSet,
) -> BTreeMap<u64, RegSet> {
    let mut out: BTreeMap<u64, RegSet> = BTreeMap::new();
    for reg in regs.iter() {
        let uses: BTreeMap<u64, Use> =
            funcs.values().map(|f| (f.start, Use::new(f, &effects[&f.start], reg))).collect();
        let is_used = |used: &Use| used.is_read || used.is_saved;
        let mut found = uses.iter().filter(|(_, u)| is_used(u)).map(|(&start, _)| start).collect();
        spread(&mut found, &uses, |used, is_found| used.jumps.union(&used.calls).any(is_found));
        for start in found {
            out.entry(start).or_default().insert(reg);
        }
    }
    out
}
