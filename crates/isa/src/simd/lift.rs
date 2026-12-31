use super::lift_crypto::lift_crypto;
use super::lift_dot_complex::{
    DotComplexRegs, is_dot_complex_bin, lift_dot_complex_bin, lift_sqdmull_diff,
};
use super::lift_elem::{ByElemRegs, lift_by_elem, lift_three_diff};
use super::lift_fp::{is_fp_bin, lift_fp_bin};
use super::lift_fp_estimates::{lift_fcvtl, lift_fcvtn, lift_fp_step_bin};
use super::lift_perm::{
    lift_dup_elem, lift_dup_gp, lift_dup_scalar, lift_ext, lift_ins_elem, lift_ins_gp,
    lift_mod_imm, lift_perm, lift_smov, lift_tbl, lift_umov,
};
use super::lift_sat::{lift_narrow_int, lift_sat_or_halving_bin, lift_widen_shll};
use super::lift_sat_shift::lift_reg_shift_ext;
use super::lift_shift::{lift_shift_imm, lift_vshl};
use super::lift_unary::{lift_across, lift_unary};
use super::{NarrowOp, SimdOp, ThreeDiffOp, VecBinOp, WidenOp};
use arm64::{Arrangement, LaneSize, VecReg};
use ir::ops::{BinOp, Cast, Icmp};
use ir::{IrType, LiftEnv, LiftError, Val};

pub fn lift(insn: SimdOp, env: &mut LiftEnv) -> Result<(), LiftError> {
    match insn {
        SimdOp::ModImm { op, q, vd, value } => lift_mod_imm(env, op, q, vd, value),
        SimdOp::Bin { op, arr, scalar, vd, vn, vm } => lift_bin(env, op, arr, scalar, vd, vn, vm),
        SimdOp::Unary { op, arr, scalar, vd, vn } => lift_unary(env, op, arr, scalar, vd, vn),
        SimdOp::Shift(s) => {
            if !s.rounding && !s.saturating && !s.scalar {
                lift_vshl(env, s.signed, s.arr, s.vd, s.vn, s.vm);
            } else {
                lift_reg_shift_ext(env, s);
            }
        }
        SimdOp::ShiftImm { op, arr, scalar, shift, vd, vn } => {
            lift_shift_imm(env, op, arr, scalar, shift, vd, vn)
        }
        SimdOp::Across { op, arr, pair, vd, vn } => lift_across(env, op, arr, pair, vd, vn),
        SimdOp::ByElem { op, arr, scalar, index, vd, vn, vm } => {
            lift_by_elem(env, op, arr, scalar, index, ByElemRegs { vd, vn, vm })
        }
        SimdOp::ThreeDiff { op, lane, high, scalar, vd, vn, vm } => {
            if is_sqdmull(op) {
                lift_sqdmull_diff(env, op, lane, high, scalar, DotComplexRegs { vd, vn, vm });
            } else {
                lift_three_diff(env, op, lane, high, vd, vn, vm);
            }
        }
        SimdOp::DupGp { arr, vd, rn } => lift_dup_gp(env, arr, vd, rn),
        SimdOp::DupElem { arr, src_idx, vd, vn } => lift_dup_elem(env, arr, src_idx, vd, vn),
        SimdOp::DupScalar { lane, src_idx, vd, vn } => lift_dup_scalar(env, lane, src_idx, vd, vn),
        SimdOp::Umov { lane, src_idx, rd, vn } => lift_umov(env, lane, src_idx, rd, vn),
        SimdOp::Smov { lane, dst_w, src_idx, rd, vn } => {
            lift_smov(env, lane, dst_w, src_idx, rd, vn)
        }
        SimdOp::InsGp { lane, dst_idx, vd, rn } => lift_ins_gp(env, lane, dst_idx, vd, rn),
        SimdOp::InsElem { lane, dst_idx, src_idx, vd, vn } => {
            lift_ins_elem(env, lane, dst_idx, src_idx, vd, vn)
        }
        SimdOp::Perm { op, arr, vd, vn, vm } => lift_perm(env, op, arr, vd, vn, vm),
        SimdOp::Ext { q, imm4, vd, vn, vm } => lift_ext(env, q, imm4, vd, vn, vm),
        SimdOp::Tbl { q, tbx, len, vd, vn, vm } => lift_tbl(env, q, tbx, len, vd, vn, vm),
        SimdOp::Narrow { op, dst_lane, high, scalar, vd, vn } => match op {
            NarrowOp::Fcvtn | NarrowOp::Fcvtxn => {
                lift_fcvtn(env, dst_lane, high, op == NarrowOp::Fcvtxn, scalar, vd, vn);
            }
            _ => lift_narrow_int(env, op, dst_lane, high, scalar, vd, vn),
        },
        SimdOp::Widen { op, src_lane, high, vd, vn } => match op {
            WidenOp::Shll => lift_widen_shll(env, op, src_lane, high, vd, vn),
            WidenOp::Fcvtl => lift_fcvtl(env, src_lane, high, vd, vn),
        },
        SimdOp::Mixed { op, index, vd, vn, vm } => {
            super::bf16_i8mm::lift(env, op, index, DotComplexRegs { vd, vn, vm })
        }
        SimdOp::Crypto { op, vd, vn, vm, va, imm } => lift_crypto(env, op, vd, vn, vm, va, imm),
    }
    Ok(())
}

const fn is_sqdmull(op: ThreeDiffOp) -> bool {
    matches!(op, ThreeDiffOp::Sqdmull | ThreeDiffOp::Sqdmlal | ThreeDiffOp::Sqdmlsl)
}

fn lift_bin(
    env: &mut LiftEnv,
    op: VecBinOp,
    arr: Arrangement,
    scalar: bool,
    vd: VecReg,
    vn: VecReg,
    vm: VecReg,
) {
    if matches!(op, VecBinOp::Bsl | VecBinOp::Bit | VecBinOp::Bif) {
        lift_bit_select(env, op, arr.q, vd, vn, vm);
    } else if is_dot_complex_bin(op) {
        lift_dot_complex_bin(env, op, arr, scalar, DotComplexRegs { vd, vn, vm });
    } else if is_sat_or_halving_bin(op) {
        lift_sat_or_halving_bin(env, op, arr, scalar, vd, vn, vm);
    } else if is_fp_step_bin(op) {
        lift_fp_step_bin(env, op, arr, scalar, vd, vn, vm);
    } else if is_fp_bin(op) {
        lift_fp_bin(env, op, arr, scalar, vd, vn, vm);
    } else {
        lift_int_bin(env, op, arr, scalar, vd, vn, vm);
    }
}

fn lift_int_bin(
    env: &mut LiftEnv,
    op: VecBinOp,
    arr: Arrangement,
    scalar: bool,
    vd: VecReg,
    vn: VecReg,
    vm: VecReg,
) {
    let ty = IrType::vec_int(arr.as_full());
    let a = env.read_vec(vn, ty);
    let b = env.read_vec(vm, ty);
    let res = match op {
        VecBinOp::Add => env.ir.binop(BinOp::Add, ty, a, b),
        VecBinOp::Sub => env.ir.binop(BinOp::Sub, ty, a, b),
        VecBinOp::Mul => env.ir.binop(BinOp::Mul, ty, a, b),
        VecBinOp::Mla | VecBinOp::Mls => {
            let acc = env.read_vec(vd, ty);
            let prod = env.ir.binop(BinOp::Mul, ty, a, b);
            env.ir.binop(if op == VecBinOp::Mla { BinOp::Add } else { BinOp::Sub }, ty, acc, prod)
        }
        VecBinOp::And => env.ir.binop(BinOp::And, ty, a, b),
        VecBinOp::Bic => {
            let nb = env.ir.not(ty, b);
            env.ir.binop(BinOp::And, ty, a, nb)
        }
        VecBinOp::Orr => env.ir.binop(BinOp::Or, ty, a, b),
        VecBinOp::Orn => {
            let nb = env.ir.not(ty, b);
            env.ir.binop(BinOp::Or, ty, a, nb)
        }
        VecBinOp::Eor => env.ir.binop(BinOp::Xor, ty, a, b),
        VecBinOp::Smax => vec_minmax(env, ty, Icmp::Sgt, a, b),
        VecBinOp::Smin => vec_minmax(env, ty, Icmp::Slt, a, b),
        VecBinOp::Umax => vec_minmax(env, ty, Icmp::Ugt, a, b),
        VecBinOp::Umin => vec_minmax(env, ty, Icmp::Ult, a, b),
        VecBinOp::Addp | VecBinOp::Smaxp | VecBinOp::Sminp | VecBinOp::Umaxp | VecBinOp::Uminp => {
            lift_int_pairwise(env, op, arr, ty, a, b)
        }
        VecBinOp::Cmeq => vec_icmp_mask(env, ty, Icmp::Eq, a, b),
        VecBinOp::Cmgt => vec_icmp_mask(env, ty, Icmp::Sgt, a, b),
        VecBinOp::Cmge => vec_icmp_mask(env, ty, Icmp::Sge, a, b),
        VecBinOp::Cmhi => vec_icmp_mask(env, ty, Icmp::Ugt, a, b),
        VecBinOp::Cmhs => vec_icmp_mask(env, ty, Icmp::Uge, a, b),
        VecBinOp::Cmtst => {
            let and = env.ir.binop(BinOp::And, ty, a, b);
            vec_icmp_mask(env, ty, Icmp::Ne, and, Val::Zero)
        }
        _ => a,
    };
    write_result(env, vd, ty, res, arr.q, scalar);
}

fn lift_bit_select(env: &mut LiftEnv, op: VecBinOp, q: bool, vd: VecReg, vn: VecReg, vm: VecReg) {
    let ty = IrType::V128;
    let d = env.read_vec(vd, ty);
    let n = env.read_vec(vn, ty);
    let m = env.read_vec(vm, ty);
    let (mask, t_val, f_val) = match op {
        VecBinOp::Bsl => (d, n, m),
        VecBinOp::Bit => (m, n, d),
        _ => (m, d, n),
    };
    let nm = env.ir.not(ty, mask);
    let hi = env.ir.binop(BinOp::And, ty, mask, t_val);
    let lo = env.ir.binop(BinOp::And, ty, nm, f_val);
    let res = env.ir.binop(BinOp::Or, ty, hi, lo);
    write_arranged(env, vd, ty, res, q);
}

fn lift_int_pairwise(
    env: &mut LiftEnv,
    op: VecBinOp,
    arr: Arrangement,
    ty: IrType,
    a: Val,
    b: Val,
) -> Val {
    let (even, odd) = pairwise_shuffle(env, arr, ty, a, b);
    match op {
        VecBinOp::Addp => env.ir.binop(BinOp::Add, ty, even, odd),
        VecBinOp::Smaxp => vec_minmax(env, ty, Icmp::Sgt, even, odd),
        VecBinOp::Sminp => vec_minmax(env, ty, Icmp::Slt, even, odd),
        VecBinOp::Umaxp => vec_minmax(env, ty, Icmp::Ugt, even, odd),
        _ => vec_minmax(env, ty, Icmp::Ult, even, odd),
    }
}

pub(super) fn pairwise_shuffle(
    env: &mut LiftEnv,
    arr: Arrangement,
    ty: IrType,
    a: Val,
    b: Val,
) -> (Val, Val) {
    let full_n = arr.as_full().lanes();
    let n = arr.lanes();
    let mut even = Vec::with_capacity(full_n.into());
    let mut odd = Vec::with_capacity(full_n.into());
    for i in (0..n).step_by(2) {
        even.push(i);
        odd.push(i + 1);
    }
    for i in (0..n).step_by(2) {
        even.push(full_n + i);
        odd.push(full_n + i + 1);
    }
    even.resize(full_n.into(), 0);
    odd.resize(full_n.into(), 0);
    (env.ir.shuffle(ty, a, b, &even), env.ir.shuffle(ty, a, b, &odd))
}

fn vec_minmax(env: &mut LiftEnv, ty: IrType, pred: Icmp, a: Val, b: Val) -> Val {
    let cmp = env.ir.icmp(pred, ty, a, b);
    let IrType::Vec(n, _) = ty else { return a };
    env.ir.emit_val(format_args!("select <{n} x i1> {cmp}, {ty} {a}, {ty} {b}"))
}

fn vec_icmp_mask(env: &mut LiftEnv, ty: IrType, pred: Icmp, a: Val, b: impl Into<Val>) -> Val {
    let cmp = env.ir.icmp(pred, ty, a, b);
    let IrType::Vec(n, _) = ty else { return cmp };
    env.ir.emit_val(format_args!("sext <{n} x i1> {cmp} to {ty}"))
}

pub(super) fn write_arranged(env: &mut LiftEnv, vd: VecReg, ty: IrType, val: Val, q: bool) {
    let raw = env.ir.cast(Cast::Bitcast, ty, val, IrType::V128);
    let out = if q { raw } else { env.ir.insert_lane(IrType::V128, raw, 0, 1) };
    env.write_vec(vd, IrType::V128, out);
}

pub(super) fn write_result(
    env: &mut LiftEnv,
    vd: VecReg,
    ty: IrType,
    val: Val,
    q: bool,
    scalar: bool,
) {
    if !scalar {
        write_arranged(env, vd, ty, val, q);
        return;
    }
    let elem = env.ir.extract_lane(ty, val, 0);
    let (lane, bits) = match ty.lane() {
        IrType::I8 => (LaneSize::B8, elem),
        IrType::I16 => (LaneSize::H16, elem),
        IrType::I32 => (LaneSize::S32, elem),
        IrType::I64 => (LaneSize::D64, elem),
        IrType::F16 => (LaneSize::H16, env.ir.cast(Cast::Bitcast, IrType::F16, elem, IrType::I16)),
        IrType::F32 => (LaneSize::S32, env.ir.cast(Cast::Bitcast, IrType::F32, elem, IrType::I32)),
        _ => (LaneSize::D64, env.ir.cast(Cast::Bitcast, IrType::F64, elem, IrType::I64)),
    };
    write_scalar_lane(env, vd, lane, bits);
}

pub(super) fn write_scalar_lane(env: &mut LiftEnv, vd: VecReg, lane: LaneSize, int_elem: Val) {
    let low = env.ir.cast(Cast::Zext, IrType::from_lane(lane), int_elem, IrType::I64);
    env.write_vec_low(vd, low);
}

const fn is_sat_or_halving_bin(op: VecBinOp) -> bool {
    matches!(
        op,
        VecBinOp::Shadd
            | VecBinOp::Uhadd
            | VecBinOp::Srhadd
            | VecBinOp::Urhadd
            | VecBinOp::Shsub
            | VecBinOp::Uhsub
            | VecBinOp::Sqadd
            | VecBinOp::Uqadd
            | VecBinOp::Sqsub
            | VecBinOp::Uqsub
            | VecBinOp::Sabd
            | VecBinOp::Uabd
            | VecBinOp::Saba
            | VecBinOp::Uaba
    )
}

const fn is_fp_step_bin(op: VecBinOp) -> bool {
    matches!(
        op,
        VecBinOp::Fmulx
            | VecBinOp::Frecps
            | VecBinOp::Frsqrts
            | VecBinOp::Fmlal { .. }
            | VecBinOp::Fmlsl { .. }
    )
}
