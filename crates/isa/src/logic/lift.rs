use super::{BitOp, BitfieldKind, Logic, MoveKind, UnaryOp, VarShiftOp};
use crate::add_sub::lift::apply_shift;
use arm64::{Reg, Width};
use ir::ops::{BinOp, Cast, Icmp};
use ir::{Flags, IrType, LiftEnv, LiftError, Val};

pub fn lift(insn: Logic, env: &mut LiftEnv) -> Result<(), LiftError> {
    match insn {
        Logic::Imm { width, op, set_flags, rd, rn, imm } => {
            lift_imm(env, width, op, set_flags, rd, rn, imm)
        }
        Logic::ShiftedReg { .. } => lift_shifted_reg(env, insn),
        Logic::MoveWide { width, kind, rd, imm16, shift } => {
            lift_move_wide(env, width, kind, rd, imm16, shift)
        }
        Logic::Bitfield { width, kind, rd, rn, immr, imms } => {
            lift_bitfield(env, width, kind, rd, rn, immr, imms)
        }
        Logic::VarShift { width, op, rd, rn, rm } => lift_var_shift(env, width, op, rd, rn, rm),
        Logic::Extr { width, rd, rn, rm, lsb } => lift_extr(env, width, rd, rn, rm, lsb),
        Logic::Unary { width, op, rd, rn } => lift_unary(env, width, op, rd, rn),
        Logic::Rmif { rn, lsb, mask } => lift_rmif(env, rn, lsb, mask),
        Logic::Setf { half, rn } => lift_setf(env, half, rn),
        Logic::Pac { rd, rn } => {
            if let Some(m) = rn {
                let _ = env.read_sp_or_gp(m, Width::X64);
            }
            let v = env.read_gp(rd, Width::X64);
            env.write_gp(rd, Width::X64, v);
        }
    }
    Ok(())
}

fn lift_imm(
    env: &mut LiftEnv,
    width: Width,
    op: BitOp,
    set_flags: bool,
    rd: arm64::SpReg,
    rn: Reg,
    imm: u64,
) {
    let ty = IrType::from_width(width);
    let a = env.read_gp(rn, width);
    let res = emit_bitop(env, ty, op, a, imm);
    if set_flags {
        env.set_logic_flags(ty, res);
        env.write_gp(Reg::from_bits(u32::from(rd.index())), width, res);
    } else {
        if rd.is_sp() {
            env.trace.sp.escapes = true;
        }
        env.write_sp_or_gp(rd, width, res);
    }
}

fn lift_shifted_reg(env: &mut LiftEnv, insn: Logic) {
    let Logic::ShiftedReg { width, op, invert_rm, set_flags, rd, rn, rm, shift } = insn else {
        return;
    };
    let ty = IrType::from_width(width);
    let a = env.read_gp(rn, width);
    let raw_b = env.read_gp(rm, width);
    let shifted = apply_shift(env, width, raw_b, shift);
    let b = if invert_rm { env.ir.not(ty, shifted) } else { shifted };
    let res = emit_bitop(env, ty, op, a, b);
    if set_flags {
        env.set_logic_flags(ty, res);
    }
    env.write_gp(rd, width, res);
}

fn emit_bitop(env: &mut LiftEnv, ty: IrType, op: BitOp, a: Val, b: impl Into<Val>) -> Val {
    let op = match op {
        BitOp::And => BinOp::And,
        BitOp::Orr => BinOp::Or,
        BitOp::Eor => BinOp::Xor,
    };
    env.ir.binop(op, ty, a, b)
}

fn lift_move_wide(env: &mut LiftEnv, width: Width, kind: MoveKind, rd: Reg, imm16: u16, shift: u8) {
    let ty = IrType::from_width(width);
    let shifted = u64::from(imm16) << shift;
    let out = match kind {
        MoveKind::Zero => shifted.into(),
        MoveKind::Not => (!shifted).into(),
        MoveKind::Keep => {
            let old = env.read_gp(rd, width);
            let field = u64::from(u16::MAX) << shift;
            let kept = env.ir.binop(BinOp::And, ty, old, !field);
            env.ir.binop(BinOp::Or, ty, kept, shifted)
        }
    };
    env.write_gp(rd, width, out);
}

fn lift_bitfield(
    env: &mut LiftEnv,
    width: Width,
    kind: BitfieldKind,
    rd: Reg,
    rn: Reg,
    immr: u8,
    imms: u8,
) {
    let ty = IrType::from_width(width);
    let bits = width.bits();
    let src = env.read_gp(rn, width);
    let out = if imms >= immr {
        let len = u32::from(imms - immr) + 1;
        match kind {
            BitfieldKind::Unsigned => extract_unsigned(env, ty, src, u32::from(immr), len, bits),
            BitfieldKind::Signed => extract_signed(env, ty, src, u32::from(immr), len, bits),
            BitfieldKind::Insert => {
                let low = extract_unsigned(env, ty, src, u32::from(immr), len, bits);
                let mask = low_mask(len);
                let old = env.read_gp(rd, width);
                let kept = env.ir.binop(BinOp::And, ty, old, !mask);
                env.ir.binop(BinOp::Or, ty, kept, low)
            }
        }
    } else {
        let lsb = bits - u32::from(immr);
        let len = u32::from(imms) + 1;
        let mask = low_mask(len);
        let masked = env.ir.binop(BinOp::And, ty, src, mask);
        let placed = env.ir.binop(BinOp::Shl, ty, masked, lsb);
        match kind {
            BitfieldKind::Unsigned => placed,
            BitfieldKind::Signed => {
                let top = bits - (lsb + len);
                let sh = env.ir.binop(BinOp::Shl, ty, placed, top);
                env.ir.binop(BinOp::Ashr, ty, sh, top)
            }
            BitfieldKind::Insert => {
                let old = env.read_gp(rd, width);
                let field_mask = mask << lsb;
                let kept = env.ir.binop(BinOp::And, ty, old, !field_mask);
                env.ir.binop(BinOp::Or, ty, kept, placed)
            }
        }
    };
    env.write_gp(rd, width, out);
}

fn extract_unsigned(env: &mut LiftEnv, ty: IrType, src: Val, lsb: u32, len: u32, bits: u32) -> Val {
    let shifted = if lsb == 0 { src } else { env.ir.binop(BinOp::Lshr, ty, src, lsb) };
    if len == bits { shifted } else { env.ir.binop(BinOp::And, ty, shifted, low_mask(len)) }
}

fn extract_signed(env: &mut LiftEnv, ty: IrType, src: Val, lsb: u32, len: u32, bits: u32) -> Val {
    let top = bits - (lsb + len);
    let left = if top == 0 { src } else { env.ir.binop(BinOp::Shl, ty, src, top) };
    let right_amt = bits - len;
    if right_amt == 0 { left } else { env.ir.binop(BinOp::Ashr, ty, left, right_amt) }
}

const fn low_mask(len: u32) -> u64 {
    if len >= 64 { u64::MAX } else { (1u64 << len) - 1 }
}

fn lift_var_shift(env: &mut LiftEnv, width: Width, op: VarShiftOp, rd: Reg, rn: Reg, rm: Reg) {
    let ty = IrType::from_width(width);
    let a = env.read_gp(rn, width);
    let raw_s = env.read_gp(rm, width);
    let amt = env.ir.binop(BinOp::And, ty, raw_s, width.bits() - 1);
    let out = match op {
        VarShiftOp::Lsl => env.ir.binop(BinOp::Shl, ty, a, amt),
        VarShiftOp::Lsr => env.ir.binop(BinOp::Lshr, ty, a, amt),
        VarShiftOp::Asr => env.ir.binop(BinOp::Ashr, ty, a, amt),
        VarShiftOp::Ror => env
            .ir
            .emit_val(format_args!("call {ty} @llvm.fshr.{ty}({ty} {a}, {ty} {a}, {ty} {amt})")),
    };
    env.write_gp(rd, width, out);
}

fn lift_extr(env: &mut LiftEnv, width: Width, rd: Reg, rn: Reg, rm: Reg, lsb: u8) {
    let ty = IrType::from_width(width);
    let a = env.read_gp(rn, width);
    let b = env.read_gp(rm, width);
    let out = if lsb == 0 {
        b
    } else {
        env.ir.emit_val(format_args!("call {ty} @llvm.fshr.{ty}({ty} {a}, {ty} {b}, {ty} {lsb})"))
    };
    env.write_gp(rd, width, out);
}

fn lift_unary(env: &mut LiftEnv, width: Width, op: UnaryOp, rd: Reg, rn: Reg) {
    let ty = IrType::from_width(width);
    let v = env.read_gp(rn, width);
    let out = match op {
        UnaryOp::Rbit => env.ir.emit_val(format_args!("call {ty} @llvm.bitreverse.{ty}({ty} {v})")),
        UnaryOp::Rev => env.ir.emit_val(format_args!("call {ty} @llvm.bswap.{ty}({ty} {v})")),
        UnaryOp::Rev16 => {
            let mask: i64 =
                if width == Width::W32 { 0x00ff_00ff } else { 0x00ff_00ff_00ff_00ff_u64 as i64 };
            let lo = env.ir.binop(BinOp::And, ty, v, mask);
            let lo_up = env.ir.binop(BinOp::Shl, ty, lo, 8);
            let hi = env.ir.binop(BinOp::Lshr, ty, v, 8);
            let hi_dn = env.ir.binop(BinOp::And, ty, hi, mask);
            env.ir.binop(BinOp::Or, ty, lo_up, hi_dn)
        }
        UnaryOp::Rev32 => {
            let lo32 = env.ir.cast(Cast::Trunc, IrType::I64, v, IrType::I32);
            let hi64 = env.ir.binop(BinOp::Lshr, IrType::I64, v, 32);
            let hi32 = env.ir.cast(Cast::Trunc, IrType::I64, hi64, IrType::I32);
            let lo_sw = env.ir.emit_val(format_args!("call i32 @llvm.bswap.i32(i32 {lo32})"));
            let hi_sw = env.ir.emit_val(format_args!("call i32 @llvm.bswap.i32(i32 {hi32})"));
            let lo_ext = env.ir.cast(Cast::Zext, IrType::I32, lo_sw, IrType::I64);
            let hi_ext = env.ir.cast(Cast::Zext, IrType::I32, hi_sw, IrType::I64);
            let hi_sh = env.ir.binop(BinOp::Shl, IrType::I64, hi_ext, 32);
            env.ir.binop(BinOp::Or, IrType::I64, lo_ext, hi_sh)
        }
        UnaryOp::Clz => {
            env.ir.emit_val(format_args!("call {ty} @llvm.ctlz.{ty}({ty} {v}, i1 false)"))
        }
        UnaryOp::Cls => {
            let sign = env.ir.binop(BinOp::Ashr, ty, v, width.bits() - 1);
            let diff = env.ir.binop(BinOp::Xor, ty, v, sign);
            let lz =
                env.ir.emit_val(format_args!("call {ty} @llvm.ctlz.{ty}({ty} {diff}, i1 false)"));
            env.ir.binop(BinOp::Sub, ty, lz, 1)
        }
    };
    env.write_gp(rd, width, out);
}

fn lift_rmif(env: &mut LiftEnv, rn: Reg, lsb: u8, mask: u8) {
    let val = env.read_gp(rn, Width::X64);
    let rot = if lsb == 0 {
        val
    } else {
        env.ir.emit_val(format_args!("call i64 @llvm.fshr.i64(i64 {val}, i64 {val}, i64 {lsb})"))
    };
    let mut f = env.read_flags();
    let bit_at = |env: &mut LiftEnv, b: u8| {
        let sh = if b == 0 { rot } else { env.ir.binop(BinOp::Lshr, IrType::I64, rot, b) };
        env.ir.cast(Cast::Trunc, IrType::I64, sh, IrType::I1)
    };
    if (mask & 8) != 0 {
        f.n = bit_at(env, 3);
    }
    if (mask & 4) != 0 {
        f.z = bit_at(env, 2);
    }
    if (mask & 2) != 0 {
        f.c = bit_at(env, 1);
    }
    if (mask & 1) != 0 {
        f.v = bit_at(env, 0);
    }
    f.lt = env.ir.binop(BinOp::Xor, IrType::I1, f.n, f.v);
    env.write_flags(f);
}

fn lift_setf(env: &mut LiftEnv, half: bool, rn: Reg) {
    let val = env.read_gp(rn, Width::W32);
    let bits: u8 = if half { 16 } else { 8 };
    let narrow = if half { IrType::I16 } else { IrType::I8 };
    let low = env.ir.cast(Cast::Trunc, IrType::I32, val, narrow);
    let n = env.ir.icmp(Icmp::Slt, narrow, low, 0);
    let z = env.ir.icmp(Icmp::Eq, narrow, low, 0);
    let carry_bit_sh = env.ir.binop(BinOp::Lshr, IrType::I32, val, bits);
    let carry_bit = env.ir.cast(Cast::Trunc, IrType::I32, carry_bit_sh, IrType::I1);
    let v = env.ir.binop(BinOp::Xor, IrType::I1, carry_bit, n);
    let lt = env.ir.binop(BinOp::Xor, IrType::I1, n, v);
    let c = env.read_flags().c;
    env.write_flags(Flags { n, z, c, v, lt });
}
