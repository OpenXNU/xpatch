use crate::function::DecodedFn;
use crate::liveness::Convention;
use arm64::RegSet;
use isa::{BranchKind, Effects};

/// Registers that can hold an argument at each instruction. All others were overwritten by an
/// earlier call.
pub(crate) fn possible_args(
    f: &DecodedFn,
    effects: &[Effects],
    convention: Convention,
    at_start: RegSet,
) -> Vec<RegSet> {
    let index = f.index();
    let mut args = vec![RegSet::EMPTY; f.insns.len()];
    let mut seen = vec![false; f.insns.len()];
    let mut work = Vec::new();
    if let Some(first) = args.first_mut() {
        *first = at_start;
        work.push(0);
    }
    while let Some(i) = work.pop() {
        seen[i] = true;
        let Effects { trace, branch } = effects[i];
        let after = match branch {
            BranchKind::Call(_) | BranchKind::CallIndirect { .. } => {
                (args[i] - convention.clobbered) | convention.results
            }
            _ => args[i] | (trace.writes & convention.args),
        };
        let mut next: Vec<usize> = f
            .jump_targets(f.insns[i].0, branch)
            .iter()
            .filter_map(|target| index.get(target).copied())
            .collect();
        next.extend(f.next(i, branch));
        for j in next {
            if !seen[j] || !after.is_subset(args[j]) {
                args[j] |= after;
                work.push(j);
            }
        }
    }
    args
}
