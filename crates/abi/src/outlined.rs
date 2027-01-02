use crate::function::DecodedFn;
use crate::liveness::{CALLEE_SAVED, Convention};
use crate::plan_error::PlanError;
use crate::saved_vectors::mark_saved_vectors;
use arm64::{INSN_BYTES, PhysReg, Reg, RegSet, SpReg};
use isa::branch::Branch;
use isa::load_store::LoadStore;
use isa::{BranchKind, Effects, Insn};
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

const RESULT_POINTER: PhysReg = PhysReg::Gp(8);
const MAX_COPIED_INSNS: usize = 1 << 16;

/// Finds code that clang moved out of several functions to make them smaller. It works on the
/// registers and the stack frame of the function that calls it.
///
/// A function whose last instructions were moved looks the same, so only those are returned that
/// do not use others. `is_entry` tells which functions other code can call. Clang never moves code together with its exception table.
#[must_use]
pub fn find_outlined(
    funcs: &BTreeMap<u64, DecodedFn>,
    convention: Convention,
    is_entry: impl Fn(u64) -> bool + Sync,
) -> BTreeSet<u64> {
    let found: BTreeSet<u64> = funcs
        .par_iter()
        .filter(|(start, f)| !f.has_exception_table && !is_entry(**start))
        .filter(|(_, f)| straight_code(f).is_some_and(|code| depends_on_caller(&code, convention)))
        .map(|(&start, _)| start)
        .collect();
    let uses_other = |f: &DecodedFn| {
        f.insns.iter().any(|&(_, insn)| match insn {
            Insn::Branch(Branch::Call { target } | Branch::Uncond { target }) => {
                target != f.start && found.contains(&target)
            }
            _ => false,
        })
    };
    found.iter().copied().filter(|start| !uses_other(&funcs[start])).collect()
}

pub fn inline_functions(
    funcs: &mut BTreeMap<u64, DecodedFn>,
    outlined: &BTreeSet<u64>,
) -> Result<(), PlanError> {
    let bodies: BTreeMap<u64, Vec<Insn>> = outlined
        .iter()
        .filter_map(|start| Some((*start, straight_code(funcs.get(start)?)?)))
        .collect();
    let async_frames =
        bodies.keys().copied().filter(|start| funcs[start].has_async_frame).collect();
    for f in funcs.values_mut() {
        inline_calls(f, &bodies, &async_frames)?;
    }
    Ok(())
}

fn inline_calls(
    f: &mut DecodedFn,
    bodies: &BTreeMap<u64, Vec<Insn>>,
    async_frames: &BTreeSet<u64>,
) -> Result<(), PlanError> {
    let calls = f.insns.iter().filter_map(|&(_, insn)| match insn {
        Insn::Branch(Branch::Call { target } | Branch::Uncond { target }) => Some(target),
        _ => None,
    });
    f.has_async_frame |= calls.into_iter().any(|target| async_frames.contains(&target));
    let end = f.insns.last().map(|&(addr, _)| addr + INSN_BYTES);
    let mut free = f.free_address();
    let most_insns = f.insns.len() + MAX_COPIED_INSNS;
    let mut i = 0;
    while let Some(&(addr, insn)) = f.insns.get(i) {
        i += 1;
        let (target, returns_to) = match insn {
            Insn::Branch(Branch::Call { target }) => (target, Some(addr + INSN_BYTES)),
            Insn::Branch(Branch::Uncond { target }) if target != f.start => (target, None),
            _ => continue,
        };
        let Some(body) = bodies.get(&target) else {
            continue;
        };
        if f.insns.len() > most_insns {
            return Err(PlanError::new(f.start, "outlined functions call each other"));
        }
        f.built_addresses = None;
        f.insns[i - 1].1 = Insn::Branch(Branch::Uncond { target: free });
        let landing_pad = f.landing_pads.remove(&addr);
        if landing_pad.is_some() && body.iter().any(is_call) && changes_sp(body) {
            // The handler would run with the wrong stack pointer.
            return Err(PlanError::new(addr, "exception from outlined code with its own frame"));
        }
        let code = body.iter().flat_map(|&insn| match returns_to {
            Some(back) if Some(back) == end => leave_through(insn, Insn::Branch(Branch::Trap)),
            Some(back) => leave_through(insn, Insn::Branch(Branch::Uncond { target: back })),
            None => vec![insn],
        });
        for insn in code {
            if let Some(landing_pad) = landing_pad.filter(|_| is_call(&insn)) {
                f.landing_pads.insert(free, landing_pad);
            }
            f.insns.push((free, insn));
            free += INSN_BYTES;
        }
    }
    Ok(())
}

/// The code does not return if the call was the last instruction, so `back` is a trap then.
fn leave_through(insn: Insn, back: Insn) -> Vec<Insn> {
    match insn {
        Insn::Branch(Branch::Ret { .. }) => vec![back],
        Insn::Branch(Branch::Uncond { target }) => {
            vec![Insn::Branch(Branch::Call { target }), back]
        }
        Insn::Branch(Branch::JumpReg { rn }) => vec![Insn::Branch(Branch::CallReg { rn }), back],
        other => vec![other],
    }
}

fn straight_code(f: &DecodedFn) -> Option<Vec<Insn>> {
    let index = f.index();
    let effects = f.effects();
    let (mut i, mut out) = (0, Vec::new());
    // Every instruction runs once, unless the code is a loop.
    for _ in &f.insns {
        let &(_, insn) = f.insns.get(i)?;
        i += 1;
        match effects[i - 1].branch {
            BranchKind::Fallthrough | BranchKind::Call(_) | BranchKind::CallIndirect { .. } => {}
            BranchKind::Jump(target) if index.contains_key(&target) => {
                i = index[&target];
                continue;
            }
            BranchKind::CondJump(_) => return None,
            BranchKind::JumpIndirect if f.jump_tables.values().next().is_some() => return None,
            _ => {
                out.push(insn);
                return Some(out);
            }
        }
        out.push(insn);
    }
    None
}

fn is_load_from(insn: Insn, base: PhysReg) -> bool {
    match insn {
        Insn::LoadStore(LoadStore::Gp { load, rn, .. } | LoadStore::Pair { load, rn, .. }) => {
            load && PhysReg::from(rn) == base
        }
        _ => false,
    }
}

fn is_call(insn: &Insn) -> bool {
    matches!(insn, Insn::Branch(Branch::Call { .. } | Branch::CallReg { .. }))
}

fn changes_sp(code: &[Insn]) -> bool {
    code.iter().any(|&insn| isa::probe(0, insn).trace.writes.contains(PhysReg::SP))
}

/// Functions without a frame of their own are included. They may be code that puts an address in
/// a register, and its meaning has to be known where the register is used.
fn depends_on_caller(code: &[Insn], convention: Convention) -> bool {
    !changes_sp(code) || breaks_calling_convention(code, convention)
}

fn breaks_calling_convention(code: &[Insn], convention: Convention) -> bool {
    let mut known = (convention.args - RegSet::gp(8..=8)) | RegSet::SP | RegSet::from(Reg::LR);
    let mut changed = RegSet::EMPTY;
    let mut sp = 0_i64;
    let mut has_frame = false;
    let (mut has_flags, mut unread_flags) = (false, false);
    let mut effects: Vec<Effects> = code.iter().map(|&insn| isa::probe(0, insn)).collect();
    mark_saved_vectors(&mut effects);
    for (&insn, Effects { trace, .. }) in code.iter().zip(effects) {
        if trace.reads_flags && !has_flags {
            return true;
        }
        has_flags = (has_flags || trace.writes_flags) && !is_call(&insn);
        unread_flags = trace.writes_flags || unread_flags && has_flags && !trace.reads_flags;
        let uses_frame_of_caller = trace.sp.access.is_some_and(|access| sp + access.end > 0)
            || trace
                .address_copy
                .is_some_and(|copy| copy.from.is_sp() && !copy.to.is_sp() && sp + copy.offset >= 0);
        let reads = trace.reads - trace.sp.spilled;
        // x8 is where to store a large result, there is nothing to load from it.
        let loads_from_x8 = !known.contains(RESULT_POINTER) && is_load_from(insn, RESULT_POINTER);
        if uses_frame_of_caller || loads_from_x8 || !reads.is_subset(known | RegSet::gp(8..=8)) {
            return true;
        }
        has_frame |= trace.address_copy.is_some_and(|copy| copy.to == SpReg::FP);
        known |= trace.writes;
        changed =
            (changed | (trace.writes & (CALLEE_SAVED - convention.results))) - trace.sp.restored;
        if trace.writes.contains(PhysReg::SP) {
            match trace.sp.delta {
                Some(delta) => sp = sp.saturating_add(delta),
                // A function that allocates memory on the stack returns to it with x29.
                None => return !has_frame,
            }
        }
    }
    // Moved code never sets up a frame pointer, so a comparison is left over there.
    let returns_flags = unread_flags && !has_frame;
    let returns = !matches!(code.last(), Some(Insn::Branch(Branch::Trap)));
    returns && (sp != 0 || returns_flags || !(changed - RegSet::from(Reg::LR)).is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Surroundings;

    fn function(words: &[u32]) -> DecodedFn {
        let words: Vec<_> = (0x1000..).step_by(4).zip(words.iter().copied()).collect();
        let insns = isa::decode_function(&words).into_iter().map(Result::unwrap);
        let insns = words.iter().map(|&(addr, _)| addr).zip(insns).collect();
        let around = Surroundings { section: 0x1000..0x2000, next: None, shared: Vec::new() };
        DecodedFn::new(0x1000, insns, None, around)
    }

    #[test]
    fn endless_loops_are_not_straight_code() {
        const NOP: u32 = 0xd503_201f;
        const JUMP_TO_ITSELF: u32 = 0x1400_0000;
        const RETURN: u32 = 0xd65f_03c0;
        assert!(straight_code(&function(&[NOP, JUMP_TO_ITSELF])).is_none());
        assert_eq!(straight_code(&function(&[NOP, RETURN])).unwrap().len(), 2);
    }
}
