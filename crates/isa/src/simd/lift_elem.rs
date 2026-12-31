use super::lift::write_result;
use super::lift_dot_complex::{DotComplexRegs, lift_dot_complex_elem};
use super::lift_fp::vec_fma;
use super::lift_fp_estimates::{FmlalCfg, emit_fmulx_lane, lift_fmlal};
use super::lift_shift::wider_lane;
use super::{ElemOp, ThreeDiffOp};
use arm64::{Arrangement, LaneSize, VecReg};
use ir::ops::{BinOp, Cast, Icmp};
use ir::{IrType, LiftEnv, Val};

pub(super) struct ByElemRegs {
    pub vd: VecReg,
    pub vn: VecReg,
    pub vm: VecReg,
}

pub(super) fn lift_by_elem(
    env: &mut LiftEnv,
    op: ElemOp,
    arr: Arrangement,
    scalar: bool,
    index: u8,
    r: ByElemRegs,
) {
    let (vd, vn, vm) = (r.vd, r.vn, r.vm);
    match op {
        ElemOp::Mul | ElemOp::Mla | ElemOp::Mls => {
            let full = arr.as_full();
            let ty = IrType::vec_int(full);
            let a = env.read_vec(vn, ty);
            let m = env.read_vec(vm, ty);
            let b = env.ir.shuffle(ty, m, Val::Poison, &vec![index; full.lanes().into()]);
            let prod = env.ir.binop(BinOp::Mul, ty, a, b);
            let res = match op {
                ElemOp::Mul => prod,
                ElemOp::Mla => {
                    let acc = env.read_vec(vd, ty);
                    env.ir.binop(BinOp::Add, ty, acc, prod)
                }
                _ => {
                    let acc = env.read_vec(vd, ty);
                    env.ir.binop(BinOp::Sub, ty, acc, prod)
                }
            };
            write_result(env, vd, ty, res, arr.q, scalar);
        }
        ElemOp::Fmul | ElemOp::Fmulx | ElemOp::Fmla | ElemOp::Fmls => {
            lift_by_elem_fp(env, op, arr, scalar, index, r);
        }
        ElemOp::Fmlal { high } | ElemOp::Fmlsl { high } => {
            let cfg = FmlalCfg {
                q: arr.q,
                high,
                sub: matches!(op, ElemOp::Fmlsl { .. }),
                elem_idx: Some(index),
            };
            lift_fmlal(env, cfg, vd, vn, vm);
        }
        ElemOp::Smull { .. }
        | ElemOp::Umull { .. }
        | ElemOp::Smlal { .. }
        | ElemOp::Umlal { .. }
        | ElemOp::Smlsl { .. }
        | ElemOp::Umlsl { .. } => {
            lift_wide_by_elem(env, op, arr, index, vd, vn, vm);
        }
        _ => lift_dot_complex_elem(env, op, arr, scalar, index, DotComplexRegs { vd, vn, vm }),
    }
}

fn lift_by_elem_fp(
    env: &mut LiftEnv,
    op: ElemOp,
    arr: Arrangement,
    scalar: bool,
    index: u8,
    r: ByElemRegs,
) {
    let full = arr.as_full();
    let ty = IrType::vec_fp(full).unwrap_or(IrType::V128);
    let a = env.read_vec(r.vn, ty);
    let m = env.read_vec(r.vm, ty);
    let b = env.ir.shuffle(ty, m, Val::Poison, &vec![index; full.lanes().into()]);
    let res = match op {
        ElemOp::Fmul => env.ir.binop(BinOp::Fmul, ty, a, b),
        ElemOp::Fmulx => {
            let mut out = Val::Zero;
            let count = if scalar { 1 } else { full.lanes() };
            for i in 0..count {
                let x = env.ir.extract_lane(ty, a, i);
                let y = env.ir.extract_lane(ty, b, i);
                let val = emit_fmulx_lane(env, arr.lane, x, y);
                out = env.ir.insert_lane(ty, out, val, i);
            }
            out
        }
        ElemOp::Fmla => {
            let acc = env.read_vec(r.vd, ty);
            vec_fma(env, arr, ty, false, a, b, acc)
        }
        _ => {
            let acc = env.read_vec(r.vd, ty);
            vec_fma(env, arr, ty, true, a, b, acc)
        }
    };
    write_result(env, r.vd, ty, res, arr.q, scalar);
}

fn lift_wide_by_elem(
    env: &mut LiftEnv,
    op: ElemOp,
    arr: Arrangement,
    index: u8,
    vd: VecReg,
    vn: VecReg,
    vm: VecReg,
) {
    let high = arr.q;
    let full_src = Arrangement::full(arr.lane);
    let src_ty = IrType::vec_int(full_src);
    let half_n = full_src.lanes() / 2;
    let half_ty = IrType::vec_int(Arrangement { lane: arr.lane, q: false });
    let dst_ty = IrType::vec_int(Arrangement::full(wider_lane(arr.lane)));
    let signed = matches!(op, ElemOp::Smull { .. } | ElemOp::Smlal { .. } | ElemOp::Smlsl { .. });
    let ext = if signed { Cast::Sext } else { Cast::Zext };
    let a = env.read_vec(vn, src_ty);
    let base = if high { half_n } else { 0 };
    let lanes: Vec<u8> = (base..base + half_n).collect();
    let a_half = env.ir.shuffle(src_ty, a, Val::Poison, &lanes);
    let a_wide = env.ir.cast(ext, half_ty, a_half, dst_ty);
    let m = env.read_vec(vm, src_ty);
    let elem = env.ir.extract_lane(src_ty, m, index);
    let elem_wide = env.ir.cast(ext, src_ty.lane(), elem, dst_ty.lane());
    let b0 = env.ir.insert_lane(dst_ty, Val::Poison, elem_wide, 0);
    let b_wide = env.ir.shuffle(dst_ty, b0, Val::Poison, &vec![0; half_n.into()]);
    let prod = env.ir.binop(BinOp::Mul, dst_ty, a_wide, b_wide);
    let res = match op {
        ElemOp::Smull { .. } | ElemOp::Umull { .. } => prod,
        ElemOp::Smlal { .. } | ElemOp::Umlal { .. } => {
            let acc = env.read_vec(vd, dst_ty);
            env.ir.binop(BinOp::Add, dst_ty, acc, prod)
        }
        _ => {
            let acc = env.read_vec(vd, dst_ty);
            env.ir.binop(BinOp::Sub, dst_ty, acc, prod)
        }
    };
    env.write_vec(vd, dst_ty, res);
}

pub(super) fn lift_three_diff(
    env: &mut LiftEnv,
    op: ThreeDiffOp,
    lane: LaneSize,
    high: bool,
    vd: VecReg,
    vn: VecReg,
    vm: VecReg,
) {
    if matches!(
        op,
        ThreeDiffOp::Addhn | ThreeDiffOp::Raddhn | ThreeDiffOp::Subhn | ThreeDiffOp::Rsubhn
    ) {
        lift_high_narrow(env, op, lane, high, vd, vn, vm);
        return;
    }
    let full_src = Arrangement::full(lane);
    let src_ty = IrType::vec_int(full_src);
    let half_n = full_src.lanes() / 2;
    let half_ty = IrType::vec_int(Arrangement { lane, q: false });
    let dst_ty = IrType::vec_int(Arrangement::full(wider_lane(lane)));
    let ext = if is_signed_three_diff(op) { Cast::Sext } else { Cast::Zext };
    let base = if high { half_n } else { 0 };
    let idx: Vec<u8> = (base..base + half_n).collect();
    let m_raw = env.read_vec(vm, src_ty);
    let m_half = env.ir.shuffle(src_ty, m_raw, Val::Poison, &idx);
    let b = env.ir.cast(ext, half_ty, m_half, dst_ty);
    let a = if matches!(
        op,
        ThreeDiffOp::Saddw | ThreeDiffOp::Uaddw | ThreeDiffOp::Ssubw | ThreeDiffOp::Usubw
    ) {
        env.read_vec(vn, dst_ty)
    } else {
        let n_raw = env.read_vec(vn, src_ty);
        let n_half = env.ir.shuffle(src_ty, n_raw, Val::Poison, &idx);
        env.ir.cast(ext, half_ty, n_half, dst_ty)
    };
    let out = apply_three_diff(env, op, dst_ty, half_n, vd, a, b);
    env.write_vec(vd, dst_ty, out);
}

fn is_signed_three_diff(op: ThreeDiffOp) -> bool {
    matches!(
        op,
        ThreeDiffOp::Saddl
            | ThreeDiffOp::Saddw
            | ThreeDiffOp::Ssubl
            | ThreeDiffOp::Ssubw
            | ThreeDiffOp::Sabdl
            | ThreeDiffOp::Sabal
            | ThreeDiffOp::Smull
            | ThreeDiffOp::Smlal
            | ThreeDiffOp::Smlsl
    )
}

fn apply_three_diff(
    env: &mut LiftEnv,
    op: ThreeDiffOp,
    dst_ty: IrType,
    half_n: u8,
    vd: VecReg,
    a: Val,
    b: Val,
) -> Val {
    match op {
        ThreeDiffOp::Saddl | ThreeDiffOp::Uaddl | ThreeDiffOp::Saddw | ThreeDiffOp::Uaddw => {
            env.ir.binop(BinOp::Add, dst_ty, a, b)
        }
        ThreeDiffOp::Ssubl | ThreeDiffOp::Usubl | ThreeDiffOp::Ssubw | ThreeDiffOp::Usubw => {
            env.ir.binop(BinOp::Sub, dst_ty, a, b)
        }
        ThreeDiffOp::Sabdl | ThreeDiffOp::Uabdl | ThreeDiffOp::Sabal | ThreeDiffOp::Uabal => {
            let diff = env.ir.binop(BinOp::Sub, dst_ty, a, b);
            let neg = env.ir.binop(BinOp::Sub, dst_ty, Val::Zero, diff);
            let is_neg = env.ir.icmp(Icmp::Slt, dst_ty, diff, Val::Zero);
            let abs = env.ir.emit_val(format_args!(
                "select <{half_n} x i1> {is_neg}, {dst_ty} {neg}, {dst_ty} {diff}"
            ));
            if matches!(op, ThreeDiffOp::Sabal | ThreeDiffOp::Uabal) {
                let acc = env.read_vec(vd, dst_ty);
                env.ir.binop(BinOp::Add, dst_ty, acc, abs)
            } else {
                abs
            }
        }
        ThreeDiffOp::Smull | ThreeDiffOp::Umull => env.ir.binop(BinOp::Mul, dst_ty, a, b),
        ThreeDiffOp::Smlal | ThreeDiffOp::Umlal => {
            let prod = env.ir.binop(BinOp::Mul, dst_ty, a, b);
            let acc = env.read_vec(vd, dst_ty);
            env.ir.binop(BinOp::Add, dst_ty, acc, prod)
        }
        _ => {
            let prod = env.ir.binop(BinOp::Mul, dst_ty, a, b);
            let acc = env.read_vec(vd, dst_ty);
            env.ir.binop(BinOp::Sub, dst_ty, acc, prod)
        }
    }
}

fn lift_high_narrow(
    env: &mut LiftEnv,
    op: ThreeDiffOp,
    dst_lane: LaneSize,
    high: bool,
    vd: VecReg,
    vn: VecReg,
    vm: VecReg,
) {
    let src_arr = Arrangement::full(wider_lane(dst_lane));
    let src_ty = IrType::vec_int(src_arr);
    let half_ty = IrType::vec_int(Arrangement { lane: dst_lane, q: false });
    let a = env.read_vec(vn, src_ty);
    let b = env.read_vec(vm, src_ty);
    let is_sub = matches!(op, ThreeDiffOp::Subhn | ThreeDiffOp::Rsubhn);
    let mut res = env.ir.binop(if is_sub { BinOp::Sub } else { BinOp::Add }, src_ty, a, b);
    let shift = dst_lane.bits();
    if matches!(op, ThreeDiffOp::Raddhn | ThreeDiffOp::Rsubhn) {
        let r0 = env.ir.insert_lane(src_ty, Val::Poison, 1i64 << (shift - 1), 0);
        let rv = env.ir.shuffle(src_ty, r0, Val::Poison, &vec![0; src_arr.lanes().into()]);
        res = env.ir.binop(BinOp::Add, src_ty, res, rv);
    }
    let s0 = env.ir.insert_lane(src_ty, Val::Poison, i64::from(shift), 0);
    let sh = env.ir.shuffle(src_ty, s0, Val::Poison, &vec![0; src_arr.lanes().into()]);
    let top = env.ir.binop(BinOp::Lshr, src_ty, res, sh);
    let narrow = env.ir.cast(Cast::Trunc, src_ty, top, half_ty);
    let half = env.ir.cast(Cast::Bitcast, half_ty, narrow, IrType::I64);
    if high {
        let old = env.read_vec(vd, IrType::V128);
        let out = env.ir.insert_lane(IrType::V128, old, half, 1);
        env.write_vec(vd, IrType::V128, out);
    } else {
        env.write_vec_low(vd, half);
    }
}
