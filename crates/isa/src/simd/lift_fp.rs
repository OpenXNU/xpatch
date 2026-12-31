use super::lift::{pairwise_shuffle, write_result};
use super::{AcrossOp, VecBinOp};
use arm64::{Arrangement, LaneSize, VecReg};
use ir::ops::{BinOp, Cast, Fcmp, Icmp};
use ir::{IrType, LiftEnv, Val};

pub(super) fn lift_fp_bin(
    env: &mut LiftEnv,
    op: VecBinOp,
    arr: Arrangement,
    scalar: bool,
    vd: VecReg,
    vn: VecReg,
    vm: VecReg,
) {
    let full = arr.as_full();
    let ty = IrType::vec_fp(full).unwrap_or(IrType::V128);
    let a = env.read_vec(vn, ty);
    let b = env.read_vec(vm, ty);
    if matches!(
        op,
        VecBinOp::Fcmeq | VecBinOp::Fcmgt | VecBinOp::Fcmge | VecBinOp::Facge | VecBinOp::Facgt
    ) {
        lift_fp_cmp(env, op, arr, scalar, vd, a, b);
        return;
    }
    let res = match op {
        VecBinOp::Fadd => env.ir.binop(BinOp::Fadd, ty, a, b),
        VecBinOp::Fsub => env.ir.binop(BinOp::Fsub, ty, a, b),
        VecBinOp::Fmul => env.ir.binop(BinOp::Fmul, ty, a, b),
        VecBinOp::Fdiv => env.ir.binop(BinOp::Fdiv, ty, a, b),
        VecBinOp::Fabd => {
            let diff = env.ir.binop(BinOp::Fsub, ty, a, b);
            vec_fabs(env, arr.lane, ty, diff)
        }
        VecBinOp::Fmla | VecBinOp::Fmls => {
            let acc = env.read_vec(vd, ty);
            vec_fma(env, arr, ty, op == VecBinOp::Fmls, a, b, acc)
        }
        VecBinOp::Fmax => vec_fp_minmax(env, arr, ty, "maximum", false, a, b),
        VecBinOp::Fmin => vec_fp_minmax(env, arr, ty, "minimum", false, a, b),
        VecBinOp::FmaxNm => vec_fp_minmax(env, arr, ty, "maximum", true, a, b),
        VecBinOp::FminNm => vec_fp_minmax(env, arr, ty, "minimum", true, a, b),
        VecBinOp::Faddp => {
            let (e, o) = pairwise_shuffle(env, arr, ty, a, b);
            env.ir.binop(BinOp::Fadd, ty, e, o)
        }
        VecBinOp::Fmaxp => {
            let (e, o) = pairwise_shuffle(env, arr, ty, a, b);
            vec_fp_minmax(env, arr, ty, "maximum", false, e, o)
        }
        VecBinOp::Fminp => {
            let (e, o) = pairwise_shuffle(env, arr, ty, a, b);
            vec_fp_minmax(env, arr, ty, "minimum", false, e, o)
        }
        VecBinOp::FmaxNmp => {
            let (e, o) = pairwise_shuffle(env, arr, ty, a, b);
            vec_fp_minmax(env, arr, ty, "maximum", true, e, o)
        }
        _ => {
            let (e, o) = pairwise_shuffle(env, arr, ty, a, b);
            vec_fp_minmax(env, arr, ty, "minimum", true, e, o)
        }
    };
    write_result(env, vd, ty, res, arr.q, scalar);
}

fn lift_fp_cmp(
    env: &mut LiftEnv,
    op: VecBinOp,
    arr: Arrangement,
    scalar: bool,
    vd: VecReg,
    a: Val,
    b: Val,
) {
    let full = arr.as_full();
    let ty = IrType::vec_fp(full).unwrap_or(IrType::V128);
    let ity = IrType::vec_int(full);
    let (lhs, rhs, pred) = match op {
        VecBinOp::Fcmeq => (a, b, Fcmp::Oeq),
        VecBinOp::Fcmgt => (a, b, Fcmp::Ogt),
        VecBinOp::Fcmge => (a, b, Fcmp::Oge),
        VecBinOp::Facge => {
            (vec_fabs(env, arr.lane, ty, a), vec_fabs(env, arr.lane, ty, b), Fcmp::Oge)
        }
        _ => (vec_fabs(env, arr.lane, ty, a), vec_fabs(env, arr.lane, ty, b), Fcmp::Ogt),
    };
    let cmp = env.ir.fcmp(pred, ty, lhs, rhs);
    let mask = env.ir.emit_val(format_args!("sext <{} x i1> {cmp} to {ity}", full.lanes()));
    write_result(env, vd, ity, mask, arr.q, scalar);
}

pub(super) fn vec_fma(
    env: &mut LiftEnv,
    arr: Arrangement,
    ty: IrType,
    negate: bool,
    a: Val,
    b: Val,
    acc: Val,
) -> Val {
    let elem = ty.lane();
    let mut out = Val::Poison;
    for i in 0..arr.as_full().lanes() {
        let mut x = env.ir.extract_lane(ty, a, i);
        if negate {
            x = env.ir.emit_val(format_args!("fneg {elem} {x}"));
        }
        let y = env.ir.extract_lane(ty, b, i);
        let z = env.ir.extract_lane(ty, acc, i);
        let r = env.ir.fma(elem, x, y, z);
        out = env.ir.insert_lane(ty, out, r, i);
    }
    out
}

pub(super) fn vec_fp_minmax(
    env: &mut LiftEnv,
    arr: Arrangement,
    ty: IrType,
    op: &str,
    num: bool,
    a: Val,
    b: Val,
) -> Val {
    let elem = ty.lane();
    let mut out = Val::Poison;
    for i in 0..arr.as_full().lanes() {
        let x = env.ir.extract_lane(ty, a, i);
        let y = env.ir.extract_lane(ty, b, i);
        let r = scalar_fp_minmax(env, elem, op, num, x, y);
        out = env.ir.insert_lane(ty, out, r, i);
    }
    out
}

/// LLVM 21 miscompiles `llvm.maximumnum` on x86_64; route quiet-NaN operands around `maximum`/`minimum`.
pub(crate) fn scalar_fp_minmax(
    env: &mut LiftEnv,
    elem: IrType,
    op: &str,
    num: bool,
    a: Val,
    b: Val,
) -> Val {
    let sfx = elem.suffix();
    let [a, b] = [a, b].map(|v| env.ir.flush_subnormal(elem, v));
    let base =
        env.ir.emit_val(format_args!("call {elem} @llvm.{op}.{sfx}({elem} {a}, {elem} {b})"));
    if !num {
        return quiet_if_nan(env, elem, base);
    }
    let a_nan = env.ir.fcmp(Fcmp::Uno, elem, a, a);
    let b_nan = env.ir.fcmp(Fcmp::Uno, elem, b, b);
    let a_qnan = is_quiet_nan(env, elem, a, a_nan);
    let b_qnan = is_quiet_nan(env, elem, b, b_nan);
    let a_ord = env.ir.not(IrType::I1, a_nan);
    let b_ord = env.ir.not(IrType::I1, b_nan);
    let only_a = env.ir.binop(BinOp::And, IrType::I1, a_qnan, b_ord);
    let only_b = env.ir.binop(BinOp::And, IrType::I1, b_qnan, a_ord);
    let step = env.ir.select(only_b, elem, a, base);
    let out = env.ir.select(only_a, elem, b, step);
    quiet_if_nan(env, elem, out)
}

fn quiet_if_nan(env: &mut LiftEnv, elem: IrType, v: Val) -> Val {
    let (ity, qbit) = match elem {
        IrType::F16 => (IrType::I16, 0x0200_i64),
        IrType::F32 => (IrType::I32, 0x0040_0000_i64),
        _ => (IrType::I64, 0x0008_0000_0000_0000_i64),
    };
    let is_nan = env.ir.fcmp(Fcmp::Uno, elem, v, v);
    let bits = env.ir.cast(Cast::Bitcast, elem, v, ity);
    let quiet_bits = env.ir.binop(BinOp::Or, ity, bits, qbit);
    let quiet_fp = env.ir.cast(Cast::Bitcast, ity, quiet_bits, elem);
    env.ir.select(is_nan, elem, quiet_fp, v)
}

pub(super) fn lift_fp_across(
    env: &mut LiftEnv,
    op: AcrossOp,
    arr: Arrangement,
    pair: bool,
    vd: VecReg,
    vn: VecReg,
) {
    let fty = IrType::vec_fp(arr.as_full()).unwrap_or(IrType::V128);
    let elem = fty.lane();
    let a = env.read_vec(vn, fty);
    let n = if pair { 2 } else { arr.lanes() };
    let mut vals: Vec<Val> = (0..n).map(|i| env.ir.extract_lane(fty, a, i)).collect();
    while vals.len() > 1 {
        let mut next = Vec::with_capacity(vals.len() / 2);
        for &[x, y] in vals.as_chunks::<2>().0 {
            let r = match op {
                AcrossOp::Faddp => env.ir.binop(BinOp::Fadd, elem, x, y),
                AcrossOp::Fmaxv => scalar_fp_minmax(env, elem, "maximum", false, x, y),
                AcrossOp::Fminv => scalar_fp_minmax(env, elem, "minimum", false, x, y),
                AcrossOp::FmaxNmv => scalar_fp_minmax(env, elem, "maximum", true, x, y),
                _ => scalar_fp_minmax(env, elem, "minimum", true, x, y),
            };
            next.push(r);
        }
        vals = next;
    }
    let acc = vals[0];
    let int_ty = IrType::from_lane(arr.lane);
    let bits = env.ir.cast(Cast::Bitcast, elem, acc, int_ty);
    let low = env.ir.cast(Cast::Zext, int_ty, bits, IrType::I64);
    env.write_vec_low(vd, low);
}

fn is_quiet_nan(env: &mut LiftEnv, elem: IrType, v: Val, is_nan: Val) -> Val {
    let (ity, qbit) = match elem {
        IrType::F16 => (IrType::I16, 0x0200_i64),
        IrType::F32 => (IrType::I32, 0x0040_0000_i64),
        _ => (IrType::I64, 0x0008_0000_0000_0000_i64),
    };
    let bits = env.ir.cast(Cast::Bitcast, elem, v, ity);
    let masked = env.ir.binop(BinOp::And, ity, bits, qbit);
    let has_q = env.ir.icmp(Icmp::Ne, ity, masked, 0);
    env.ir.binop(BinOp::And, IrType::I1, is_nan, has_q)
}

pub(super) fn vec_fabs(env: &mut LiftEnv, lane: LaneSize, ty: IrType, v: Val) -> Val {
    let full = Arrangement::full(lane);
    let ity = IrType::vec_int(full);
    let mask_val = match lane {
        LaneSize::H16 => 0x7fff_i64,
        LaneSize::S32 => 0x7fff_ffff_i64,
        _ => i64::MAX,
    };
    let mask_lane = env.ir.insert_lane(ity, Val::Poison, mask_val, 0);
    let mask = env.ir.shuffle(ity, mask_lane, Val::Poison, &vec![0; full.lanes().into()]);
    let bits = env.ir.cast(Cast::Bitcast, ty, v, ity);
    let clr = env.ir.binop(BinOp::And, ity, bits, mask);
    env.ir.cast(Cast::Bitcast, ity, clr, ty)
}

pub(super) const fn fp_suffix(lane: LaneSize) -> &'static str {
    match lane {
        LaneSize::H16 => "f16",
        LaneSize::S32 => "f32",
        _ => "f64",
    }
}

pub(super) const fn is_fp_bin(op: VecBinOp) -> bool {
    matches!(
        op,
        VecBinOp::Fadd
            | VecBinOp::Fsub
            | VecBinOp::Fmul
            | VecBinOp::Fdiv
            | VecBinOp::Fmla
            | VecBinOp::Fmls
            | VecBinOp::Fmax
            | VecBinOp::Fmin
            | VecBinOp::FmaxNm
            | VecBinOp::FminNm
            | VecBinOp::Faddp
            | VecBinOp::Fmaxp
            | VecBinOp::Fminp
            | VecBinOp::FmaxNmp
            | VecBinOp::FminNmp
            | VecBinOp::Fabd
            | VecBinOp::Fcmeq
            | VecBinOp::Fcmgt
            | VecBinOp::Fcmge
            | VecBinOp::Facge
            | VecBinOp::Facgt
    )
}
