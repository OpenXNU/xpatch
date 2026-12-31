use super::lift::{write_result, write_scalar_lane};
use super::lift_shift::write_narrow_half;
use super::reciprocal::{emit_frecpe, emit_frecpx, emit_frsqrte, emit_urecpe, emit_ursqrte};
use super::{VecBinOp, VecUnaryOp};
use arm64::{Arrangement, LaneSize, VecReg};
use ir::ops::{BinOp, Cast, Fcmp, Icmp};
use ir::{IrType, LiftEnv, Val};

pub(super) fn lift_fp_step_bin(
    env: &mut LiftEnv,
    op: VecBinOp,
    arr: Arrangement,
    scalar: bool,
    vd: VecReg,
    vn: VecReg,
    vm: VecReg,
) {
    if let VecBinOp::Fmlal { high } | VecBinOp::Fmlsl { high } = op {
        let cfg =
            FmlalCfg { q: arr.q, high, sub: matches!(op, VecBinOp::Fmlsl { .. }), elem_idx: None };
        lift_fmlal(env, cfg, vd, vn, vm);
        return;
    }
    let full = arr.as_full();
    let ty = IrType::vec_fp(full).unwrap_or(IrType::V128);
    let a = env.read_vec(vn, ty);
    let b = env.read_vec(vm, ty);
    let count = if scalar { 1 } else { full.lanes() };
    let mut out = Val::Zero;
    for i in 0..count {
        let x = env.ir.extract_lane(ty, a, i);
        let y = env.ir.extract_lane(ty, b, i);
        let r = match op {
            VecBinOp::Fmulx => emit_fmulx_lane(env, arr.lane, x, y),
            VecBinOp::Frecps => emit_frecps_lane(env, arr.lane, x, y),
            _ => emit_frsqrts_lane(env, arr.lane, x, y),
        };
        out = env.ir.insert_lane(ty, out, r, i);
    }
    write_result(env, vd, ty, out, arr.q, scalar);
}

pub(super) fn emit_fmulx_lane(env: &mut LiftEnv, lane: LaneSize, a: Val, b: Val) -> Val {
    let ty = fp_elem_ty(lane);
    let prod = env.ir.binop(BinOp::Fmul, ty, a, b);
    let is_0_inf = is_zero_times_inf(env, lane, a, b);
    let ity = IrType::from_lane(lane);
    let ab = env.ir.cast(Cast::Bitcast, ty, a, ity);
    let bb = env.ir.cast(Cast::Bitcast, ty, b, ity);
    let xab = env.ir.binop(BinOp::Xor, ity, ab, bb);
    let sign = env.ir.binop(BinOp::And, ity, xab, fp_sign_bit(lane));
    let two_bits = fp_lit_bits(lane, 2.0);
    let two_s = env.ir.binop(BinOp::Or, ity, sign, two_bits);
    let signed_two = env.ir.cast(Cast::Bitcast, ity, two_s, ty);
    env.ir.select(is_0_inf, ty, signed_two, prod)
}

fn emit_frecps_lane(env: &mut LiftEnv, lane: LaneSize, a: Val, b: Val) -> Val {
    let ty = fp_elem_ty(lane);
    let na = env.ir.emit_val(format_args!("fneg {ty} {a}"));
    let two = fp_lit(env, lane, 2.0);
    let fma = env.ir.fma(ty, na, b, two);
    let is_0_inf = is_zero_times_inf(env, lane, a, b);
    env.ir.select(is_0_inf, ty, two, fma)
}

fn emit_frsqrts_lane(env: &mut LiftEnv, lane: LaneSize, a: Val, b: Val) -> Val {
    let ty = fp_elem_ty(lane);
    let (two, half, one_half, three) = (
        fp_lit(env, lane, 2.0),
        fp_lit(env, lane, 0.5),
        fp_lit(env, lane, 1.5),
        fp_lit(env, lane, 3.0),
    );
    let (abs_a, abs_b) = (fp_abs_val(env, lane, a), fp_abs_val(env, lane, b));
    let big_a = env.ir.fcmp(Fcmp::Oge, ty, abs_a, two);
    let big_b = env.ir.fcmp(Fcmp::Oge, ty, abs_b, two);
    let either_big = env.ir.binop(BinOp::Or, IrType::I1, big_a, big_b);
    let ha = env.ir.binop(BinOp::Fmul, ty, a, half);
    let hb = env.ir.binop(BinOp::Fmul, ty, b, half);
    let sa = env.ir.select(big_a, ty, ha, a);
    let hb_sel = env.ir.select(big_b, ty, hb, b);
    let sb = env.ir.select(big_a, ty, b, hb_sel);
    let nsa = env.ir.emit_val(format_args!("fneg {ty} {sa}"));
    let c = env.ir.select(either_big, ty, one_half, three);
    let fma = env.ir.fma(ty, nsa, sb, c);
    let scaled = env.ir.binop(BinOp::Fmul, ty, fma, half);
    let res = env.ir.select(either_big, ty, fma, scaled);
    let is_0_inf = is_zero_times_inf(env, lane, a, b);
    env.ir.select(is_0_inf, ty, one_half, res)
}

fn fp_abs_val(env: &mut LiftEnv, lane: LaneSize, v: Val) -> Val {
    let ty = fp_elem_ty(lane);
    let ity = IrType::from_lane(lane);
    let bits = env.ir.cast(Cast::Bitcast, ty, v, ity);
    let clr = env.ir.binop(BinOp::And, ity, bits, !fp_sign_bit(lane));
    env.ir.cast(Cast::Bitcast, ity, clr, ty)
}

fn is_zero_times_inf(env: &mut LiftEnv, lane: LaneSize, a: Val, b: Val) -> Val {
    let ty = fp_elem_ty(lane);
    let ity = IrType::from_lane(lane);
    let inf_bits = fp_inf_bits(lane);
    let abs_mask = !fp_sign_bit(lane);
    let ab = env.ir.cast(Cast::Bitcast, ty, a, ity);
    let bb = env.ir.cast(Cast::Bitcast, ty, b, ity);
    let aa = env.ir.binop(BinOp::And, ity, ab, abs_mask);
    let ba = env.ir.binop(BinOp::And, ity, bb, abs_mask);
    let a0 = env.ir.icmp(Icmp::Eq, ity, aa, 0);
    let b0 = env.ir.icmp(Icmp::Eq, ity, ba, 0);
    let ainf = env.ir.icmp(Icmp::Eq, ity, aa, inf_bits);
    let binf = env.ir.icmp(Icmp::Eq, ity, ba, inf_bits);
    let c1 = env.ir.binop(BinOp::And, IrType::I1, a0, binf);
    let c2 = env.ir.binop(BinOp::And, IrType::I1, ainf, b0);
    env.ir.binop(BinOp::Or, IrType::I1, c1, c2)
}

pub(super) struct FmlalCfg {
    pub q: bool,
    pub high: bool,
    pub sub: bool,
    pub elem_idx: Option<u8>,
}

pub(super) fn lift_fmlal(env: &mut LiftEnv, cfg: FmlalCfg, vd: VecReg, vn: VecReg, vm: VecReg) {
    let hty = IrType::vec_fp(Arrangement::full(LaneSize::H16)).unwrap_or(IrType::V128);
    let sty = IrType::vec_fp(Arrangement::full(LaneSize::S32)).unwrap_or(IrType::V128);
    let a = env.read_vec(vn, hty);
    let b = env.read_vec(vm, hty);
    let acc = env.read_vec(vd, sty);
    let lanes = if cfg.q { 4 } else { 2 };
    let base = if cfg.high { lanes } else { 0 };
    let mut out = Val::Zero;
    for i in 0..lanes {
        let ha = env.ir.extract_lane(hty, a, base + i);
        let hb = env.ir.extract_lane(hty, b, cfg.elem_idx.unwrap_or(base + i));
        let mut fa = env.ir.cast(Cast::FpExt, IrType::F16, ha, IrType::F32);
        if cfg.sub {
            fa = env.ir.emit_val(format_args!("fneg float {fa}"));
        }
        let fb = env.ir.cast(Cast::FpExt, IrType::F16, hb, IrType::F32);
        let fc = env.ir.extract_lane(sty, acc, i);
        let r = env.ir.fma(IrType::F32, fa, fb, fc);
        out = env.ir.insert_lane(sty, out, r, i);
    }
    write_result(env, vd, sty, out, cfg.q, false);
}

pub(super) fn lift_fp_estimate_unary(
    env: &mut LiftEnv,
    op: VecUnaryOp,
    arr: Arrangement,
    scalar: bool,
    vd: VecReg,
    vn: VecReg,
) {
    let full = arr.as_full();
    let count = if scalar { 1 } else { full.lanes() };
    if matches!(op, VecUnaryOp::Urecpe | VecUnaryOp::Ursqrte) {
        let ity = IrType::vec_int(full);
        let a = env.read_vec(vn, ity);
        let mut out = Val::Zero;
        for i in 0..count {
            let x = env.ir.extract_lane(ity, a, i);
            let r =
                if op == VecUnaryOp::Urecpe { emit_urecpe(env, x) } else { emit_ursqrte(env, x) };
            out = env.ir.insert_lane(ity, out, r, i);
        }
        write_result(env, vd, ity, out, arr.q, scalar);
        return;
    }
    let fty = IrType::vec_fp(full).unwrap_or(IrType::V128);
    let a = env.read_vec(vn, fty);
    let mut out = Val::Zero;
    for i in 0..count {
        let x = env.ir.extract_lane(fty, a, i);
        let r = match op {
            VecUnaryOp::Frint32z => emit_frint_bound(env, arr.lane, "trunc", 2_147_483_648.0, x),
            VecUnaryOp::Frint32x => emit_frint_bound(env, arr.lane, "rint", 2_147_483_648.0, x),
            VecUnaryOp::Frint64z => {
                emit_frint_bound(env, arr.lane, "trunc", 9_223_372_036_854_775_808.0, x)
            }
            VecUnaryOp::Frint64x => {
                emit_frint_bound(env, arr.lane, "rint", 9_223_372_036_854_775_808.0, x)
            }
            VecUnaryOp::Frecpx => emit_frecpx(env, arr.lane, x),
            VecUnaryOp::Frecpe => emit_frecpe(env, arr.lane, x),
            _ => emit_frsqrte(env, arr.lane, x),
        };
        out = env.ir.insert_lane(fty, out, r, i);
    }
    write_result(env, vd, fty, out, arr.q, scalar);
}

fn emit_frint_bound(env: &mut LiftEnv, lane: LaneSize, rfn: &str, bound: f64, x: Val) -> Val {
    let ty = fp_elem_ty(lane);
    let rounded = env.ir.fp_unary(rfn, ty, x);
    let lo = fp_lit(env, lane, -bound);
    let hi = fp_lit(env, lane, bound);
    let ge = env.ir.fcmp(Fcmp::Oge, ty, rounded, lo);
    let lt = env.ir.fcmp(Fcmp::Olt, ty, rounded, hi);
    let ok = env.ir.binop(BinOp::And, IrType::I1, ge, lt);
    env.ir.select(ok, ty, rounded, lo)
}

pub(super) fn lift_fcvtn(
    env: &mut LiftEnv,
    dst_lane: LaneSize,
    high: bool,
    round_odd: bool,
    scalar: bool,
    vd: VecReg,
    vn: VecReg,
) {
    if round_odd {
        let src_ty = IrType::vec_fp(Arrangement::full(LaneSize::D64)).unwrap_or(IrType::V128);
        let half_ty =
            IrType::vec_fp(Arrangement { lane: LaneSize::S32, q: false }).unwrap_or(IrType::V128);
        let src = env.read_vec(vn, src_ty);
        let count = if scalar { 1 } else { 2 };
        let mut narrow = Val::Zero;
        for i in 0..count {
            let x = env.ir.extract_lane(src_ty, src, i);
            let r = emit_fcvtxn_lane(env, x);
            narrow = env.ir.insert_lane(half_ty, narrow, r, i);
        }
        if scalar {
            let elem = env.ir.extract_lane(half_ty, narrow, 0);
            let bits = env.ir.cast(Cast::Bitcast, IrType::F32, elem, IrType::I32);
            write_scalar_lane(env, vd, LaneSize::S32, bits);
        } else {
            let half = env.ir.cast(Cast::Bitcast, half_ty, narrow, IrType::I64);
            write_narrow_half(env, vd, half, high);
        }
        return;
    }
    let src_lane = if dst_lane == LaneSize::H16 { LaneSize::S32 } else { LaneSize::D64 };
    let src_ty = IrType::vec_fp(Arrangement::full(src_lane)).unwrap_or(IrType::V128);
    let half_ty = IrType::vec_fp(Arrangement { lane: dst_lane, q: false }).unwrap_or(IrType::V128);
    let src = env.read_vec(vn, src_ty);
    let narrow = env.ir.cast(Cast::FpTrunc, src_ty, src, half_ty);
    let half = env.ir.cast(Cast::Bitcast, half_ty, narrow, IrType::I64);
    write_narrow_half(env, vd, half, high);
}

fn emit_fcvtxn_lane(env: &mut LiftEnv, d: Val) -> Val {
    let d = env.ir.flush_subnormal(IrType::F64, d);
    let f = env.ir.cast(Cast::FpTrunc, IrType::F64, d, IrType::F32);
    let is_nan = env.ir.fcmp(Fcmp::Uno, IrType::F64, d, d);
    let d_raw = env.ir.cast(Cast::Bitcast, IrType::F64, d, IrType::I64);
    let d_abs_bits = env.ir.binop(BinOp::And, IrType::I64, d_raw, i64::MAX);
    let is_inf = env.ir.icmp(Icmp::Eq, IrType::I64, d_abs_bits, 0x7ff0_0000_0000_0000_i64);
    let special = env.ir.binop(BinOp::Or, IrType::I1, is_nan, is_inf);
    let f_bits = env.ir.cast(Cast::Bitcast, IrType::F32, f, IrType::I32);
    let is_odd = env.ir.cast(Cast::Trunc, IrType::I32, f_bits, IrType::I1);
    let back = env.ir.cast(Cast::FpExt, IrType::F32, f, IrType::F64);
    let exact = env.ir.fcmp(Fcmp::Oeq, IrType::F64, back, d);
    let odd_or_exact = env.ir.binop(BinOp::Or, IrType::I1, is_odd, exact);
    let keep = env.ir.binop(BinOp::Or, IrType::I1, special, odd_or_exact);
    let back_raw = env.ir.cast(Cast::Bitcast, IrType::F64, back, IrType::I64);
    let back_abs_bits = env.ir.binop(BinOp::And, IrType::I64, back_raw, i64::MAX);
    let back_abs = env.ir.cast(Cast::Bitcast, IrType::I64, back_abs_bits, IrType::F64);
    let d_abs = env.ir.cast(Cast::Bitcast, IrType::I64, d_abs_bits, IrType::F64);
    let rounded_up = env.ir.fcmp(Fcmp::Ogt, IrType::F64, back_abs, d_abs);
    let down = env.ir.binop(BinOp::Sub, IrType::I32, f_bits, 1);
    let up = env.ir.binop(BinOp::Add, IrType::I32, f_bits, 1);
    let adj_bits = env.ir.select(rounded_up, IrType::I32, down, up);
    let adj = env.ir.cast(Cast::Bitcast, IrType::I32, adj_bits, IrType::F32);
    let rounded = env.ir.select(keep, IrType::F32, f, adj);
    env.ir.flush_subnormal(IrType::F32, rounded)
}

pub(super) fn lift_fcvtl(
    env: &mut LiftEnv,
    src_lane: LaneSize,
    high: bool,
    vd: VecReg,
    vn: VecReg,
) {
    let dst_lane = if src_lane == LaneSize::H16 { LaneSize::S32 } else { LaneSize::D64 };
    let full = Arrangement::full(src_lane);
    let src_ty = IrType::vec_fp(full).unwrap_or(IrType::V128);
    let half_n = full.lanes() / 2;
    let half_ty = IrType::vec_fp(Arrangement { lane: src_lane, q: false }).unwrap_or(IrType::V128);
    let dst_ty = IrType::vec_fp(Arrangement::full(dst_lane)).unwrap_or(IrType::V128);
    let a = env.read_vec(vn, src_ty);
    let base = if high { half_n } else { 0 };
    let idx: Vec<u8> = (base..base + half_n).collect();
    let half = env.ir.shuffle(src_ty, a, Val::Poison, &idx);
    let res = env.ir.cast(Cast::FpExt, half_ty, half, dst_ty);
    env.write_vec(vd, dst_ty, res);
}

pub(super) fn fp_elem_ty(lane: LaneSize) -> IrType {
    match lane {
        LaneSize::H16 => IrType::F16,
        LaneSize::S32 => IrType::F32,
        _ => IrType::F64,
    }
}

fn fp_sign_bit(lane: LaneSize) -> i64 {
    match lane {
        LaneSize::H16 => 0x8000,
        LaneSize::S32 => 0x8000_0000_u32 as i64,
        _ => i64::MIN,
    }
}

fn fp_inf_bits(lane: LaneSize) -> i64 {
    match lane {
        LaneSize::H16 => 0x7c00,
        LaneSize::S32 => 0x7f80_0000,
        _ => 0x7ff0_0000_0000_0000,
    }
}

fn fp_lit_bits(lane: LaneSize, v: f64) -> i64 {
    match lane {
        LaneSize::H16 => match v as i32 {
            2 => 0x4000,
            _ => 0,
        },
        LaneSize::S32 => i64::from((v as f32).to_bits()),
        _ => v.to_bits() as i64,
    }
}

pub(super) fn fp_lit(env: &mut LiftEnv, lane: LaneSize, v: f64) -> Val {
    let f32_bits = i64::from((v as f32).to_bits());
    match lane {
        LaneSize::H16 => {
            let f = env.ir.cast(Cast::Bitcast, IrType::I32, f32_bits, IrType::F32);
            env.ir.cast(Cast::FpTrunc, IrType::F32, f, IrType::F16)
        }
        LaneSize::S32 => env.ir.cast(Cast::Bitcast, IrType::I32, f32_bits, IrType::F32),
        _ => env.ir.cast(Cast::Bitcast, IrType::I64, v.to_bits() as i64, IrType::F64),
    }
}
