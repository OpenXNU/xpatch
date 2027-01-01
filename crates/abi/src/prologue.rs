//! Assembly code can use its frame through a copy of the stack pointer, like in
//! `sub x9, sp, #0; sub sp, sp, #16; stp x29, x30, [x9, #-16]!; mov x29, x9`. This changes it to
//! use the stack pointer, like compilers do.
use crate::function::{as_move, falls_through};
use arm64::{AddrMode, Reg, SpReg, Width};
use isa::add_sub::AddSub;
use isa::branch::Branch;
use isa::load_store::vec_struct::{PostInc, VecStruct, VecStructKind};
use isa::load_store::{LoadStore, OffsetMode};
use isa::{BranchKind, Insn};
use std::collections::BTreeSet;
use std::ops::RangeInclusive;

const NOP: Insn = Insn::Branch(Branch::Nop);
const TEMPORARY: RangeInclusive<u8> = 0..=17;
const VECTOR_BYTES: i64 = 16;
const KEPT: RangeInclusive<u8> = 19..=30;
const ARGS: u8 = 8;
const RESULTS: u8 = 2;

/// A register that contains the stack pointer plus `offset`.
#[derive(Clone, Copy)]
struct Copy {
    reg: SpReg,
    offset: i64,
}

pub(crate) fn use_stack_pointer(insns: &mut [(u64, Insn)]) {
    // The distance from the stack pointer to x29, in the body of the function and now.
    let (mut in_body, mut frame) = (None, None);
    let mut found = false;
    for start in 0..insns.len() {
        if let Some(copy) = copied_to(insns[start].1, frame)
            && let Some(changes) = replace_all(insns, start, copy)
            && (found || changes.iter().any(|&(i, _)| saves_register(insns[i].1)))
        {
            found = true;
            for (i, insn) in changes {
                insns[i].1 = insn;
            }
        }
        if !found {
            continue;
        }
        let (addr, insn) = insns[start];
        let effects = isa::probe(addr, insn);
        if effects.trace.writes.contains(SpReg::SP.into()) {
            frame = frame.zip(effects.trace.sp.delta).map(|(frame, delta)| frame - delta);
        }
        if let Some((SpReg::FP, SpReg::SP, offset)) = as_sum(insn) {
            (in_body, frame) = (Some(offset), Some(offset));
        }
        if !falls_through(effects.branch) {
            frame = in_body;
        }
    }
}

/// `frame` is the distance from the stack pointer to x29.
fn copied_to(insn: Insn, frame: Option<i64>) -> Option<Copy> {
    let (reg, base, offset) = as_sum(insn)?;
    let base_offset = match base {
        SpReg::SP => 0,
        SpReg::FP => frame?,
        _ => return None,
    };
    TEMPORARY.contains(&reg.index()).then_some(Copy { reg, offset: base_offset + offset })
}

/// The first register gets the second one plus a number.
fn as_sum(insn: Insn) -> Option<(SpReg, SpReg, i64)> {
    if let Some((to, from)) = as_move(insn) {
        return (!to.is_zero()).then(|| (same(to), same(from), 0));
    }
    match insn {
        Insn::AddSub(AddSub::Imm { width: Width::X64, sub, set_flags: false, rd, rn, imm }) => {
            Some((rd, rn, signed(imm, sub)?))
        }
        _ => None,
    }
}

/// For registers that are not the zero register.
fn same(reg: Reg) -> SpReg {
    SpReg::from_bits(reg.index().into())
}

fn signed(imm: u64, is_negative: bool) -> Option<i64> {
    let imm = i64::try_from(imm).ok()?;
    Some(if is_negative { -imm } else { imm })
}

/// Tells if the instruction stores a register that the function has to keep.
fn saves_register(insn: Insn) -> bool {
    match insn {
        Insn::LoadStore(
            LoadStore::Gp { load: false, rt, .. } | LoadStore::Pair { load: false, rt, .. },
        ) => KEPT.contains(&rt.index()),
        _ => false,
    }
}

/// The instructions that use the stack pointer instead of the copy. `None` if one of them cannot do
/// that.
fn replace_all(insns: &[(u64, Insn)], start: usize, mut copy: Copy) -> Option<Vec<(usize, Insn)>> {
    let first = copy.offset;
    let mut changes = Vec::new();
    // How much the changed instructions would have added to the copy.
    let mut skipped = 0;
    // The same when the copy is used for several vectors, which needs a register.
    let mut for_vectors = None;
    for (i, &(addr, insn)) in insns.iter().enumerate().skip(start + 1) {
        let effects = isa::probe(addr, insn);
        let trace = effects.trace;
        if trace.reads.contains(copy.reg.into()) {
            if let Insn::LoadStore(LoadStore::VecStruct(access)) = insn {
                if *for_vectors.get_or_insert(skipped) != skipped {
                    return None;
                }
                copy.offset += change_after(access)?;
            } else {
                let before = copy.offset;
                changes.push((i, replace(insn, &mut copy)?));
                skipped += copy.offset - before;
            }
        } else if trace.writes.contains(copy.reg.into()) {
            break;
        }
        if trace.writes.contains(SpReg::SP.into()) {
            copy.offset -= trace.sp.delta?;
        }
        if effects.branch != BranchKind::Fallthrough {
            if for_vectors != Some(skipped) && is_read_after(insns, i, copy.reg) {
                return None;
            }
            break;
        }
    }
    let new = for_vectors.map_or(NOP, |change| add_to_sp(copy.reg, first + change));
    changes.push((start, new));
    Some(changes)
}

/// How much an access to several vectors changes its address register.
fn change_after(access: VecStruct) -> Option<i64> {
    match (access.post, access.kind) {
        (PostInc::None, _) => Some(0),
        (PostInc::Imm, VecStructKind::Multi { nregs, q, .. }) => {
            Some(i64::from(nregs) * if q { VECTOR_BYTES } else { VECTOR_BYTES / 2 })
        }
        _ => None,
    }
}

fn replace(mut insn: Insn, copy: &mut Copy) -> Option<Insn> {
    if let Some((to, _)) = as_move(insn) {
        return Some(add_to_sp(same(to), copy.offset));
    }
    match &mut insn {
        &mut Insn::AddSub(AddSub::Imm {
            width: Width::X64,
            sub,
            set_flags: false,
            rd,
            imm,
            ..
        }) => {
            let change = signed(imm, sub)?;
            if rd == copy.reg {
                copy.offset += change;
                return Some(NOP);
            }
            return Some(add_to_sp(rd, copy.offset + change));
        }
        Insn::LoadStore(access) => {
            let regs = match access {
                LoadStore::Gp { rt, .. } => [Some(*rt), None],
                LoadStore::Pair { rt, rt2, .. } => [Some(*rt), Some(*rt2)],
                _ => [None; 2],
            };
            if regs.into_iter().flatten().any(|reg| !reg.is_zero() && same(reg) == copy.reg) {
                return None;
            }
            match access {
                LoadStore::Gp { rn, mode, .. } | LoadStore::Vec { rn, mode, .. } => {
                    *rn = SpReg::SP;
                    *mode = AddrMode::UnsignedOffset(match *mode {
                        AddrMode::UnsignedOffset(offset) => copy.offset + offset,
                        AddrMode::PreIndex(change) => copy.move_by(change),
                        AddrMode::PostIndex(change) => copy.move_by(change) - change,
                        _ => return None,
                    });
                }
                LoadStore::Pair { rn, mode, .. } | LoadStore::VecPair { rn, mode, .. } => {
                    *rn = SpReg::SP;
                    *mode = OffsetMode::Offset(match *mode {
                        OffsetMode::Offset(offset) => copy.offset + offset,
                        OffsetMode::PreIndex(change) => copy.move_by(change),
                        OffsetMode::PostIndex(change) => copy.move_by(change) - change,
                    });
                }
                _ => return None,
            }
        }
        _ => return None,
    }
    Some(insn)
}

impl Copy {
    /// Returns the new offset.
    fn move_by(&mut self, change: i64) -> i64 {
        self.offset += change;
        self.offset
    }
}

fn add_to_sp(rd: SpReg, offset: i64) -> Insn {
    let (sub, imm) = (offset < 0, offset.unsigned_abs());
    Insn::AddSub(AddSub::Imm { width: Width::X64, sub, set_flags: false, rd, rn: SpReg::SP, imm })
}

/// Tells if an instruction that can run after this one reads the temporary register.
fn is_read_after(insns: &[(u64, Insn)], start: usize, reg: SpReg) -> bool {
    let mut seen = BTreeSet::new();
    let mut work = vec![start];
    while let Some(i) = work.pop() {
        let Some(&(addr, insn)) = insns.get(i) else {
            continue;
        };
        let effects = isa::probe(addr, insn);
        if i != start {
            if !seen.insert(i) {
                continue;
            }
            if effects.trace.reads.contains(reg.into()) {
                return true;
            }
            if effects.trace.writes.contains(reg.into()) {
                continue;
            }
        }
        match effects.branch {
            BranchKind::JumpIndirect => return true,
            BranchKind::Call(_) | BranchKind::CallIndirect { .. } if reg.index() < ARGS => {
                return true;
            }
            BranchKind::Call(_) | BranchKind::CallIndirect { .. } => continue,
            BranchKind::Ret if reg.index() < RESULTS => return true,
            BranchKind::Jump(target) | BranchKind::CondJump(target) => {
                match insns.binary_search_by_key(&target, |&(addr, _)| addr) {
                    Ok(next) => work.push(next),
                    Err(_) if reg.index() < ARGS => return true,
                    Err(_) => {}
                }
            }
            _ => {}
        }
        if falls_through(effects.branch) {
            work.push(i + 1);
        }
    }
    false
}
