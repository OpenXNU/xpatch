use super::lift::{read_prec_fp, write_prec_fp};
use super::{FpPrecision, FpToIntOp, IntRound, RintMode};
use arm64::{Reg, VecReg, Width};
use ir::ops::{BinOp, Cast, Fcmp, Icmp};
use ir::{Flags, IrType, LiftEnv, Val};

const F16_NEG_ZERO: i64 = 0x8000;
const F32_NEG_ZERO: i64 = 0x8000_0000_u32 as i64;
const F64_NEG_ZERO: i64 = i64::MIN;
const F32_INT32_BOUND: f64 = 2_147_483_648.0;
const F64_INT64_BOUND: f64 = 9_223_372_036_854_775_808.0;
const JS_MOD_SCALE: f64 = 4_294_967_296.0;
const F64_EXACT_LIMIT: i64 = 1 << 53;
const F64_LOST_BITS: i64 = (1 << 11) - 1;
const JS_MAX_EXACT_MOD: f64 = 1.934_281_311_383_406_7e25;

pub(super) fn lift_rint(
    env: &mut LiftEnv,
    prec: FpPrecision,
    mode: RintMode,
    vd: VecReg,
    vn: VecReg,
) {
    let val = read_prec_fp(env, vn, prec);
    let out = match mode {
        RintMode::NearestEven => call_unary(env, prec, "roundeven", val),
        RintMode::PlusInf => call_unary(env, prec, "ceil", val),
        RintMode::MinusInf => call_unary(env, prec, "floor", val),
        RintMode::TowardZero => call_unary(env, prec, "trunc", val),
        RintMode::TiesAway => call_unary(env, prec, "round", val),
        RintMode::Int32Zero => lift_frint_bounded(env, prec, "trunc", F32_INT32_BOUND, val),
        RintMode::Current => call_unary(env, prec, "nearbyint", val),
        RintMode::CurrentExact => call_unary(env, prec, "rint", val),
        RintMode::Int32Exact => lift_frint_bounded(env, prec, "rint", F32_INT32_BOUND, val),
        RintMode::Int64Zero => lift_frint_bounded(env, prec, "trunc", F64_INT64_BOUND, val),
        RintMode::Int64Exact => lift_frint_bounded(env, prec, "rint", F64_INT64_BOUND, val),
    };
    write_prec_fp(env, vd, prec, out);
}

fn lift_frint_bounded(
    env: &mut LiftEnv,
    prec: FpPrecision,
    round_fn: &str,
    bound: f64,
    val: Val,
) -> Val {
    let ty = prec.ir_type();
    let rounded = call_unary(env, prec, round_fn, val);
    let lo = fp_const(env, prec, -bound);
    let hi = fp_const(env, prec, bound);
    let ge_lo = env.ir.fcmp(Fcmp::Oge, ty, rounded, lo);
    let lt_hi = env.ir.fcmp(Fcmp::Olt, ty, rounded, hi);
    let in_range = env.ir.binop(BinOp::And, IrType::I1, ge_lo, lt_hi);
    env.ir.select(in_range, ty, rounded, lo)
}

pub(super) fn lift_fp_to_int(env: &mut LiftEnv, op: FpToIntOp) {
    let mut prec = op.prec;
    let mut fp = read_prec_fp(env, op.vn, prec);
    if op.fbits > 0 {
        if prec == FpPrecision::Half {
            fp = env.ir.cast(Cast::FpExt, IrType::F16, fp, IrType::F64);
            prec = FpPrecision::Double;
        }
        let scale = fp_const(env, prec, 2f64.powi(i32::from(op.fbits)));
        fp = env.ir.binop(BinOp::Fmul, prec.ir_type(), fp, scale);
    }
    let round = match op.round {
        IntRound::TowardZero => None,
        IntRound::NearestEven => Some("roundeven"),
        IntRound::PlusInf => Some("ceil"),
        IntRound::MinusInf => Some("floor"),
        IntRound::TiesAway => Some("round"),
    };
    let dst_ty = IrType::from_width(op.dst_w);
    let res = env.ir.fp_to_int(op.signed, round, prec.ir_type(), fp, dst_ty);
    env.write_gp(op.rd, op.dst_w, res);
}

pub(super) fn lift_int_to_fp(
    env: &mut LiftEnv,
    prec: FpPrecision,
    src_w: Width,
    signed: bool,
    fbits: u8,
    vd: VecReg,
    rn: Reg,
) {
    let src = env.read_gp(rn, src_w);
    let cast = if signed { Cast::SiToFp } else { Cast::UiToFp };
    let fp = if prec == FpPrecision::Half && fbits > 0 {
        let src = if src_w == Width::X64 { round_to_odd(env, src) } else { src };
        let wide = env.ir.cast(cast, IrType::from_width(src_w), src, IrType::F64);
        let scale = fp_const(env, FpPrecision::Double, 2f64.powi(-i32::from(fbits)));
        let scaled = env.ir.binop(BinOp::Fmul, IrType::F64, wide, scale);
        env.ir.cast(Cast::FpTrunc, IrType::F64, scaled, IrType::F16)
    } else {
        let fp_ty = prec.ir_type();
        let mut out = env.ir.cast(cast, IrType::from_width(src_w), src, fp_ty);
        if fbits > 0 {
            let scale = fp_const(env, prec, 2f64.powi(-i32::from(fbits)));
            out = env.ir.binop(BinOp::Fmul, fp_ty, out, scale);
        }
        out
    };
    write_prec_fp(env, vd, prec, fp);
}

/// Keeps the lost low bits as one odd bit, so the later rounding to half stays correct.
fn round_to_odd(env: &mut LiftEnv, src: Val) -> Val {
    let ty = IrType::I64;
    let shifted = env.ir.binop(BinOp::Add, ty, src, F64_EXACT_LIMIT);
    let inexact = env.ir.icmp(Icmp::Ugt, ty, shifted, 2 * F64_EXACT_LIMIT);
    let low = env.ir.binop(BinOp::And, ty, src, F64_LOST_BITS);
    let has_low = env.ir.icmp(Icmp::Ne, ty, low, 0);
    let odd = env.ir.select(has_low, ty, F64_LOST_BITS + 1, 0);
    let high = env.ir.binop(BinOp::And, ty, src, !F64_LOST_BITS);
    let rounded = env.ir.binop(BinOp::Or, ty, high, odd);
    env.ir.select(inexact, ty, rounded, src)
}

pub(super) fn lift_fjcvtzs(env: &mut LiftEnv, rd: Reg, vn: VecReg) {
    let d = env.read_fp(vn, Width::X64);
    let trunc = call_unary(env, FpPrecision::Double, "trunc", d);
    let max_mod = fp_const(env, FpPrecision::Double, JS_MAX_EXACT_MOD);
    let neg_max = fp_const(env, FpPrecision::Double, -JS_MAX_EXACT_MOD);
    let lo_ok = env.ir.fcmp(Fcmp::Ogt, IrType::F64, trunc, neg_max);
    let hi_ok = env.ir.fcmp(Fcmp::Olt, IrType::F64, trunc, max_mod);
    let in_mod = env.ir.binop(BinOp::And, IrType::I1, lo_ok, hi_ok);
    let safe = env.ir.select(in_mod, IrType::F64, trunc, Val::Zero);

    let inv_2_32 = fp_const(env, FpPrecision::Double, 1.0 / JS_MOD_SCALE);
    let scale = fp_const(env, FpPrecision::Double, JS_MOD_SCALE);
    let q = env.ir.binop(BinOp::Fmul, IrType::F64, safe, inv_2_32);
    let qf = call_unary(env, FpPrecision::Double, "floor", q);
    let prod = env.ir.binop(BinOp::Fmul, IrType::F64, qf, scale);
    let rem = env.ir.binop(BinOp::Fsub, IrType::F64, safe, prod);
    let u32_val = env.ir.fp_to_int(false, None, IrType::F64, rem, IrType::I32);
    let res = env.ir.select(in_mod, IrType::I32, u32_val, 0);
    env.write_gp(rd, Width::W32, res);

    let back = env.ir.cast(Cast::SiToFp, IrType::I32, res, IrType::F64);
    let exact_val = env.ir.fcmp(Fcmp::Oeq, IrType::F64, back, d);
    let bits = env.ir.cast(Cast::Bitcast, IrType::F64, d, IrType::I64);
    let not_neg_zero = env.ir.icmp(Icmp::Ne, IrType::I64, bits, F64_NEG_ZERO);
    let z = env.ir.binop(BinOp::And, IrType::I1, exact_val, not_neg_zero);
    env.write_flags(Flags {
        n: false.into(),
        z,
        c: false.into(),
        v: false.into(),
        lt: false.into(),
    });
}

pub(super) fn call_unary(env: &mut LiftEnv, prec: FpPrecision, name: &str, val: Val) -> Val {
    env.ir.fp_unary(name, prec.ir_type(), val)
}

pub(super) fn fp_const(env: &mut LiftEnv, prec: FpPrecision, val: f64) -> Val {
    match prec {
        FpPrecision::Half => {
            let f = env.ir.cast(
                Cast::Bitcast,
                IrType::I32,
                i64::from((val as f32).to_bits()),
                IrType::F32,
            );
            env.ir.cast(Cast::FpTrunc, IrType::F32, f, IrType::F16)
        }
        FpPrecision::Single => {
            let bits = i64::from((val as f32).to_bits());
            env.ir.cast(Cast::Bitcast, IrType::I32, bits, IrType::F32)
        }
        FpPrecision::Double => {
            let bits = val.to_bits() as i64;
            env.ir.cast(Cast::Bitcast, IrType::I64, bits, IrType::F64)
        }
    }
}

pub(super) const fn sign_bit_mask(prec: FpPrecision) -> i64 {
    match prec {
        FpPrecision::Half => F16_NEG_ZERO,
        FpPrecision::Single => F32_NEG_ZERO,
        FpPrecision::Double => F64_NEG_ZERO,
    }
}
