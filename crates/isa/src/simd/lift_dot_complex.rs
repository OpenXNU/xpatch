use super::lift::{write_arranged, write_result, write_scalar_lane};
use super::lift_sat::clamp_to_i128_val;
use super::lift_shift::wider_lane;
use super::{ElemOp, ThreeDiffOp, VecBinOp};
use arm64::{Arrangement, LaneSize, VecReg};
use ir::ops::{BinOp, Cast};
use ir::{IrType, LiftEnv, ScalarTy, Val};

const V16I8: IrType = IrType::Vec(16, ScalarTy::I8);
const V4I32: IrType = IrType::Vec(4, ScalarTy::I32);

pub(super) struct DotComplexRegs {
    pub vd: VecReg,
    pub vn: VecReg,
    pub vm: VecReg,
}

pub(super) struct SqdmulCfg {
    pub arr: Arrangement,
    pub scalar: bool,
    pub round: bool,
    pub acc_sub: Option<bool>,
    pub elem_idx: Option<u8>,
}

pub(super) struct SqdmullCfg {
    pub lane: LaneSize,
    pub high: bool,
    pub scalar: bool,
    pub acc_sub: Option<bool>,
    pub elem_idx: Option<u8>,
}

pub(super) const fn is_dot_complex_bin(op: VecBinOp) -> bool {
    matches!(
        op,
        VecBinOp::Sdot
            | VecBinOp::Udot
            | VecBinOp::Sqdmulh
            | VecBinOp::Sqrdmulh
            | VecBinOp::Sqrdmlah
            | VecBinOp::Sqrdmlsh
            | VecBinOp::Fcadd { .. }
            | VecBinOp::Fcmla { .. }
    )
}

pub(super) fn lift_dot_complex_bin(
    env: &mut LiftEnv,
    op: VecBinOp,
    arr: Arrangement,
    scalar: bool,
    r: DotComplexRegs,
) {
    match op {
        VecBinOp::Sdot | VecBinOp::Udot => {
            lift_dot(env, [op == VecBinOp::Sdot; 2], arr.q, None, r);
        }
        VecBinOp::Sqdmulh | VecBinOp::Sqrdmulh | VecBinOp::Sqrdmlah | VecBinOp::Sqrdmlsh => {
            let cfg = SqdmulCfg {
                arr,
                scalar,
                round: op != VecBinOp::Sqdmulh,
                acc_sub: match op {
                    VecBinOp::Sqrdmlah => Some(false),
                    VecBinOp::Sqrdmlsh => Some(true),
                    _ => None,
                },
                elem_idx: None,
            };
            lift_sqdmulh(env, cfg, r);
        }
        VecBinOp::Fcadd { rot270 } => lift_fcadd(env, arr, rot270, r),
        VecBinOp::Fcmla { rot } => lift_fcmla(env, arr, rot, None, r),
        _ => {}
    }
}

pub(super) fn lift_dot_complex_elem(
    env: &mut LiftEnv,
    op: ElemOp,
    arr: Arrangement,
    scalar: bool,
    index: u8,
    r: DotComplexRegs,
) {
    match op {
        ElemOp::Sdot | ElemOp::Udot => {
            lift_dot(env, [op == ElemOp::Sdot; 2], arr.q, Some(index), r);
        }
        ElemOp::Sqdmulh | ElemOp::Sqrdmulh | ElemOp::Sqrdmlah | ElemOp::Sqrdmlsh => {
            let cfg = SqdmulCfg {
                arr,
                scalar,
                round: op != ElemOp::Sqdmulh,
                acc_sub: match op {
                    ElemOp::Sqrdmlah => Some(false),
                    ElemOp::Sqrdmlsh => Some(true),
                    _ => None,
                },
                elem_idx: Some(index),
            };
            lift_sqdmulh(env, cfg, r);
        }
        ElemOp::Sqdmull { high } | ElemOp::Sqdmlal { high } | ElemOp::Sqdmlsl { high } => {
            let cfg = SqdmullCfg {
                lane: arr.lane,
                high,
                scalar,
                acc_sub: match op {
                    ElemOp::Sqdmlal { .. } => Some(false),
                    ElemOp::Sqdmlsl { .. } => Some(true),
                    _ => None,
                },
                elem_idx: Some(index),
            };
            lift_sqdmull(env, cfg, r);
        }
        ElemOp::Fcmla { rot } => lift_fcmla(env, arr, rot, Some(index), r),
        _ => {}
    }
}

pub(super) fn lift_sqdmull_diff(
    env: &mut LiftEnv,
    op: ThreeDiffOp,
    lane: LaneSize,
    high: bool,
    scalar: bool,
    r: DotComplexRegs,
) {
    let cfg = SqdmullCfg {
        lane,
        high,
        scalar,
        acc_sub: match op {
            ThreeDiffOp::Sqdmlal => Some(false),
            ThreeDiffOp::Sqdmlsl => Some(true),
            _ => None,
        },
        elem_idx: None,
    };
    lift_sqdmull(env, cfg, r);
}

pub(super) fn lift_dot(
    env: &mut LiftEnv,
    signed: [bool; 2],
    q: bool,
    elem_idx: Option<u8>,
    r: DotComplexRegs,
) {
    let n = env.read_vec(r.vn, V16I8);
    let m_raw = env.read_vec(r.vm, V16I8);
    let m = match elem_idx {
        Some(j) => {
            let b = j * 4;
            let idx = [b, b + 1, b + 2, b + 3].repeat(4);
            env.ir.shuffle(V16I8, m_raw, Val::Poison, &idx)
        }
        None => m_raw,
    };
    let acc_v = env.read_vec(r.vd, V4I32);
    let extend = |signed| if signed { Cast::Sext } else { Cast::Zext };
    let v16i16 = IrType::Vec(16, ScalarTy::I16);
    let v4i16 = IrType::Vec(4, ScalarTy::I16);
    let wn = env.ir.cast(extend(signed[0]), V16I8, n, v16i16);
    let wm = env.ir.cast(extend(signed[1]), V16I8, m, v16i16);
    let prod = env.ir.binop(BinOp::Mul, v16i16, wn, wm);
    let mut sum = acc_v;
    for k in 0..4u8 {
        let slice = env.ir.shuffle(v16i16, prod, Val::Poison, &[k, k + 4, k + 8, k + 12]);
        let wide = env.ir.cast(extend(signed[0] || signed[1]), v4i16, slice, V4I32);
        sum = env.ir.binop(BinOp::Add, V4I32, sum, wide);
    }
    write_arranged(env, r.vd, V4I32, sum, q);
}

fn lift_sqdmulh(env: &mut LiftEnv, cfg: SqdmulCfg, r: DotComplexRegs) {
    let full = cfg.arr.as_full();
    let ty = IrType::vec_int(full);
    let ety = ty.lane();
    let bits = cfg.arr.lane.bits();
    let a = env.read_vec(r.vn, ty);
    let b = env.read_vec(r.vm, ty);
    let acc_v = cfg.acc_sub.map(|_| env.read_vec(r.vd, ty));
    let count = if cfg.scalar { 1 } else { cfg.arr.lanes() };
    let mut out = Val::Zero;
    for i in 0..count {
        let la = env.ir.extract_lane(ty, a, i);
        let lb = env.ir.extract_lane(ty, b, cfg.elem_idx.unwrap_or(i));
        let wa = env.ir.cast(Cast::Sext, ety, la, IrType::I128);
        let wb = env.ir.cast(Cast::Sext, ety, lb, IrType::I128);
        let prod = env.ir.binop(BinOp::Mul, IrType::I128, wa, wb);
        let mut total = env.ir.binop(BinOp::Shl, IrType::I128, prod, 1);
        if let (Some(sub), Some(av)) = (cfg.acc_sub, acc_v) {
            let ld = env.ir.extract_lane(ty, av, i);
            let wd = env.ir.cast(Cast::Sext, ety, ld, IrType::I128);
            let scaled = env.ir.binop(BinOp::Shl, IrType::I128, wd, bits);
            total = env.ir.binop(
                if sub { BinOp::Sub } else { BinOp::Add },
                IrType::I128,
                scaled,
                total,
            );
        }
        if cfg.round {
            let rconst = env.ir.binop(BinOp::Shl, IrType::I128, 1, bits - 1);
            total = env.ir.binop(BinOp::Add, IrType::I128, total, rconst);
        }
        let shifted = env.ir.binop(BinOp::Ashr, IrType::I128, total, bits);
        let clamped = clamp_to_i128_val(env, cfg.arr.lane, true, shifted);
        let res = env.ir.cast(Cast::Trunc, IrType::I128, clamped, ety);
        out = env.ir.insert_lane(ty, out, res, i);
    }
    write_result(env, r.vd, ty, out, cfg.arr.q, cfg.scalar);
}

fn lift_sqdmull(env: &mut LiftEnv, cfg: SqdmullCfg, r: DotComplexRegs) {
    let full_src = Arrangement::full(cfg.lane);
    let src_ty = IrType::vec_int(full_src);
    let dst_lane = wider_lane(cfg.lane);
    let dst_ty = IrType::vec_int(Arrangement::full(dst_lane));
    let a = env.read_vec(r.vn, src_ty);
    let b = env.read_vec(r.vm, src_ty);
    let acc_v = cfg.acc_sub.map(|_| env.read_vec(r.vd, dst_ty));
    let half_n = full_src.lanes() / 2;
    let base = if cfg.high && !cfg.scalar { half_n } else { 0 };
    let count = if cfg.scalar { 1 } else { half_n };
    let mut out = Val::Zero;
    for i in 0..count {
        let la = env.ir.extract_lane(src_ty, a, base + i);
        let lb = env.ir.extract_lane(src_ty, b, cfg.elem_idx.unwrap_or(base + i));
        let wa = env.ir.cast(Cast::Sext, src_ty.lane(), la, IrType::I128);
        let wb = env.ir.cast(Cast::Sext, src_ty.lane(), lb, IrType::I128);
        let prod = env.ir.binop(BinOp::Mul, IrType::I128, wa, wb);
        let doubled = env.ir.binop(BinOp::Shl, IrType::I128, prod, 1);
        let mut sat = clamp_to_i128_val(env, dst_lane, true, doubled);
        if let (Some(sub), Some(av)) = (cfg.acc_sub, acc_v) {
            let ld = env.ir.extract_lane(dst_ty, av, i);
            let wd = env.ir.cast(Cast::Sext, dst_ty.lane(), ld, IrType::I128);
            let combined =
                env.ir.binop(if sub { BinOp::Sub } else { BinOp::Add }, IrType::I128, wd, sat);
            sat = clamp_to_i128_val(env, dst_lane, true, combined);
        }
        let res = env.ir.cast(Cast::Trunc, IrType::I128, sat, dst_ty.lane());
        out = env.ir.insert_lane(dst_ty, out, res, i);
    }
    if cfg.scalar {
        let elem = env.ir.extract_lane(dst_ty, out, 0);
        write_scalar_lane(env, r.vd, dst_lane, elem);
    } else {
        env.write_vec(r.vd, dst_ty, out);
    }
}

fn lift_fcadd(env: &mut LiftEnv, arr: Arrangement, rot270: bool, r: DotComplexRegs) {
    let ty = IrType::vec_fp(arr.as_full()).unwrap_or(IrType::V128);
    let elem = ty.lane();
    let a = env.read_vec(r.vn, ty);
    let b = env.read_vec(r.vm, ty);
    let pairs = arr.lanes() / 2;
    let mut out = Val::Zero;
    for k in 0..pairs {
        let (a0, a1) = (env.ir.extract_lane(ty, a, 2 * k), env.ir.extract_lane(ty, a, 2 * k + 1));
        let (b0, b1) = (env.ir.extract_lane(ty, b, 2 * k), env.ir.extract_lane(ty, b, 2 * k + 1));
        let (r0, r1) = if rot270 {
            let nb0 = env.ir.emit_val(format_args!("fneg {elem} {b0}"));
            (env.ir.binop(BinOp::Fadd, elem, a0, b1), env.ir.binop(BinOp::Fadd, elem, a1, nb0))
        } else {
            let nb1 = env.ir.emit_val(format_args!("fneg {elem} {b1}"));
            (env.ir.binop(BinOp::Fadd, elem, a0, nb1), env.ir.binop(BinOp::Fadd, elem, a1, b0))
        };
        out = env.ir.insert_lane(ty, out, r0, 2 * k);
        out = env.ir.insert_lane(ty, out, r1, 2 * k + 1);
    }
    write_arranged(env, r.vd, ty, out, arr.q);
}

fn lift_fcmla(
    env: &mut LiftEnv,
    arr: Arrangement,
    rot: u8,
    elem_idx: Option<u8>,
    r: DotComplexRegs,
) {
    let ty = IrType::vec_fp(arr.as_full()).unwrap_or(IrType::V128);
    let elem = ty.lane();
    let a = env.read_vec(r.vn, ty);
    let b = env.read_vec(r.vm, ty);
    let d = env.read_vec(r.vd, ty);
    let pairs = arr.lanes() / 2;
    let mut out = Val::Zero;
    for k in 0..pairs {
        let j = elem_idx.unwrap_or(k);
        let (d0, d1) = (env.ir.extract_lane(ty, d, 2 * k), env.ir.extract_lane(ty, d, 2 * k + 1));
        let (b0, b1) = (env.ir.extract_lane(ty, b, 2 * j), env.ir.extract_lane(ty, b, 2 * j + 1));
        let (x, y0, y1) = match rot {
            0 => (env.ir.extract_lane(ty, a, 2 * k), b0, b1),
            1 => (
                env.ir.extract_lane(ty, a, 2 * k + 1),
                env.ir.emit_val(format_args!("fneg {elem} {b1}")),
                b0,
            ),
            2 => (
                env.ir.extract_lane(ty, a, 2 * k),
                env.ir.emit_val(format_args!("fneg {elem} {b0}")),
                env.ir.emit_val(format_args!("fneg {elem} {b1}")),
            ),
            _ => (
                env.ir.extract_lane(ty, a, 2 * k + 1),
                b1,
                env.ir.emit_val(format_args!("fneg {elem} {b0}")),
            ),
        };
        let r0 = env.ir.fma(elem, x, y0, d0);
        let r1 = env.ir.fma(elem, x, y1, d1);
        out = env.ir.insert_lane(ty, out, r0, 2 * k);
        out = env.ir.insert_lane(ty, out, r1, 2 * k + 1);
    }
    write_arranged(env, r.vd, ty, out, arr.q);
}
