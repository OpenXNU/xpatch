use super::RegShift;
use super::lift::write_result;
use super::lift_sat::{clamp_to_i128_val, lane_bounds_i128};
use arm64::LaneSize;
use ir::ops::{BinOp, Cast, Icmp};
use ir::{IrType, LiftEnv, Val};

pub(super) fn lift_reg_shift_ext(env: &mut LiftEnv, s: RegShift) {
    let full = s.arr.as_full();
    let ty = IrType::vec_int(full);
    let a = env.read_vec(s.vn, ty);
    let b = env.read_vec(s.vm, ty);
    let count = if s.scalar { 1 } else { s.arr.lanes() };
    let mut out = Val::Zero;
    for i in 0..count {
        let val = env.ir.extract_lane(ty, a, i);
        let sh = env.ir.extract_lane(ty, b, i);
        let res = emit_ext_lane_shift(env, s, val, sh);
        out = env.ir.insert_lane(ty, out, res, i);
    }
    write_result(env, s.vd, ty, out, s.arr.q, s.scalar);
}

fn emit_ext_lane_shift(env: &mut LiftEnv, s: RegShift, val: Val, shift: Val) -> Val {
    let lane = s.arr.lane;
    let ty = IrType::from_lane(lane);
    let bits = i64::from(lane.bits());
    let w = env.ir.cast(if s.signed { Cast::Sext } else { Cast::Zext }, ty, val, IrType::I128);
    let sh8 = env.ir.cast(Cast::Trunc, ty, shift, IrType::I8);
    let sh = env.ir.cast(Cast::Sext, IrType::I8, sh8, IrType::I32);
    let is_right = env.ir.icmp(Icmp::Slt, IrType::I32, sh, 0);
    let r_amt = env.ir.neg(IrType::I32, sh);
    let right = emit_right_i128(env, lane, s.signed, s.rounding, w, r_amt);
    let left = emit_left_i128(env, lane, s.signed, s.saturating, w, sh, bits);
    let chosen = env.ir.select(is_right, IrType::I128, right, left);
    env.ir.cast(Cast::Trunc, IrType::I128, chosen, ty)
}

fn emit_right_i128(
    env: &mut LiftEnv,
    lane: LaneSize,
    signed: bool,
    rounding: bool,
    w: Val,
    r_amt: Val,
) -> Val {
    let bits = i64::from(lane.bits());
    let too_far = env.ir.icmp(Icmp::Sge, IrType::I32, r_amt, bits);
    let safe_r = env.ir.select(too_far, IrType::I32, 1, r_amt);
    let r128 = env.ir.cast(Cast::Zext, IrType::I32, safe_r, IrType::I128);
    let mut num = w;
    if rounding {
        let rm1 = env.ir.binop(BinOp::Sub, IrType::I128, r128, 1);
        let half = env.ir.binop(BinOp::Shl, IrType::I128, 1, rm1);
        num = env.ir.binop(BinOp::Add, IrType::I128, num, half);
    }
    let op = if signed { BinOp::Ashr } else { BinOp::Lshr };
    let shifted = env.ir.binop(op, IrType::I128, num, r128);
    let far_val = if rounding {
        if signed {
            Val::Int(0)
        } else {
            let eq_bits = env.ir.icmp(Icmp::Eq, IrType::I32, r_amt, bits);
            let msb = env.ir.binop(BinOp::Lshr, IrType::I128, w, bits - 1);
            env.ir.select(eq_bits, IrType::I128, msb, 0)
        }
    } else if signed {
        let neg = env.ir.icmp(Icmp::Slt, IrType::I128, w, 0);
        env.ir.select(neg, IrType::I128, -1, 0)
    } else {
        Val::Int(0)
    };
    env.ir.select(too_far, IrType::I128, far_val, shifted)
}

fn emit_left_i128(
    env: &mut LiftEnv,
    lane: LaneSize,
    signed: bool,
    saturating: bool,
    w: Val,
    sh: Val,
    bits: i64,
) -> Val {
    let too_far = env.ir.icmp(Icmp::Sge, IrType::I32, sh, bits);
    let safe_l = env.ir.select(too_far, IrType::I32, 0, sh);
    let l128 = env.ir.cast(Cast::Zext, IrType::I32, safe_l, IrType::I128);
    let shifted = env.ir.binop(BinOp::Shl, IrType::I128, w, l128);
    if !saturating {
        return env.ir.select(too_far, IrType::I128, 0, shifted);
    }
    let clamped = clamp_to_i128_val(env, lane, signed, shifted);
    let is_zero = env.ir.icmp(Icmp::Eq, IrType::I128, w, 0);
    let (lo, hi) = lane_bounds_i128(env, lane, signed);
    let is_neg = env.ir.icmp(Icmp::Slt, IrType::I128, w, 0);
    let sat_far = env.ir.select(is_neg, IrType::I128, lo, hi);
    let far_val = env.ir.select(is_zero, IrType::I128, 0, sat_far);
    env.ir.select(too_far, IrType::I128, far_val, clamped)
}
