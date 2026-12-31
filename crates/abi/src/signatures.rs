//! Pointers are not signed on `x86_64`, so there is nothing to sign, remove or check.
use arm64::{Cond, INSN_BYTES, PhysReg, Reg, RegSet, Shift, SpReg, Width};
use isa::add_sub::AddSub;
use isa::branch::Branch;
use isa::logic::{BitOp, Logic};
use isa::{BranchKind, Effects, Insn};

const NOP: Insn = Insn::Branch(Branch::Nop);
/// A failed check changes this bit of a pointer to be different from the next one.
const FAILED_BIT: u8 = 62;

pub(crate) fn remove_signatures(insns: &mut [(u64, Insn)]) {
    for i in 0..insns.len() {
        if matches!(insns[i].1, Insn::Logic(Logic::Pac { .. })) {
            insns[i].1 = NOP;
            if i > 0 && is_unused_address(&insns[i - 1..]) {
                insns[i - 1].1 = NOP;
            }
        }
    }
    for i in 3..insns.len() {
        let compares_copy = i >= 4 && is_copy_check(&insns[i - 4..=i]);
        if compares_copy || is_bit_check(&insns[i - 2..=i]) {
            let start = if compares_copy { i - 2 } else { i - 1 };
            insns[start..=i].iter_mut().for_each(|(_, insn)| *insn = NOP);
        }
    }
}

/// Return addresses are signed together with the stack pointer of the caller, like in
/// `add x16, sp, #16; autib x30, x16`.
fn is_unused_address(code: &[(u64, Insn)]) -> bool {
    let Some((_, Insn::AddSub(AddSub::Imm { sub: false, set_flags: false, rd, rn, .. }))) =
        code.first()
    else {
        return false;
    };
    let reg = RegSet::from(PhysReg::from(*rd));
    if *rn != SpReg::SP || !reg.is_subset(RegSet::gp(16..=17)) {
        return false;
    }
    for &(addr, insn) in &code[1..] {
        let Effects { trace, branch } = isa::probe(addr, insn);
        if !(trace.reads & reg).is_empty() {
            return false;
        }
        if !(trace.writes & reg).is_empty() {
            return true;
        }
        match branch {
            BranchKind::Fallthrough => {}
            BranchKind::Ret | BranchKind::JumpIndirect => return true,
            _ => return false,
        }
    }
    false
}

/// `mov x17, x16; xpaci x17; cmp x16, x17; b.eq next; brk`
fn is_copy_check(code: &[(u64, Insn)]) -> bool {
    let [(_, copy), (_, NOP), (_, compare), (at, branch), (_, Insn::Branch(Branch::Trap))] = code
    else {
        return false;
    };
    let Some((copy, pointer)) = crate::function::as_move(*copy) else {
        return false;
    };
    let compares = matches!(
        *compare,
        Insn::AddSub(AddSub::ShiftedReg { sub: true, set_flags: true, rd: Reg::XZR, rn, rm, .. })
            if (rn, rm) == (pointer, copy)
    );
    let skips = Branch::Cond { cond: Cond::Eq, target: at + 2 * INSN_BYTES };
    compares && *branch == Insn::Branch(skips)
}

/// `eor x17, x16, x16, lsl #1; tbz x17, #62, next; brk`
fn is_bit_check(code: &[(u64, Insn)]) -> bool {
    let [(_, combine), (at, branch), (_, Insn::Branch(Branch::Trap))] = code else {
        return false;
    };
    let Insn::Logic(Logic::ShiftedReg {
        width: Width::X64,
        op: BitOp::Eor,
        invert_rm: false,
        rd,
        rn,
        rm,
        shift: Shift::Lsl(1),
        ..
    }) = *combine
    else {
        return false;
    };
    let target = at + 2 * INSN_BYTES;
    let skips = Branch::TestBit { non_zero: false, rt: rd, bit: FAILED_BIT, target };
    rn == rm && *branch == Insn::Branch(skips)
}
