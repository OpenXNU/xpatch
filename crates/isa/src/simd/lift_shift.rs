use super::ShiftImmOp;
use super::lift::write_result;
use super::lift_sat::lift_sat_shift_imm;
use arm64::{Arrangement, LaneSize, VecReg};
use ir::ops::{BinOp, Cast, Icmp};
use ir::{IrType, LiftEnv, Val};

pub(super) fn lift_shift_imm(
    env: &mut LiftEnv,
    op: ShiftImmOp,
    arr: Arrangement,
    scalar: bool,
    shift: u8,
    vd: VecReg,
    vn: VecReg,
) {
    match op {
        ShiftImmOp::Sshll { high } | ShiftImmOp::Ushll { high } => {
            lift_shll(env, arr.lane, matches!(op, ShiftImmOp::Sshll { .. }), high, shift, vd, vn);
        }
        ShiftImmOp::Shrn { high, round } => {
            lift_shrn(env, arr.lane, high, round, shift, vd, vn);
        }
        ShiftImmOp::Sqshl
        | ShiftImmOp::Uqshl
        | ShiftImmOp::Sqshlu
        | ShiftImmOp::Sqshrn { .. }
        | ShiftImmOp::Uqshrn { .. }
        | ShiftImmOp::Sqshrun { .. } => {
            lift_sat_shift_imm(env, op, arr, scalar, shift, vd, vn);
        }
        ShiftImmOp::Scvtf | ShiftImmOp::Ucvtf | ShiftImmOp::Fcvtzs | ShiftImmOp::Fcvtzu => {
            lift_vec_fix_conv(env, op, arr, scalar, shift, vd, vn);
        }
        ShiftImmOp::Sli | ShiftImmOp::Sri => lift_shift_insert(env, op, arr, scalar, shift, vd, vn),
        _ => lift_same_shift_imm(env, op, arr, scalar, shift, vd, vn),
    }
}

fn lift_same_shift_imm(
    env: &mut LiftEnv,
    op: ShiftImmOp,
    arr: Arrangement,
    scalar: bool,
    shift: u8,
    vd: VecReg,
    vn: VecReg,
) {
    let full = arr.as_full();
    let ty = IrType::vec_int(full);
    let a = env.read_vec(vn, ty);
    let bits = arr.lane.bits() as u8;
    let accum =
        matches!(op, ShiftImmOp::Ssra | ShiftImmOp::Usra | ShiftImmOp::Srsra | ShiftImmOp::Ursra);
    let mut res = match op {
        ShiftImmOp::Shl => {
            let sh = splat_int(env, ty, full.lanes(), i64::from(shift));
            env.ir.binop(BinOp::Shl, ty, a, sh)
        }
        ShiftImmOp::Sshr | ShiftImmOp::Ushr | ShiftImmOp::Ssra | ShiftImmOp::Usra => {
            let signed = matches!(op, ShiftImmOp::Sshr | ShiftImmOp::Ssra);
            if shift == bits {
                if signed {
                    let sh = splat_int(env, ty, full.lanes(), i64::from(bits - 1));
                    env.ir.binop(BinOp::Ashr, ty, a, sh)
                } else {
                    Val::Zero
                }
            } else {
                let sh = splat_int(env, ty, full.lanes(), i64::from(shift));
                env.ir.binop(if signed { BinOp::Ashr } else { BinOp::Lshr }, ty, a, sh)
            }
        }
        _ => {
            let signed = matches!(op, ShiftImmOp::Srshr | ShiftImmOp::Srsra);
            let sh = splat_int(env, ty, full.lanes(), i64::from(shift.min(bits - 1)));
            let shifted = if shift == bits && !signed {
                Val::Zero
            } else {
                env.ir.binop(if signed { BinOp::Ashr } else { BinOp::Lshr }, ty, a, sh)
            };
            let round_sh = splat_int(env, ty, full.lanes(), i64::from(shift - 1));
            let rbit = env.ir.binop(BinOp::Lshr, ty, a, round_sh);
            let one = splat_int(env, ty, full.lanes(), 1);
            let round = env.ir.binop(BinOp::And, ty, rbit, one);
            env.ir.binop(BinOp::Add, ty, shifted, round)
        }
    };
    if accum {
        let acc = env.read_vec(vd, ty);
        res = env.ir.binop(BinOp::Add, ty, acc, res);
    }
    write_result(env, vd, ty, res, arr.q, scalar);
}

fn lift_shift_insert(
    env: &mut LiftEnv,
    op: ShiftImmOp,
    arr: Arrangement,
    scalar: bool,
    shift: u8,
    vd: VecReg,
    vn: VecReg,
) {
    let full = arr.as_full();
    let ty = IrType::vec_int(full);
    let a = env.read_vec(vn, ty);
    let d = env.read_vec(vd, ty);
    let bits = arr.lane.bits() as u8;
    let res = if op == ShiftImmOp::Sli {
        let keep_mask = if shift == 0 { 0i64 } else { (1u64 << shift).wrapping_sub(1) as i64 };
        let mask = splat_int(env, ty, full.lanes(), keep_mask);
        let sh = splat_int(env, ty, full.lanes(), i64::from(shift));
        let ins = env.ir.binop(BinOp::Shl, ty, a, sh);
        let kept = env.ir.binop(BinOp::And, ty, d, mask);
        env.ir.binop(BinOp::Or, ty, kept, ins)
    } else {
        let low_bits = bits - shift;
        let ins_mask =
            if low_bits == 64 { -1i64 } else { (1u64 << low_bits).wrapping_sub(1) as i64 };
        let keep = splat_int(env, ty, full.lanes(), !ins_mask);
        let ins = if shift == bits {
            Val::Zero
        } else {
            let sh = splat_int(env, ty, full.lanes(), i64::from(shift));
            env.ir.binop(BinOp::Lshr, ty, a, sh)
        };
        let kept = env.ir.binop(BinOp::And, ty, d, keep);
        env.ir.binop(BinOp::Or, ty, kept, ins)
    };
    write_result(env, vd, ty, res, arr.q, scalar);
}

fn lift_shll(
    env: &mut LiftEnv,
    src_lane: LaneSize,
    signed: bool,
    high: bool,
    shift: u8,
    vd: VecReg,
    vn: VecReg,
) {
    let full_src = Arrangement::full(src_lane);
    let src_ty = IrType::vec_int(full_src);
    let half_n = full_src.lanes() / 2;
    let half_ty = IrType::vec_int(Arrangement { lane: src_lane, q: false });
    let dst_ty = IrType::vec_int(Arrangement::full(wider_lane(src_lane)));
    let src = env.read_vec(vn, src_ty);
    let base = if high { half_n } else { 0 };
    let lanes: Vec<u8> = (base..base + half_n).collect();
    let half = env.ir.shuffle(src_ty, src, Val::Poison, &lanes);
    let ext = env.ir.cast(if signed { Cast::Sext } else { Cast::Zext }, half_ty, half, dst_ty);
    let out = if shift == 0 {
        ext
    } else {
        let sh = splat_int(env, dst_ty, half_n, i64::from(shift));
        env.ir.binop(BinOp::Shl, dst_ty, ext, sh)
    };
    env.write_vec(vd, dst_ty, out);
}

fn lift_shrn(
    env: &mut LiftEnv,
    dst_lane: LaneSize,
    high: bool,
    round: bool,
    shift: u8,
    vd: VecReg,
    vn: VecReg,
) {
    let src_arr = Arrangement::full(wider_lane(dst_lane));
    let src_ty = IrType::vec_int(src_arr);
    let half_ty = IrType::vec_int(Arrangement { lane: dst_lane, q: false });
    let mut src = env.read_vec(vn, src_ty);
    if round {
        let rv = splat_int(env, src_ty, src_arr.lanes(), 1i64 << (shift - 1));
        src = env.ir.binop(BinOp::Add, src_ty, src, rv);
    }
    let sh = splat_int(env, src_ty, src_arr.lanes(), i64::from(shift));
    let shifted = env.ir.binop(BinOp::Lshr, src_ty, src, sh);
    let narrow = env.ir.cast(Cast::Trunc, src_ty, shifted, half_ty);
    let half = env.ir.cast(Cast::Bitcast, half_ty, narrow, IrType::I64);
    write_narrow_half(env, vd, half, high);
}

fn lift_vec_fix_conv(
    env: &mut LiftEnv,
    op: ShiftImmOp,
    arr: Arrangement,
    scalar: bool,
    fbits: u8,
    vd: VecReg,
    vn: VecReg,
) {
    if arr.lane == LaneSize::H16 {
        lift_fix_conv_h16(env, op, arr, scalar, fbits, vd, vn);
        return;
    }
    let full = arr.as_full();
    let fty = IrType::vec_fp(full).unwrap_or(IrType::V128);
    let ity = IrType::vec_int(full);
    let (felem, ielem) = (fty.lane(), ity.lane());
    match op {
        ShiftImmOp::Scvtf | ShiftImmOp::Ucvtf => {
            let a = env.read_vec(vn, ity);
            let cast = if op == ShiftImmOp::Scvtf { Cast::SiToFp } else { Cast::UiToFp };
            let fp = env.ir.cast(cast, ity, a, fty);
            let scale = fp_vec_scale(env, arr.lane, fty, full.lanes(), -i32::from(fbits));
            let out = env.ir.binop(BinOp::Fmul, fty, fp, scale);
            write_result(env, vd, fty, out, arr.q, scalar);
        }
        _ => {
            let a = env.read_vec(vn, fty);
            let signed = op == ShiftImmOp::Fcvtzs;
            let scale = fp_vec_scale(env, arr.lane, fty, full.lanes(), i32::from(fbits));
            let scaled = env.ir.binop(BinOp::Fmul, fty, a, scale);
            if !scalar {
                let out = env.ir.fp_to_int(signed, None, fty, scaled, ity);
                write_result(env, vd, ity, out, arr.q, false);
                return;
            }
            let x = env.ir.extract_lane(fty, scaled, 0);
            let r = env.ir.fp_to_int(signed, None, felem, x, ielem);
            let out = env.ir.insert_lane(ity, Val::Zero, r, 0);
            write_result(env, vd, ity, out, arr.q, true);
        }
    }
}

fn lift_fix_conv_h16(
    env: &mut LiftEnv,
    op: ShiftImmOp,
    arr: Arrangement,
    scalar: bool,
    fbits: u8,
    vd: VecReg,
    vn: VecReg,
) {
    let full = arr.as_full();
    let fty = IrType::vec_fp(full).unwrap_or(IrType::V128);
    let ity = IrType::vec_int(full);
    let count = if scalar { 1 } else { full.lanes() };
    let mut out = Val::Zero;
    if matches!(op, ShiftImmOp::Scvtf | ShiftImmOp::Ucvtf) {
        let a = env.read_vec(vn, ity);
        let cast = if op == ShiftImmOp::Scvtf { Cast::SiToFp } else { Cast::UiToFp };
        let sc = env.ir.cast(
            Cast::Bitcast,
            IrType::I64,
            2f64.powi(-i32::from(fbits)).to_bits() as i64,
            IrType::F64,
        );
        for i in 0..count {
            let x = env.ir.extract_lane(ity, a, i);
            let w = env.ir.cast(cast, IrType::I16, x, IrType::F64);
            let scaled = env.ir.binop(BinOp::Fmul, IrType::F64, w, sc);
            let h = env.ir.cast(Cast::FpTrunc, IrType::F64, scaled, IrType::F16);
            out = env.ir.insert_lane(fty, out, h, i);
        }
        write_result(env, vd, fty, out, arr.q, scalar);
        return;
    }
    let a = env.read_vec(vn, fty);
    let signed = op == ShiftImmOp::Fcvtzs;
    let sc = env.ir.cast(
        Cast::Bitcast,
        IrType::I64,
        2f64.powi(i32::from(fbits)).to_bits() as i64,
        IrType::F64,
    );
    let lo = if op == ShiftImmOp::Fcvtzs { i16::MIN as i64 } else { 0 };
    let hi = if op == ShiftImmOp::Fcvtzs { i16::MAX as i64 } else { i64::from(u16::MAX) };
    for i in 0..count {
        let x = env.ir.extract_lane(fty, a, i);
        let w = env.ir.cast(Cast::FpExt, IrType::F16, x, IrType::F64);
        let scaled = env.ir.binop(BinOp::Fmul, IrType::F64, w, sc);
        let r32 = env.ir.fp_to_int(signed, None, IrType::F64, scaled, IrType::I32);
        let lt = env.ir.icmp(Icmp::Slt, IrType::I32, r32, lo);
        let gt = env.ir.icmp(Icmp::Sgt, IrType::I32, r32, hi);
        let c1 = env.ir.select(lt, IrType::I32, lo, r32);
        let c2 = env.ir.select(gt, IrType::I32, hi, c1);
        let r16 = env.ir.cast(Cast::Trunc, IrType::I32, c2, IrType::I16);
        out = env.ir.insert_lane(ity, out, r16, i);
    }
    write_result(env, vd, ity, out, arr.q, scalar);
}

pub(super) fn write_narrow_half(env: &mut LiftEnv, vd: VecReg, half: Val, high: bool) {
    if high {
        let old = env.read_vec(vd, IrType::V128);
        let out = env.ir.insert_lane(IrType::V128, old, half, 1);
        env.write_vec(vd, IrType::V128, out);
    } else {
        env.write_vec_low(vd, half);
    }
}

fn splat_int(env: &mut LiftEnv, ty: IrType, lanes: u8, val: i64) -> Val {
    let v0 = env.ir.insert_lane(ty, Val::Poison, val, 0);
    env.ir.shuffle(ty, v0, Val::Poison, &vec![0; lanes.into()])
}

fn fp_vec_scale(env: &mut LiftEnv, lane: LaneSize, fty: IrType, lanes: u8, exp: i32) -> Val {
    let val = 2f64.powi(exp);
    let scalar = if lane == LaneSize::S32 {
        env.ir.cast(Cast::Bitcast, IrType::I32, i64::from((val as f32).to_bits()), IrType::F32)
    } else {
        env.ir.cast(Cast::Bitcast, IrType::I64, val.to_bits() as i64, IrType::F64)
    };
    let v0 = env.ir.insert_lane(fty, Val::Poison, scalar, 0);
    env.ir.shuffle(fty, v0, Val::Poison, &vec![0; lanes.into()])
}

pub(super) fn lift_vshl(
    env: &mut LiftEnv,
    signed: bool,
    arr: Arrangement,
    vd: VecReg,
    vn: VecReg,
    vm: VecReg,
) {
    let full = arr.as_full();
    let n = full.lanes();
    let ty = IrType::vec_int(full);
    let a = env.read_vec(vn, ty);
    let b = env.read_vec(vm, ty);
    let bits = i64::from(arr.lane.bits());
    let i8_ty = IrType::Vec(n, ir::ScalarTy::I8);
    let s_ty = if arr.lane == LaneSize::B8 { IrType::Vec(n, ir::ScalarTy::I16) } else { ty };
    let b8 = env.ir.cast(Cast::Trunc, ty, b, i8_ty);
    let s = env.ir.cast(Cast::Sext, i8_ty, b8, s_ty);
    let is_right = env.ir.icmp(Icmp::Slt, s_ty, s, Val::Zero);
    let is_left = env.ir.icmp(Icmp::Sgt, s_ty, s, Val::Zero);
    let bits_v = splat_int(env, s_ty, n, bits);
    let l_amt_s = vec_select(env, n, s_ty, is_left, s, Val::Zero);
    let l_oob = env.ir.icmp(Icmp::Uge, s_ty, l_amt_s, bits_v);
    let l_safe_s = vec_select(env, n, s_ty, l_oob, Val::Zero, l_amt_s);
    let l_safe = env.ir.cast(Cast::Trunc, s_ty, l_safe_s, ty);
    let l_raw = env.ir.binop(BinOp::Shl, ty, a, l_safe);
    let left = vec_select(env, n, ty, l_oob, Val::Zero, l_raw);
    let neg_s = env.ir.binop(BinOp::Sub, s_ty, Val::Zero, s);
    let r_amt_s = vec_select(env, n, s_ty, is_right, neg_s, Val::Zero);
    let r_oob = env.ir.icmp(Icmp::Uge, s_ty, r_amt_s, bits_v);
    let r_safe_s = vec_select(env, n, s_ty, r_oob, Val::Zero, r_amt_s);
    let r_safe = env.ir.cast(Cast::Trunc, s_ty, r_safe_s, ty);
    let r_raw = env.ir.binop(if signed { BinOp::Ashr } else { BinOp::Lshr }, ty, a, r_safe);
    let filled = if signed {
        let neg_a = env.ir.icmp(Icmp::Slt, ty, a, Val::Zero);
        env.ir.emit_val(format_args!("sext <{n} x i1> {neg_a} to {ty}"))
    } else {
        Val::Zero
    };
    let right = vec_select(env, n, ty, r_oob, filled, r_raw);
    let out = vec_select(env, n, ty, is_right, right, left);
    write_result(env, vd, ty, out, arr.q, false);
}

fn vec_select(env: &mut LiftEnv, n: u8, ty: IrType, cond: Val, yes: Val, no: Val) -> Val {
    env.ir.emit_val(format_args!("select <{n} x i1> {cond}, {ty} {yes}, {ty} {no}"))
}

pub(super) const fn wider_lane(lane: LaneSize) -> LaneSize {
    match lane {
        LaneSize::B8 => LaneSize::H16,
        LaneSize::H16 => LaneSize::S32,
        LaneSize::S32 | LaneSize::D64 => LaneSize::D64,
    }
}
