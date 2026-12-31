use super::lift::{write_arranged, write_result};
use super::lift_fp::{lift_fp_across, vec_fabs};
use super::lift_fp_estimates::lift_fp_estimate_unary;
use super::lift_sat::lift_sat_unary;
use super::lift_shift::wider_lane;
use super::{AcrossOp, VecUnaryOp};
use arm64::{Arrangement, LaneSize, VecReg};
use ir::ops::{BinOp, Cast, Fcmp, Icmp};
use ir::{IrType, LiftEnv, ScalarTy, Val};

pub(super) fn lift_unary(
    env: &mut LiftEnv,
    op: VecUnaryOp,
    arr: Arrangement,
    scalar: bool,
    vd: VecReg,
    vn: VecReg,
) {
    if matches!(op, VecUnaryOp::Sqabs | VecUnaryOp::Sqneg | VecUnaryOp::Suqadd | VecUnaryOp::Usqadd)
    {
        lift_sat_unary(env, op, arr, scalar, vd, vn);
        return;
    }
    if matches!(
        op,
        VecUnaryOp::Frint32z
            | VecUnaryOp::Frint32x
            | VecUnaryOp::Frint64z
            | VecUnaryOp::Frint64x
            | VecUnaryOp::Frecpe
            | VecUnaryOp::Frsqrte
            | VecUnaryOp::Frecpx
            | VecUnaryOp::Urecpe
            | VecUnaryOp::Ursqrte
    ) {
        lift_fp_estimate_unary(env, op, arr, scalar, vd, vn);
        return;
    }
    if is_fp_unary(op) {
        lift_fp_unary(env, op, arr, scalar, vd, vn);
        return;
    }
    if matches!(
        op,
        VecUnaryOp::Saddlp | VecUnaryOp::Uaddlp | VecUnaryOp::Sadalp | VecUnaryOp::Uadalp
    ) {
        lift_addlp(env, op, arr, vd, vn);
        return;
    }
    lift_int_unary(env, op, arr, scalar, vd, vn);
}

fn lift_int_unary(
    env: &mut LiftEnv,
    op: VecUnaryOp,
    arr: Arrangement,
    scalar: bool,
    vd: VecReg,
    vn: VecReg,
) {
    let full = arr.as_full();
    let ty = IrType::vec_int(full);
    let a = env.read_vec(vn, ty);
    let res = match op {
        VecUnaryOp::Not => env.ir.not(ty, a),
        VecUnaryOp::Neg => env.ir.binop(BinOp::Sub, ty, Val::Zero, a),
        VecUnaryOp::Abs => {
            let neg = env.ir.binop(BinOp::Sub, ty, Val::Zero, a);
            let is_neg = env.ir.icmp(Icmp::Slt, ty, a, Val::Zero);
            env.ir.emit_val(format_args!(
                "select <{} x i1> {is_neg}, {ty} {neg}, {ty} {a}",
                full.lanes()
            ))
        }
        VecUnaryOp::Cnt => {
            env.ir.emit_val(format_args!("call <16 x i8> @llvm.ctpop.v16i8(<16 x i8> {a})"))
        }
        VecUnaryOp::Rbit => {
            env.ir.emit_val(format_args!("call <16 x i8> @llvm.bitreverse.v16i8(<16 x i8> {a})"))
        }
        VecUnaryOp::Rev16 => vec_rev(env, ty, full.lanes(), 2 / arr.lane.bytes() as u8, a),
        VecUnaryOp::Rev32 => vec_rev(env, ty, full.lanes(), 4 / arr.lane.bytes() as u8, a),
        VecUnaryOp::Rev64 => vec_rev(env, ty, full.lanes(), 8 / arr.lane.bytes() as u8, a),
        VecUnaryOp::Clz => lift_clz(env, arr.lane, ty, a),
        VecUnaryOp::Cls => lift_cls(env, arr.lane, ty, a),
        VecUnaryOp::Cmeq0 => icmp0_mask(env, ty, full.lanes(), Icmp::Eq, a),
        VecUnaryOp::Cmgt0 => icmp0_mask(env, ty, full.lanes(), Icmp::Sgt, a),
        VecUnaryOp::Cmge0 => icmp0_mask(env, ty, full.lanes(), Icmp::Sge, a),
        VecUnaryOp::Cmlt0 => icmp0_mask(env, ty, full.lanes(), Icmp::Slt, a),
        VecUnaryOp::Cmle0 => icmp0_mask(env, ty, full.lanes(), Icmp::Sle, a),
        _ => a,
    };
    write_result(env, vd, ty, res, arr.q, scalar);
}

fn lift_fp_unary(
    env: &mut LiftEnv,
    op: VecUnaryOp,
    arr: Arrangement,
    scalar: bool,
    vd: VecReg,
    vn: VecReg,
) {
    let full = arr.as_full();
    let fty = IrType::vec_fp(full).unwrap_or(IrType::V128);
    let ity = IrType::vec_int(full);
    match op {
        VecUnaryOp::Fcmeq0
        | VecUnaryOp::Fcmgt0
        | VecUnaryOp::Fcmge0
        | VecUnaryOp::Fcmlt0
        | VecUnaryOp::Fcmle0 => {
            let pred = match op {
                VecUnaryOp::Fcmeq0 => Fcmp::Oeq,
                VecUnaryOp::Fcmgt0 => Fcmp::Ogt,
                VecUnaryOp::Fcmge0 => Fcmp::Oge,
                VecUnaryOp::Fcmlt0 => Fcmp::Olt,
                _ => Fcmp::Ole,
            };
            let a = env.read_vec(vn, fty);
            let cmp = env.ir.fcmp(pred, fty, a, Val::Zero);
            let mask = env.ir.emit_val(format_args!("sext <{} x i1> {cmp} to {ity}", full.lanes()));
            write_result(env, vd, ity, mask, arr.q, scalar);
        }
        VecUnaryOp::Fabs => {
            let a = env.read_vec(vn, fty);
            let out = vec_fabs(env, arr.lane, fty, a);
            write_result(env, vd, fty, out, arr.q, scalar);
        }
        VecUnaryOp::Fneg => {
            let a = env.read_vec(vn, ity);
            let sign = match arr.lane {
                LaneSize::H16 => 0x8000_i64,
                LaneSize::S32 => 0x8000_0000_u32 as i64,
                _ => i64::MIN,
            };
            let m0 = env.ir.insert_lane(ity, Val::Poison, sign, 0);
            let mask = env.ir.shuffle(ity, m0, Val::Poison, &vec![0; full.lanes().into()]);
            let out = env.ir.binop(BinOp::Xor, ity, a, mask);
            write_result(env, vd, ity, out, arr.q, scalar);
        }
        VecUnaryOp::Scvtf | VecUnaryOp::Ucvtf => {
            let a = env.read_vec(vn, ity);
            let cast = if op == VecUnaryOp::Scvtf { Cast::SiToFp } else { Cast::UiToFp };
            let out = env.ir.cast(cast, ity, a, fty);
            write_result(env, vd, fty, out, arr.q, scalar);
        }
        _ => lift_fp_unary_lane(env, op, arr, scalar, vd, vn),
    }
}

fn lift_fp_unary_vector(env: &mut LiftEnv, op: VecUnaryOp, arr: Arrangement, vd: VecReg, a: Val) {
    let full = arr.as_full();
    let fty = IrType::vec_fp(full).unwrap_or(IrType::V128);
    let ity = IrType::vec_int(full);
    if let Some(intr) = fp_unary_intrinsic(op) {
        let out = env.ir.fp_unary(intr, fty, a);
        write_result(env, vd, fty, out, arr.q, false);
        return;
    }
    let (round, signed) = fp_to_int_mode(op);
    let out = env.ir.fp_to_int(signed, round, fty, a, ity);
    write_result(env, vd, ity, out, arr.q, false);
}

fn lift_fp_unary_lane(
    env: &mut LiftEnv,
    op: VecUnaryOp,
    arr: Arrangement,
    scalar: bool,
    vd: VecReg,
    vn: VecReg,
) {
    let full = arr.as_full();
    let fty = IrType::vec_fp(full).unwrap_or(IrType::V128);
    let ity = IrType::vec_int(full);
    let a = env.read_vec(vn, fty);
    if !scalar && arr.lane != LaneSize::H16 {
        lift_fp_unary_vector(env, op, arr, vd, a);
        return;
    }
    let (felem, ielem) = (fty.lane(), ity.lane());
    let count = if scalar { 1 } else { full.lanes() };
    if let Some(intr) = fp_unary_intrinsic(op) {
        let mut out = Val::Zero;
        for i in 0..count {
            let x = env.ir.extract_lane(fty, a, i);
            let r = env.ir.fp_unary(intr, felem, x);
            out = env.ir.insert_lane(fty, out, r, i);
        }
        write_result(env, vd, fty, out, arr.q, scalar);
        return;
    }
    let (round, signed) = fp_to_int_mode(op);
    let mut out = Val::Zero;
    for i in 0..count {
        let x = env.ir.extract_lane(fty, a, i);
        let r = env.ir.fp_to_int(signed, round, felem, x, ielem);
        out = env.ir.insert_lane(ity, out, r, i);
    }
    write_result(env, vd, ity, out, arr.q, scalar);
}

pub(super) fn lift_across(
    env: &mut LiftEnv,
    op: AcrossOp,
    arr: Arrangement,
    pair: bool,
    vd: VecReg,
    vn: VecReg,
) {
    if matches!(
        op,
        AcrossOp::Faddp | AcrossOp::Fmaxv | AcrossOp::Fminv | AcrossOp::FmaxNmv | AcrossOp::FminNmv
    ) {
        lift_fp_across(env, op, arr, pair, vd, vn);
        return;
    }
    let full_ty = IrType::vec_int(arr.as_full());
    let a = env.read_vec(vn, full_ty);
    let lanes = arr.lanes();
    let arr_ty = IrType::vec_int(arr);
    let v = if arr.q {
        a
    } else {
        let idx: Vec<u8> = (0..lanes).collect();
        env.ir.shuffle(full_ty, a, Val::Poison, &idx)
    };
    let widen = matches!(op, AcrossOp::Saddlv | AcrossOp::Uaddlv);
    let dst_lane = if widen { wider_lane(arr.lane) } else { arr.lane };
    let dst_ty = IrType::from_lane(dst_lane);
    let (red_ty, red_val) = if widen {
        let wscalar = match dst_lane {
            LaneSize::H16 => ScalarTy::I16,
            LaneSize::S32 => ScalarTy::I32,
            _ => ScalarTy::I64,
        };
        let wty = IrType::Vec(lanes, wscalar);
        let ext = if op == AcrossOp::Saddlv { Cast::Sext } else { Cast::Zext };
        (wty, env.ir.cast(ext, arr_ty, v, wty))
    } else {
        (arr_ty, v)
    };
    let intr = match op {
        AcrossOp::Addv | AcrossOp::Saddlv | AcrossOp::Uaddlv => "add",
        AcrossOp::Smaxv => "smax",
        AcrossOp::Sminv => "smin",
        AcrossOp::Umaxv => "umax",
        _ => "umin",
    };
    let acc = env.ir.emit_val(format_args!(
        "call {dst_ty} @llvm.vector.reduce.{intr}.v{lanes}i{}({red_ty} {red_val})",
        dst_lane.bits()
    ));
    let low = env.ir.cast(Cast::Zext, dst_ty, acc, IrType::I64);
    env.write_vec_low(vd, low);
}

fn vec_rev(env: &mut LiftEnv, ty: IrType, total: u8, group: u8, a: Val) -> Val {
    let lanes: Vec<u8> =
        (0..total).map(|i| (i / group) * group + (group - 1 - (i % group))).collect();
    env.ir.shuffle(ty, a, Val::Poison, &lanes)
}

fn lift_clz(env: &mut LiftEnv, lane: LaneSize, ty: IrType, a: Val) -> Val {
    let sfx = match lane {
        LaneSize::B8 => "v16i8",
        LaneSize::H16 => "v8i16",
        _ => "v4i32",
    };
    env.ir.emit_val(format_args!("call {ty} @llvm.ctlz.{sfx}({ty} {a}, i1 false)"))
}

fn lift_cls(env: &mut LiftEnv, lane: LaneSize, ty: IrType, a: Val) -> Val {
    let n = Arrangement::full(lane).lanes();
    let s0 = env.ir.insert_lane(ty, Val::Poison, 1i64, 0);
    let one = env.ir.shuffle(ty, s0, Val::Poison, &vec![0; n.into()]);
    let shifted = env.ir.binop(BinOp::Shl, ty, a, one);
    let xored = env.ir.binop(BinOp::Xor, ty, a, shifted);
    let xored_lo = env.ir.binop(BinOp::Or, ty, xored, one);
    lift_clz(env, lane, ty, xored_lo)
}

fn lift_addlp(env: &mut LiftEnv, op: VecUnaryOp, arr: Arrangement, vd: VecReg, vn: VecReg) {
    let src_full = arr.as_full();
    let src_ty = IrType::vec_int(src_full);
    let dst_lane = wider_lane(arr.lane);
    let dst_full = Arrangement::full(dst_lane);
    let dst_ty = IrType::vec_int(dst_full);
    let half_src_ty = IrType::vec_int(Arrangement { lane: arr.lane, q: false });
    let src = env.read_vec(vn, src_ty);
    let signed = matches!(op, VecUnaryOp::Saddlp | VecUnaryOp::Sadalp);
    let ext = if signed { Cast::Sext } else { Cast::Zext };
    let n = arr.lanes();
    let mut even_idx: Vec<u8> = (0..n).step_by(2).collect();
    let mut odd_idx: Vec<u8> = (1..n).step_by(2).collect();
    even_idx.resize(dst_full.lanes().into(), 0);
    odd_idx.resize(dst_full.lanes().into(), 0);
    let ev = env.ir.shuffle(src_ty, src, Val::Poison, &even_idx);
    let od = env.ir.shuffle(src_ty, src, Val::Poison, &odd_idx);
    let ev_w = env.ir.cast(ext, half_src_ty, ev, dst_ty);
    let od_w = env.ir.cast(ext, half_src_ty, od, dst_ty);
    let mut sum = env.ir.binop(BinOp::Add, dst_ty, ev_w, od_w);
    if matches!(op, VecUnaryOp::Sadalp | VecUnaryOp::Uadalp) {
        let acc = env.read_vec(vd, dst_ty);
        sum = env.ir.binop(BinOp::Add, dst_ty, acc, sum);
    }
    write_arranged(env, vd, dst_ty, sum, arr.q);
}

fn icmp0_mask(env: &mut LiftEnv, ty: IrType, lanes: u8, pred: Icmp, a: Val) -> Val {
    let cmp = env.ir.icmp(pred, ty, a, Val::Zero);
    env.ir.emit_val(format_args!("sext <{lanes} x i1> {cmp} to {ty}"))
}

const fn fp_unary_intrinsic(op: VecUnaryOp) -> Option<&'static str> {
    match op {
        VecUnaryOp::Fsqrt => Some("sqrt"),
        VecUnaryOp::Frintn => Some("roundeven"),
        VecUnaryOp::Frintx => Some("rint"),
        VecUnaryOp::Frinti => Some("nearbyint"),
        VecUnaryOp::Frintp => Some("ceil"),
        VecUnaryOp::Frintm => Some("floor"),
        VecUnaryOp::Frintz => Some("trunc"),
        VecUnaryOp::Frinta => Some("round"),
        _ => None,
    }
}

const fn fp_to_int_mode(op: VecUnaryOp) -> (Option<&'static str>, bool) {
    match op {
        VecUnaryOp::Fcvtzs => (None, true),
        VecUnaryOp::Fcvtzu => (None, false),
        VecUnaryOp::Fcvtns => (Some("roundeven"), true),
        VecUnaryOp::Fcvtnu => (Some("roundeven"), false),
        VecUnaryOp::Fcvtas => (Some("round"), true),
        VecUnaryOp::Fcvtau => (Some("round"), false),
        VecUnaryOp::Fcvtps => (Some("ceil"), true),
        VecUnaryOp::Fcvtpu => (Some("ceil"), false),
        VecUnaryOp::Fcvtms => (Some("floor"), true),
        _ => (Some("floor"), false),
    }
}

const fn is_fp_unary(op: VecUnaryOp) -> bool {
    matches!(
        op,
        VecUnaryOp::Fabs
            | VecUnaryOp::Fneg
            | VecUnaryOp::Fsqrt
            | VecUnaryOp::Fcmeq0
            | VecUnaryOp::Fcmgt0
            | VecUnaryOp::Fcmge0
            | VecUnaryOp::Fcmlt0
            | VecUnaryOp::Fcmle0
            | VecUnaryOp::Frintn
            | VecUnaryOp::Frintp
            | VecUnaryOp::Frintm
            | VecUnaryOp::Frintz
            | VecUnaryOp::Frinta
            | VecUnaryOp::Frintx
            | VecUnaryOp::Frinti
            | VecUnaryOp::Scvtf
            | VecUnaryOp::Ucvtf
            | VecUnaryOp::Fcvtzs
            | VecUnaryOp::Fcvtzu
            | VecUnaryOp::Fcvtns
            | VecUnaryOp::Fcvtnu
            | VecUnaryOp::Fcvtas
            | VecUnaryOp::Fcvtau
            | VecUnaryOp::Fcvtps
            | VecUnaryOp::Fcvtpu
            | VecUnaryOp::Fcvtms
            | VecUnaryOp::Fcvtmu
    )
}
