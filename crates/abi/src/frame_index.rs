use crate::frame::Pointers;
use crate::function::DecodedFn;
use arm64::{AddrMode, PhysReg, Reg, SpReg};
use ir::LiftTrace;
use isa::load_store::LoadStore;
use isa::logic::{BitOp, Logic};
use isa::{BranchKind, Effects, Insn};
use std::collections::{BTreeSet, VecDeque};

/// Larger values can change when an address extends the index from 32 bits.
const MAX_INDEX: u64 = i32::MAX as u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Known {
    FrameAddress(i64),
    AtMost(u64),
}

type Registers = [Option<Known>; Reg::COUNT];

pub(crate) fn find_indexed_accesses(
    f: &DecodedFn,
    effects: &[Effects],
    pointers: &[Option<Pointers>],
    frame_size: u32,
) -> BTreeSet<u64> {
    let index = f.index();
    let mut before: Vec<Option<Registers>> = vec![None; f.insns.len()];
    before[0] = Some([None; Reg::COUNT]);
    let mut work = VecDeque::from([0]);
    while let Some(i) = work.pop_front() {
        let (Some(now), Some(pointers)) = (before[i], pointers[i]) else {
            continue;
        };
        let (addr, insn) = f.insns[i];
        let after = step(now, pointers, insn, &effects[i]);
        let branch = effects[i].branch;
        let mut next: Vec<usize> =
            f.jump_targets(addr, branch).iter().filter_map(|t| index.get(t).copied()).collect();
        next.extend(f.next(i, branch));
        for j in next {
            let merged = before[j].map_or(after, |old| merge(old, after));
            if before[j] != Some(merged) {
                before[j] = Some(merged);
                work.push_back(j);
            }
        }
    }
    let states = before.iter().zip(pointers).zip(&f.insns);
    states
        .filter_map(|((now, pointers), &(addr, insn))| {
            is_in_frame(&(*now)?, (*pointers)?, insn, frame_size).then_some(addr)
        })
        .collect()
}

fn merge(a: Registers, b: Registers) -> Registers {
    std::array::from_fn(|i| a[i].filter(|_| a[i] == b[i]))
}

fn step(now: Registers, pointers: Pointers, insn: Insn, effects: &Effects) -> Registers {
    if matches!(effects.branch, BranchKind::Call(_) | BranchKind::CallIndirect { .. }) {
        return [None; Reg::COUNT];
    }
    let mut after = now;
    for reg in effects.trace.writes.iter() {
        if let PhysReg::Gp(n) = reg
            && let Some(slot) = after.get_mut(usize::from(n))
        {
            *slot = None;
        }
    }
    if let Some((rd, known)) = result(&now, pointers, insn, &effects.trace)
        && let Some(slot) = after.get_mut(usize::from(rd.index()))
    {
        *slot = Some(known);
    }
    after
}

fn result(
    now: &Registers,
    pointers: Pointers,
    insn: Insn,
    trace: &LiftTrace,
) -> Option<(SpReg, Known)> {
    if let Some(copy) = trace.address_copy {
        let from = frame_address(now, pointers, copy.from)?;
        return Some((copy.to, Known::FrameAddress(from.checked_add(copy.offset)?)));
    }
    match insn {
        Insn::Logic(Logic::Imm { op: BitOp::And, rd, imm, .. }) if imm <= MAX_INDEX => {
            Some((rd, Known::AtMost(imm)))
        }
        _ => None,
    }
}

fn frame_address(now: &Registers, pointers: Pointers, reg: SpReg) -> Option<i64> {
    if reg.is_sp() {
        return pointers.sp;
    }
    match now.get(usize::from(reg.index()))? {
        Some(Known::FrameAddress(at)) => Some(*at),
        _ => pointers.fp.filter(|_| reg == SpReg::FP),
    }
}

fn is_in_frame(now: &Registers, pointers: Pointers, insn: Insn, frame_size: u32) -> bool {
    let Insn::LoadStore(
        LoadStore::Gp { size, rn, mode: AddrMode::RegOffset { rm, shift, .. }, .. }
        | LoadStore::Vec { size, rn, mode: AddrMode::RegOffset { rm, shift, .. }, .. },
    ) = insn
    else {
        return false;
    };
    let Some(Some(Known::AtMost(max))) = now.get(usize::from(rm.index())) else {
        return false;
    };
    frame_address(now, pointers, rn).is_some_and(|start| {
        let end = i128::from(start) + (i128::from(*max) << shift) + i128::from(size.bytes());
        start >= -i64::from(frame_size) && end <= 0
    })
}
