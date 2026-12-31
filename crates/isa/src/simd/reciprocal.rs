//! Estimates of the reciprocal and of its square root.
use super::lift_fp::fp_suffix;
use super::lift_fp_estimates::{fp_elem_ty, fp_lit};
use arm64::LaneSize;
use ir::ops::{BinOp, Cast, Fcmp, Icmp};
use ir::{IrType, LiftEnv, Val};

pub(super) fn emit_urecpe(env: &mut LiftEnv, x: Val) -> Val {
    let top_zero = env.ir.icmp(Icmp::Sge, IrType::I32, x, 0);
    let a = env.ir.binop(BinOp::Lshr, IrType::I32, x, 23);
    let two_a = env.ir.binop(BinOp::Shl, IrType::I32, a, 1);
    let denom = env.ir.binop(BinOp::Or, IrType::I32, two_a, 1);
    let q = env.ir.binop(BinOp::Udiv, IrType::I32, 524_288, denom);
    let q1 = env.ir.binop(BinOp::Add, IrType::I32, q, 1);
    let est = env.ir.binop(BinOp::Lshr, IrType::I32, q1, 1);
    let res = env.ir.binop(BinOp::Shl, IrType::I32, est, 23);
    env.ir.select(top_zero, IrType::I32, -1, res)
}

pub(super) fn emit_ursqrte(env: &mut LiftEnv, x: Val) -> Val {
    let low = env.ir.icmp(Icmp::Ult, IrType::I32, x, 0x4000_0000);
    let a = env.ir.binop(BinOp::Lshr, IrType::I32, x, 23);
    let lt256 = env.ir.icmp(Icmp::Ult, IrType::I32, a, 256);
    let a2 = env.ir.binop(BinOp::Shl, IrType::I32, a, 1);
    let s_lo = env.ir.binop(BinOp::Or, IrType::I32, a2, 1);
    let a_even = env.ir.binop(BinOp::And, IrType::I32, a, !1);
    let a_o1 = env.ir.binop(BinOp::Or, IrType::I32, a_even, 1);
    let s_hi = env.ir.binop(BinOp::Shl, IrType::I32, a_o1, 1);
    let s = env.ir.select(lt256, IrType::I32, s_lo, s_hi);
    let sf = env.ir.cast(Cast::UiToFp, IrType::I32, s, IrType::F64);
    let num = fp_lit(env, LaneSize::D64, 268_435_455.0);
    let ratio = env.ir.binop(BinOp::Fdiv, IrType::F64, num, sf);
    let sq = env.ir.emit_val(format_args!("call double @llvm.sqrt.f64(double {ratio})"));
    let b = env.ir.emit_val(format_args!("fptoui double {sq} to i32"));
    let b1 = env.ir.binop(BinOp::Add, IrType::I32, b, 1);
    let est = env.ir.binop(BinOp::Lshr, IrType::I32, b1, 1);
    let res = env.ir.binop(BinOp::Shl, IrType::I32, est, 23);
    env.ir.select(low, IrType::I32, -1, res)
}

pub(super) fn emit_frecpx(env: &mut LiftEnv, lane: LaneSize, x: Val) -> Val {
    let fty = fp_elem_ty(lane);
    let sfx = fp_suffix(lane);
    env.ir.emit_val(format_args!("call {fty} @__xpatch_frecpx_{sfx}({fty} {x})"))
}

/// The reciprocal of numbers below this is too large.
fn smallest_reciprocal(lane: LaneSize) -> f64 {
    2f64.powi(match lane {
        LaneSize::H16 => -16,
        LaneSize::S32 => -128,
        _ => -1024,
    })
}

pub(super) fn emit_frecpe(env: &mut LiftEnv, lane: LaneSize, x: Val) -> Val {
    let fty = fp_elem_ty(lane);
    let sfx = fp_suffix(lane);
    let x = env.ir.flush_subnormal(fty, x);
    let estimate = env.ir.emit_val(format_args!("call {fty} @__xpatch_frecpe_{sfx}({fty} {x})"));
    if !env.ir.strict_fp {
        return estimate;
    }
    // The rounding mode decides between infinity and the largest number.
    let (one, limit) = (fp_lit(env, lane, 1.0), fp_lit(env, lane, smallest_reciprocal(lane)));
    let quotient = env.ir.binop(BinOp::Fdiv, fty, one, x);
    let low = fp_lit(env, lane, -smallest_reciprocal(lane));
    let is_small = env.ir.fcmp(Fcmp::Olt, fty, x, limit);
    let is_large = env.ir.fcmp(Fcmp::Ogt, fty, x, low);
    let overflows = env.ir.binop(BinOp::And, IrType::I1, is_small, is_large);
    let result = env.ir.select(overflows, fty, quotient, estimate);
    env.ir.flush_subnormal(fty, result)
}

pub(super) fn emit_frsqrte(env: &mut LiftEnv, lane: LaneSize, x: Val) -> Val {
    let fty = fp_elem_ty(lane);
    let sfx = fp_suffix(lane);
    let x = env.ir.flush_subnormal(fty, x);
    env.ir.emit_val(format_args!("call {fty} @__xpatch_frsqrte_{sfx}({fty} {x})"))
}
