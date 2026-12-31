use super::conv::{
    call_unary, lift_fjcvtzs, lift_fp_to_int, lift_int_to_fp, lift_rint, sign_bit_mask,
};
use super::{FloatOp, FmaOp, FpBinOp, FpPrecision, FpUnaryOp};
use crate::simd::lift_fp::scalar_fp_minmax;
use arm64::{Cond, VecReg, Width};
use ir::ops::{BinOp, Cast, Fcmp};
use ir::{Flags, Half, IrType, LiftEnv, LiftError, Val};

pub fn lift(insn: FloatOp, env: &mut LiftEnv) -> Result<(), LiftError> {
    match insn {
        FloatOp::FmovGpToFp { prec, vd, rn } => {
            let bits = env.read_gp(rn, Width::X64);
            let low = keep_prec(env, prec, bits);
            env.write_vec_low(vd, low);
        }
        FloatOp::FmovFpToGp { prec, rd, vn } => {
            let bits = env.read_vec_low(vn);
            let low = keep_prec(env, prec, bits);
            env.write_gp(rd, Width::X64, low);
        }
        FloatOp::FmovHighGpToFp { vd, rn } => {
            let val = env.read_gp(rn, Width::X64);
            env.trace.reads.insert(vd);
            env.trace.writes.insert(vd);
            env.ir.store_half(vd, Half::High, val);
        }
        FloatOp::FmovHighFpToGp { rd, vn } => {
            env.trace.reads.insert(vn);
            let val = env.ir.load_half(vn, Half::High, IrType::I64);
            env.write_gp(rd, Width::X64, val);
        }
        FloatOp::FmovReg { prec, vd, vn } => {
            let bits = env.read_vec_low(vn);
            let low = keep_prec(env, prec, bits);
            env.write_vec_low(vd, low);
        }
        FloatOp::FmovImm { vd, bits } => env.write_vec_low(vd, bits),
        FloatOp::Unary { prec, op, vd, vn } => lift_unary(env, prec, op, vd, vn),
        FloatOp::Convert { from, to, vd, vn } => lift_convert(env, from, to, vd, vn),
        FloatOp::Bin { prec, op, vd, vn, vm } => lift_bin(env, prec, op, vd, vn, vm),
        FloatOp::MulAdd { prec, op, vd, vn, vm, va } => lift_fma(env, prec, op, vd, vn, vm, va),
        FloatOp::Cmp { prec, vn, vm } => lift_fcmp(env, prec, vn, vm),
        FloatOp::Ccmp { prec, cond, vn, vm, nzcv } => lift_fccmp(env, prec, cond, vn, vm, nzcv),
        FloatOp::Csel { prec, cond, vd, vn, vm } => lift_fcsel(env, prec, cond, vd, vn, vm),
        FloatOp::FpToInt(op) => lift_fp_to_int(env, op),
        FloatOp::IntToFp { prec, src_w, signed, fbits, vd, rn } => {
            lift_int_to_fp(env, prec, src_w, signed, fbits, vd, rn)
        }
        FloatOp::Fjcvtzs { rd, vn } => lift_fjcvtzs(env, rd, vn),
    }
    Ok(())
}

fn keep_prec(env: &mut LiftEnv, prec: FpPrecision, bits: Val) -> Val {
    let ty = prec.int_type();
    let low = env.ir.cast(Cast::Trunc, IrType::I64, bits, ty);
    env.ir.cast(Cast::Zext, ty, low, IrType::I64)
}

pub(super) fn read_prec_fp(env: &mut LiftEnv, v: VecReg, prec: FpPrecision) -> Val {
    match prec {
        FpPrecision::Half => {
            let raw = env.read_vec_low(v);
            let lo = env.ir.cast(Cast::Trunc, IrType::I64, raw, IrType::I16);
            env.ir.cast(Cast::Bitcast, IrType::I16, lo, IrType::F16)
        }
        FpPrecision::Single => env.read_fp(v, Width::W32),
        FpPrecision::Double => env.read_fp(v, Width::X64),
    }
}

pub(super) fn write_prec_fp(env: &mut LiftEnv, v: VecReg, prec: FpPrecision, val: Val) {
    match prec {
        FpPrecision::Half => {
            let bits = env.ir.cast(Cast::Bitcast, IrType::F16, val, IrType::I16);
            let lo = env.ir.cast(Cast::Zext, IrType::I16, bits, IrType::I64);
            env.write_vec_low(v, lo);
        }
        FpPrecision::Single => env.write_fp(v, Width::W32, val),
        FpPrecision::Double => env.write_fp(v, Width::X64, val),
    }
}

fn lift_convert(env: &mut LiftEnv, from: FpPrecision, to: FpPrecision, vd: VecReg, vn: VecReg) {
    let val = read_prec_fp(env, vn, from);
    let widen = matches!(
        (from, to),
        (FpPrecision::Half, FpPrecision::Single | FpPrecision::Double)
            | (FpPrecision::Single, FpPrecision::Double)
    );
    let cast = if widen { Cast::FpExt } else { Cast::FpTrunc };
    let out = env.ir.cast(cast, from.ir_type(), val, to.ir_type());
    write_prec_fp(env, vd, to, out);
}

fn lift_unary(env: &mut LiftEnv, prec: FpPrecision, op: FpUnaryOp, vd: VecReg, vn: VecReg) {
    match op {
        FpUnaryOp::Abs => {
            let raw = env.read_vec_low(vn);
            let bits = keep_prec(env, prec, raw);
            let res = env.ir.binop(BinOp::And, IrType::I64, bits, !sign_bit_mask(prec));
            env.write_vec_low(vd, res);
        }
        FpUnaryOp::Neg => {
            let raw = env.read_vec_low(vn);
            let bits = keep_prec(env, prec, raw);
            let res = env.ir.binop(BinOp::Xor, IrType::I64, bits, sign_bit_mask(prec));
            env.write_vec_low(vd, res);
        }
        FpUnaryOp::Sqrt => {
            let val = read_prec_fp(env, vn, prec);
            let res = call_unary(env, prec, "sqrt", val);
            write_prec_fp(env, vd, prec, res);
        }
        FpUnaryOp::Rint(mode) => lift_rint(env, prec, mode, vd, vn),
    }
}

fn lift_bin(env: &mut LiftEnv, prec: FpPrecision, op: FpBinOp, vd: VecReg, vn: VecReg, vm: VecReg) {
    let ty = prec.ir_type();
    let a = read_prec_fp(env, vn, prec);
    let b = read_prec_fp(env, vm, prec);
    let res = match op {
        FpBinOp::Add => env.ir.binop(BinOp::Fadd, ty, a, b),
        FpBinOp::Sub => env.ir.binop(BinOp::Fsub, ty, a, b),
        FpBinOp::Mul => env.ir.binop(BinOp::Fmul, ty, a, b),
        FpBinOp::Div => env.ir.binop(BinOp::Fdiv, ty, a, b),
        FpBinOp::Nmul => {
            let prod = env.ir.binop(BinOp::Fmul, ty, a, b);
            env.ir.emit_val(format_args!("fneg {ty} {prod}"))
        }
        FpBinOp::Max => scalar_fp_minmax(env, ty, "maximum", false, a, b),
        FpBinOp::Min => scalar_fp_minmax(env, ty, "minimum", false, a, b),
        FpBinOp::MaxNm => scalar_fp_minmax(env, ty, "maximum", true, a, b),
        FpBinOp::MinNm => scalar_fp_minmax(env, ty, "minimum", true, a, b),
    };
    write_prec_fp(env, vd, prec, res);
}

fn lift_fma(
    env: &mut LiftEnv,
    prec: FpPrecision,
    op: FmaOp,
    vd: VecReg,
    vn: VecReg,
    vm: VecReg,
    va: VecReg,
) {
    let ty = prec.ir_type();
    let n = read_prec_fp(env, vn, prec);
    let m = read_prec_fp(env, vm, prec);
    let a = read_prec_fp(env, va, prec);
    let (lhs, addend) = match op {
        FmaOp::Madd => (n, a),
        FmaOp::Msub => (env.ir.emit_val(format_args!("fneg {ty} {n}")), a),
        FmaOp::Nmadd => (
            env.ir.emit_val(format_args!("fneg {ty} {n}")),
            env.ir.emit_val(format_args!("fneg {ty} {a}")),
        ),
        FmaOp::Nmsub => (n, env.ir.emit_val(format_args!("fneg {ty} {a}"))),
    };
    let res = env.ir.fma(ty, lhs, m, addend);
    write_prec_fp(env, vd, prec, res);
}

/// A comparison with NaN sets C and V.
fn lift_fcmp(env: &mut LiftEnv, prec: FpPrecision, vn: VecReg, vm: Option<VecReg>) {
    let ty = prec.ir_type();
    let a = read_prec_fp(env, vn, prec);
    let b = vm.map_or(Val::Zero, |vm| read_prec_fp(env, vm, prec));
    let n = env.ir.fcmp(Fcmp::Olt, ty, a, b);
    let z = env.ir.fcmp(Fcmp::Oeq, ty, a, b);
    let c = env.ir.fcmp(Fcmp::Uge, ty, a, b);
    let v = env.ir.fcmp(Fcmp::Uno, ty, a, b);
    let lt = env.ir.fcmp(Fcmp::Ult, ty, a, b);
    env.write_flags(Flags { n, z, c, v, lt });
}

fn lift_fccmp(env: &mut LiftEnv, prec: FpPrecision, cond: Cond, vn: VecReg, vm: VecReg, nzcv: u8) {
    let take = env.eval_cond(cond);
    lift_fcmp(env, prec, vn, Some(vm));
    let compared = env.read_flags();
    let (fn_, fz, fc, fv) = ((nzcv & 8) != 0, (nzcv & 4) != 0, (nzcv & 2) != 0, (nzcv & 1) != 0);
    let flags = {
        let mut pick = |flag, otherwise: bool| env.ir.select(take, IrType::I1, flag, otherwise);
        Flags {
            n: pick(compared.n, fn_),
            z: pick(compared.z, fz),
            c: pick(compared.c, fc),
            v: pick(compared.v, fv),
            lt: pick(compared.lt, fn_ != fv),
        }
    };
    env.write_flags(flags);
}

fn lift_fcsel(
    env: &mut LiftEnv,
    prec: FpPrecision,
    cond: Cond,
    vd: VecReg,
    vn: VecReg,
    vm: VecReg,
) {
    let raw_a = env.read_vec_low(vn);
    let raw_b = env.read_vec_low(vm);
    let a = keep_prec(env, prec, raw_a);
    let b = keep_prec(env, prec, raw_b);
    let take = env.eval_cond(cond);
    let out = env.ir.select(take, IrType::I64, a, b);
    env.write_vec_low(vd, out);
}
