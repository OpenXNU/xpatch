use super::AddSub;
use arm64::{Extend, Reg, Shift, Width};
use ir::ops::{BinOp, Cast};
use ir::{AddressCopy, IrType, LiftEnv, LiftError, Resolver, Val};

pub fn lift(insn: AddSub, env: &mut LiftEnv, res: &mut dyn Resolver) -> Result<(), LiftError> {
    match insn {
        AddSub::Imm { width, sub, set_flags, rd, rn, imm } => {
            lift_imm(env, width, sub, set_flags, rd, rn, imm)
        }
        AddSub::ShiftedReg { width, sub, set_flags, rd, rn, rm, shift } => {
            let ty = IrType::from_width(width);
            let a = env.read_gp(rn, width);
            let raw_b = env.read_gp(rm, width);
            let b = apply_shift(env, width, raw_b, shift);
            let out = emit_add_sub(env, ty, sub, set_flags, a, b);
            env.write_gp(rd, width, out);
        }
        AddSub::ExtendedReg { width, sub, set_flags, rd, rn, rm, extend, shift } => {
            if rn.is_sp() || (!set_flags && rd.is_sp()) {
                env.trace.sp.escapes = true;
            }
            let ty = IrType::from_width(width);
            let a = env.read_sp_or_gp(rn, width);
            let b = apply_extend(env, rm, width, extend, shift);
            let out = emit_add_sub(env, ty, sub, set_flags, a, b);
            write_add_sub_dest(env, rd, width, set_flags, out);
        }
        AddSub::PcRel { rd, target, .. } => {
            let addr = res.pc_rel_addr(&mut env.ir, target)?;
            env.write_gp(rd, Width::X64, addr);
        }
        AddSub::Carry { width, sub, set_flags, rd, rn, rm } => {
            let ty = IrType::from_width(width);
            let a = env.read_gp(rn, width);
            let b = env.read_gp(rm, width);
            let out = env.add_with_carry(ty, a, b, sub, set_flags);
            env.write_gp(rd, width, out);
        }
    }
    Ok(())
}

fn lift_imm(
    env: &mut LiftEnv,
    width: Width,
    sub: bool,
    set_flags: bool,
    rd: arm64::SpReg,
    rn: arm64::SpReg,
    imm: u64,
) {
    if !set_flags && width == Width::X64 {
        let offset = if sub { -(imm as i64) } else { imm as i64 };
        if rn.is_sp() && rd.is_sp() {
            env.trace.sp.delta = Some(offset);
        } else {
            env.trace.address_copy = Some(AddressCopy { from: rn, to: rd, offset });
        }
    } else if rn.is_sp() {
        env.trace.sp.escapes = true;
    }
    let ty = IrType::from_width(width);
    let a = env.read_sp_or_gp(rn, width);
    let b = Val::from(imm);
    let out = emit_add_sub(env, ty, sub, set_flags, a, b);
    write_add_sub_dest(env, rd, width, set_flags, out);
}

fn write_add_sub_dest(
    env: &mut LiftEnv,
    rd: arm64::SpReg,
    width: Width,
    set_flags: bool,
    out: Val,
) {
    if set_flags {
        env.write_gp(Reg::from_bits(u32::from(rd.index())), width, out);
    } else {
        env.write_sp_or_gp(rd, width, out);
    }
}

fn emit_add_sub(env: &mut LiftEnv, ty: IrType, sub: bool, flags: bool, a: Val, b: Val) -> Val {
    match (sub, flags) {
        (false, false) => env.ir.binop(BinOp::Add, ty, a, b),
        (true, false) => env.ir.binop(BinOp::Sub, ty, a, b),
        (false, true) => env.set_add_flags(ty, a, b),
        (true, true) => env.set_sub_flags(ty, a, b),
    }
}

pub fn apply_shift(env: &mut LiftEnv, width: Width, val: Val, shift: Shift) -> Val {
    let ty = IrType::from_width(width);
    match shift {
        Shift::Lsl(0) | Shift::Lsr(0) | Shift::Asr(0) | Shift::Ror(0) => val,
        Shift::Lsl(n) => env.ir.binop(BinOp::Shl, ty, val, n),
        Shift::Lsr(n) => env.ir.binop(BinOp::Lshr, ty, val, n),
        Shift::Asr(n) => env.ir.binop(BinOp::Ashr, ty, val, n),
        Shift::Ror(n) => {
            let right = env.ir.binop(BinOp::Lshr, ty, val, n);
            let left = env.ir.binop(BinOp::Shl, ty, val, width.bits() - u32::from(n));
            env.ir.binop(BinOp::Or, ty, right, left)
        }
    }
}

pub fn apply_extend(env: &mut LiftEnv, rm: Reg, width: Width, ext: Extend, shift: u8) -> Val {
    let (narrow, cast) = match ext {
        Extend::Uxtb => (IrType::I8, Cast::Zext),
        Extend::Uxth => (IrType::I16, Cast::Zext),
        Extend::Uxtw => (IrType::I32, Cast::Zext),
        Extend::Uxtx => (IrType::I64, Cast::Zext),
        Extend::Sxtb => (IrType::I8, Cast::Sext),
        Extend::Sxth => (IrType::I16, Cast::Sext),
        Extend::Sxtw => (IrType::I32, Cast::Sext),
        Extend::Sxtx => (IrType::I64, Cast::Sext),
    };
    let ty = IrType::from_width(width);
    let val = env.read_gp(rm, width);
    let extended = if narrow == IrType::I64 {
        val
    } else {
        let low = env.ir.cast(Cast::Trunc, ty, val, narrow);
        env.ir.cast(cast, narrow, low, ty)
    };
    if shift == 0 { extended } else { env.ir.binop(BinOp::Shl, ty, extended, shift) }
}
