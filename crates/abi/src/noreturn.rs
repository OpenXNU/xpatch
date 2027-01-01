use crate::function::DecodedFn;
use isa::{BranchKind, Effects};
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn find_noreturn(
    funcs: &BTreeMap<u64, DecodedFn>,
    effects: &BTreeMap<u64, Vec<Effects>>,
    known: BTreeSet<u64>,
) -> BTreeSet<u64> {
    let mut noreturn = known;
    loop {
        let more: Vec<u64> = funcs
            .par_iter()
            .filter(|(start, _)| !noreturn.contains(start))
            .filter(|(start, f)| !returns(f, &effects[start], &noreturn))
            .map(|(&start, _)| start)
            .collect();
        if more.is_empty() {
            return noreturn;
        }
        noreturn.extend(more);
    }
}

fn returns(f: &DecodedFn, effects: &[Effects], noreturn: &BTreeSet<u64>) -> bool {
    let index = f.index();
    let mut seen = vec![false; f.insns.len()];
    let mut work = vec![0];
    while let Some(i) = work.pop() {
        if i >= seen.len() || core::mem::replace(&mut seen[i], true) {
            continue;
        }
        let branch = effects[i].branch;
        let targets = f.jump_targets(f.insns[i].0, branch);
        match branch {
            BranchKind::Ret => return true,
            BranchKind::JumpIndirect if targets.is_empty() => return true,
            _ => {}
        }
        let stops = matches!(branch, BranchKind::Call(target) if noreturn.contains(&target));
        for target in targets {
            match index.get(&target) {
                Some(&j) => work.push(j),
                None if noreturn.contains(&target) => {}
                None => return true,
            }
        }
        if !stops {
            work.extend(f.next(i, branch));
        }
    }
    false
}
