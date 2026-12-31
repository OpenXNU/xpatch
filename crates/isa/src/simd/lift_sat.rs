use super::lift::{write_result, write_scalar_lane};
use super::lift_shift::{wider_lane, write_narrow_half};
use super::{NarrowOp, ShiftImmOp, VecBinOp, VecUnaryOp, WidenOp};
use arm64::{Arrangement, LaneSize, VecReg};
use ir::ops::{BinOp, Cast, Icmp};
use ir::{IrType, LiftEnv, ScalarTy, Val};

pub(super) fn lift_sat_or_halving_bin(
    env: &mut LiftEnv,
    op: VecBinOp,
    arr: Arrangement,
    scalar: bool,
    vd: VecReg,
    vn: VecReg,
    vm: VecReg,
) {
    let full = arr.as_full();
    let ty = IrType::vec_int(full);
    let a = env.read_vec(vn, ty);
    let b = env.read_vec(vm, ty);
    let res = match op {
        VecBinOp::Sqadd | VecBinOp::Uqadd | VecBinOp::Sqsub | VecBinOp::Uqsub => {
            lift_sat_add_sub(env, op, arr.lane, ty, a, b)
        }
        VecBinOp::Shadd | VecBinOp::Uhadd => {
            let and = env.ir.binop(BinOp::And, ty, a, b);
            let xor = env.ir.binop(BinOp::Xor, ty, a, b);
            let one = splat(env, ty, full.lanes(), 1);
            let sh = env.ir.binop(
                if op == VecBinOp::Shadd { BinOp::Ashr } else { BinOp::Lshr },
                ty,
                xor,
                one,
            );
            env.ir.binop(BinOp::Add, ty, and, sh)
        }
        VecBinOp::Srhadd | VecBinOp::Urhadd => {
            let or = env.ir.binop(BinOp::Or, ty, a, b);
            let xor = env.ir.binop(BinOp::Xor, ty, a, b);
            let one = splat(env, ty, full.lanes(), 1);
            let sh = env.ir.binop(
                if op == VecBinOp::Srhadd { BinOp::Ashr } else { BinOp::Lshr },
                ty,
                xor,
                one,
            );
            env.ir.binop(BinOp::Sub, ty, or, sh)
        }
        VecBinOp::Shsub | VecBinOp::Uhsub => {
            lift_hsub(env, op == VecBinOp::Shsub, arr.lane, ty, full.lanes(), a, b)
        }
        VecBinOp::Sabd | VecBinOp::Uabd | VecBinOp::Saba | VecBinOp::Uaba => {
            let signed = matches!(op, VecBinOp::Sabd | VecBinOp::Saba);
            let abd = lift_abd(env, signed, ty, full.lanes(), a, b);
            if matches!(op, VecBinOp::Saba | VecBinOp::Uaba) {
                let acc = env.read_vec(vd, ty);
                env.ir.binop(BinOp::Add, ty, acc, abd)
            } else {
                abd
            }
        }
        _ => a,
    };
    write_result(env, vd, ty, res, arr.q, scalar);
}

fn lift_sat_add_sub(
    env: &mut LiftEnv,
    op: VecBinOp,
    lane: LaneSize,
    ty: IrType,
    a: Val,
    b: Val,
) -> Val {
    let intr = match op {
        VecBinOp::Sqadd => "sadd.sat",
        VecBinOp::Uqadd => "uadd.sat",
        VecBinOp::Sqsub => "ssub.sat",
        _ => "usub.sat",
    };
    let sfx = match lane {
        LaneSize::B8 => "v16i8",
        LaneSize::H16 => "v8i16",
        LaneSize::S32 => "v4i32",
        LaneSize::D64 => "v2i64",
    };
    env.ir.emit_val(format_args!("call {ty} @llvm.{intr}.{sfx}({ty} {a}, {ty} {b})"))
}

fn lift_hsub(
    env: &mut LiftEnv,
    signed: bool,
    lane: LaneSize,
    ty: IrType,
    lanes: u8,
    a: Val,
    b: Val,
) -> Val {
    let wscalar = match wider_lane(lane) {
        LaneSize::H16 => ScalarTy::I16,
        LaneSize::S32 => ScalarTy::I32,
        _ => ScalarTy::I64,
    };
    let wty = IrType::Vec(lanes, wscalar);
    let ext = if signed { Cast::Sext } else { Cast::Zext };
    let wa = env.ir.cast(ext, ty, a, wty);
    let wb = env.ir.cast(ext, ty, b, wty);
    let d = env.ir.binop(BinOp::Sub, wty, wa, wb);
    let one = splat(env, wty, lanes, 1);
    let h = env.ir.binop(BinOp::Ashr, wty, d, one);
    env.ir.cast(Cast::Trunc, wty, h, ty)
}

fn lift_abd(env: &mut LiftEnv, signed: bool, ty: IrType, lanes: u8, a: Val, b: Val) -> Val {
    let cmp = env.ir.icmp(if signed { Icmp::Sgt } else { Icmp::Ugt }, ty, a, b);
    let hi = env.ir.emit_val(format_args!("select <{lanes} x i1> {cmp}, {ty} {a}, {ty} {b}"));
    let lo = env.ir.emit_val(format_args!("select <{lanes} x i1> {cmp}, {ty} {b}, {ty} {a}"));
    env.ir.binop(BinOp::Sub, ty, hi, lo)
}

pub(super) fn lift_sat_unary(
    env: &mut LiftEnv,
    op: VecUnaryOp,
    arr: Arrangement,
    scalar: bool,
    vd: VecReg,
    vn: VecReg,
) {
    let full = arr.as_full();
    let ty = IrType::vec_int(full);
    let ety = ty.lane();
    let a = env.read_vec(vn, ty);
    let count = if scalar { 1 } else { arr.lanes() };
    let mut out = Val::Zero;
    match op {
        VecUnaryOp::Sqabs | VecUnaryOp::Sqneg => {
            let neg = lift_sat_add_sub(env, VecBinOp::Sqsub, arr.lane, ty, Val::Zero, a);
            let res = if op == VecUnaryOp::Sqneg {
                neg
            } else {
                let is_neg = env.ir.icmp(Icmp::Slt, ty, a, Val::Zero);
                env.ir.emit_val(format_args!(
                    "select <{} x i1> {is_neg}, {ty} {neg}, {ty} {a}",
                    full.lanes()
                ))
            };
            write_result(env, vd, ty, res, arr.q, scalar);
            return;
        }
        VecUnaryOp::Suqadd | VecUnaryOp::Usqadd => {
            let acc = env.read_vec(vd, ty);
            let dst_signed = op == VecUnaryOp::Suqadd;
            for i in 0..count {
                let d_l = env.ir.extract_lane(ty, acc, i);
                let n_l = env.ir.extract_lane(ty, a, i);
                let d_w = env.ir.cast(
                    if dst_signed { Cast::Sext } else { Cast::Zext },
                    ety,
                    d_l,
                    IrType::I128,
                );
                let n_w = env.ir.cast(
                    if dst_signed { Cast::Zext } else { Cast::Sext },
                    ety,
                    n_l,
                    IrType::I128,
                );
                let sum = env.ir.binop(BinOp::Add, IrType::I128, d_w, n_w);
                let clamped = clamp_i128(env, arr.lane, dst_signed, sum);
                out = env.ir.insert_lane(ty, out, clamped, i);
            }
        }
        _ => {}
    }
    write_result(env, vd, ty, out, arr.q, scalar);
}

pub(super) fn lift_sat_shift_imm(
    env: &mut LiftEnv,
    op: ShiftImmOp,
    arr: Arrangement,
    scalar: bool,
    shift: u8,
    vd: VecReg,
    vn: VecReg,
) {
    match op {
        ShiftImmOp::Sqshl | ShiftImmOp::Uqshl | ShiftImmOp::Sqshlu => {
            let full = arr.as_full();
            let ty = IrType::vec_int(full);
            let lanes = full.lanes();
            let a = env.read_vec(vn, ty);
            let sh_v = splat(env, ty, lanes, i64::from(shift));
            let shifted = env.ir.binop(BinOp::Shl, ty, a, sh_v);
            let out = match op {
                ShiftImmOp::Sqshl => {
                    let bits = arr.lane.bits();
                    let back = env.ir.binop(BinOp::Ashr, ty, shifted, sh_v);
                    let ovf = env.ir.icmp(Icmp::Ne, ty, back, a);
                    let is_neg = env.ir.icmp(Icmp::Slt, ty, a, Val::Zero);
                    let smin = splat(env, ty, lanes, (1u64 << (bits - 1)).wrapping_neg() as i64);
                    let smax = splat(env, ty, lanes, ((1u64 << (bits - 1)) - 1) as i64);
                    let sat = vec_select(env, ty, lanes, is_neg, smin, smax);
                    vec_select(env, ty, lanes, ovf, sat, shifted)
                }
                ShiftImmOp::Uqshl => {
                    let back = env.ir.binop(BinOp::Lshr, ty, shifted, sh_v);
                    let ovf = env.ir.icmp(Icmp::Ne, ty, back, a);
                    let umax = splat(env, ty, lanes, -1);
                    vec_select(env, ty, lanes, ovf, umax, shifted)
                }
                _ => {
                    let is_neg = env.ir.icmp(Icmp::Slt, ty, a, Val::Zero);
                    let back = env.ir.binop(BinOp::Lshr, ty, shifted, sh_v);
                    let ovf = env.ir.icmp(Icmp::Ne, ty, back, a);
                    let umax = splat(env, ty, lanes, -1);
                    let pos = vec_select(env, ty, lanes, ovf, umax, shifted);
                    vec_select(env, ty, lanes, is_neg, Val::Zero, pos)
                }
            };
            write_result(env, vd, ty, out, arr.q, scalar);
        }
        ShiftImmOp::Sqshrn { high, round }
        | ShiftImmOp::Uqshrn { high, round }
        | ShiftImmOp::Sqshrun { high, round } => {
            let args = SatNarrowArgs { op, dst_lane: arr.lane, high, round, scalar, shift };
            emit_sat_narrow(env, args, vd, vn);
        }
        _ => {}
    }
}

struct SatNarrowArgs {
    op: ShiftImmOp,
    dst_lane: LaneSize,
    high: bool,
    round: bool,
    scalar: bool,
    shift: u8,
}

fn emit_sat_narrow(env: &mut LiftEnv, a: SatNarrowArgs, vd: VecReg, vn: VecReg) {
    let src_signed = !matches!(a.op, ShiftImmOp::Uqshrn { .. });
    let dst_signed = matches!(a.op, ShiftImmOp::Sqshrn { .. });
    let src_arr = Arrangement::full(wider_lane(a.dst_lane));
    let src_ty = IrType::vec_int(src_arr);
    let lanes = src_arr.lanes();
    let src = env.read_vec(vn, src_ty);
    let sh_v = splat(env, src_ty, lanes, i64::from(a.shift));
    let mut shifted =
        env.ir.binop(if src_signed { BinOp::Ashr } else { BinOp::Lshr }, src_ty, src, sh_v);
    if a.round {
        let sh_m1 = splat(env, src_ty, lanes, i64::from(a.shift - 1));
        let rbit = env.ir.binop(BinOp::Lshr, src_ty, src, sh_m1);
        let one = splat(env, src_ty, lanes, 1);
        let inc = env.ir.binop(BinOp::And, src_ty, rbit, one);
        shifted = env.ir.binop(BinOp::Add, src_ty, shifted, inc);
    }
    let narrow = clamp_narrow_vec(env, a.dst_lane, src_signed, dst_signed, shifted);
    write_narrow_out(env, vd, a.dst_lane, narrow, a.high, a.scalar);
}

pub(super) fn lift_narrow_int(
    env: &mut LiftEnv,
    op: NarrowOp,
    dst_lane: LaneSize,
    high: bool,
    scalar: bool,
    vd: VecReg,
    vn: VecReg,
) {
    let src_arr = Arrangement::full(wider_lane(dst_lane));
    let src_ty = IrType::vec_int(src_arr);
    let half_ty = IrType::vec_int(Arrangement { lane: dst_lane, q: false });
    let src = env.read_vec(vn, src_ty);
    if op == NarrowOp::Xtn {
        let narrow = env.ir.cast(Cast::Trunc, src_ty, src, half_ty);
        let half = env.ir.cast(Cast::Bitcast, half_ty, narrow, IrType::I64);
        write_narrow_half(env, vd, half, high);
        return;
    }
    let narrow = clamp_narrow_vec(env, dst_lane, op != NarrowOp::Uqxtn, op == NarrowOp::Sqxtn, src);
    write_narrow_out(env, vd, dst_lane, narrow, high, scalar);
}

fn clamp_narrow_vec(
    env: &mut LiftEnv,
    dst_lane: LaneSize,
    src_signed: bool,
    dst_signed: bool,
    v: Val,
) -> Val {
    let src_arr = Arrangement::full(wider_lane(dst_lane));
    let (src_ty, lanes) = (IrType::vec_int(src_arr), src_arr.lanes());
    let half_ty = IrType::vec_int(Arrangement { lane: dst_lane, q: false });
    let bits = dst_lane.bits();
    let clamped = if !src_signed && !dst_signed {
        let hi = splat(env, src_ty, lanes, ((1u64 << bits) - 1) as i64);
        let gt = env.ir.icmp(Icmp::Ugt, src_ty, v, hi);
        vec_select(env, src_ty, lanes, gt, hi, v)
    } else {
        let (lo_c, hi_c) = if dst_signed {
            ((1u64 << (bits - 1)).wrapping_neg() as i64, ((1u64 << (bits - 1)) - 1) as i64)
        } else {
            (0, ((1u64 << bits) - 1) as i64)
        };
        let lo = splat(env, src_ty, lanes, lo_c);
        let hi = splat(env, src_ty, lanes, hi_c);
        let lt = env.ir.icmp(Icmp::Slt, src_ty, v, lo);
        let step = vec_select(env, src_ty, lanes, lt, lo, v);
        let gt = env.ir.icmp(Icmp::Sgt, src_ty, step, hi);
        vec_select(env, src_ty, lanes, gt, hi, step)
    };
    env.ir.cast(Cast::Trunc, src_ty, clamped, half_ty)
}

fn write_narrow_out(
    env: &mut LiftEnv,
    vd: VecReg,
    dst_lane: LaneSize,
    narrow: Val,
    high: bool,
    scalar: bool,
) {
    let half_ty = IrType::vec_int(Arrangement { lane: dst_lane, q: false });
    if scalar {
        let elem = env.ir.extract_lane(half_ty, narrow, 0);
        write_scalar_lane(env, vd, dst_lane, elem);
    } else {
        let half = env.ir.cast(Cast::Bitcast, half_ty, narrow, IrType::I64);
        write_narrow_half(env, vd, half, high);
    }
}

fn vec_select(env: &mut LiftEnv, ty: IrType, lanes: u8, cond: Val, t: Val, f: Val) -> Val {
    env.ir.emit_val(format_args!("select <{lanes} x i1> {cond}, {ty} {t}, {ty} {f}"))
}

pub(super) fn lift_widen_shll(
    env: &mut LiftEnv,
    op: WidenOp,
    src_lane: LaneSize,
    high: bool,
    vd: VecReg,
    vn: VecReg,
) {
    if op != WidenOp::Shll {
        return;
    }
    let full = Arrangement::full(src_lane);
    let src_ty = IrType::vec_int(full);
    let half_n = full.lanes() / 2;
    let half_ty = IrType::vec_int(Arrangement { lane: src_lane, q: false });
    let dst_ty = IrType::vec_int(Arrangement::full(wider_lane(src_lane)));
    let a = env.read_vec(vn, src_ty);
    let base = if high { half_n } else { 0 };
    let idx: Vec<u8> = (base..base + half_n).collect();
    let half = env.ir.shuffle(src_ty, a, Val::Poison, &idx);
    let ext = env.ir.cast(Cast::Zext, half_ty, half, dst_ty);
    let sh = splat(env, dst_ty, half_n, i64::from(src_lane.bits()));
    let res = env.ir.binop(BinOp::Shl, dst_ty, ext, sh);
    env.write_vec(vd, dst_ty, res);
}

fn clamp_i128(env: &mut LiftEnv, lane: LaneSize, signed: bool, v: Val) -> Val {
    let clamped = clamp_to_i128_val(env, lane, signed, v);
    env.ir.cast(Cast::Trunc, IrType::I128, clamped, IrType::from_lane(lane))
}

pub(super) fn clamp_to_i128_val(env: &mut LiftEnv, lane: LaneSize, signed: bool, v: Val) -> Val {
    let (lo, hi) = lane_bounds_i128(env, lane, signed);
    let lt_lo = env.ir.icmp(Icmp::Slt, IrType::I128, v, lo);
    let gt_hi = env.ir.icmp(Icmp::Sgt, IrType::I128, v, hi);
    let step = env.ir.select(lt_lo, IrType::I128, lo, v);
    env.ir.select(gt_hi, IrType::I128, hi, step)
}

pub(super) fn lane_bounds_i128(env: &mut LiftEnv, lane: LaneSize, signed: bool) -> (Val, Val) {
    let bits = lane.bits();
    if signed {
        let min_i64 = (1u64 << (bits - 1)).wrapping_neg() as i64;
        let max_i64 = ((1u64 << (bits - 1)) - 1) as i64;
        let lo = env.ir.cast(Cast::Sext, IrType::I64, min_i64, IrType::I128);
        let hi = env.ir.cast(Cast::Sext, IrType::I64, max_i64, IrType::I128);
        (lo, hi)
    } else {
        let max_u64 = if bits == 64 { u64::MAX } else { (1u64 << bits) - 1 };
        let hi = env.ir.cast(Cast::Zext, IrType::I64, max_u64 as i64, IrType::I128);
        (Val::Int(0), hi)
    }
}

fn splat(env: &mut LiftEnv, ty: IrType, lanes: u8, val: i64) -> Val {
    let v0 = env.ir.insert_lane(ty, Val::Poison, val, 0);
    env.ir.shuffle(ty, v0, Val::Poison, &vec![0; lanes.into()])
}
