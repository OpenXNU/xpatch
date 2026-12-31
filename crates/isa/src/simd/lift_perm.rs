use super::lift::write_arranged;
use super::{ModImmOp, PermOp};
use arm64::{Arrangement, LaneSize, Reg, VecReg, Width};
use ir::ops::{BinOp, Cast, Icmp};
use ir::{IrType, LiftEnv, Val};

pub(super) fn lift_mod_imm(env: &mut LiftEnv, op: ModImmOp, q: bool, vd: VecReg, value: u64) {
    let imm = env.ir.insert_lane(IrType::V128, Val::Poison, value, 0);
    let imm = env.ir.insert_lane(IrType::V128, imm, value, 1);
    let out = match op {
        ModImmOp::Mov => imm,
        ModImmOp::Orr => {
            let old = env.read_vec(vd, IrType::V128);
            env.ir.binop(BinOp::Or, IrType::V128, old, imm)
        }
        ModImmOp::Bic => {
            let old = env.read_vec(vd, IrType::V128);
            let inv = env.ir.not(IrType::V128, imm);
            env.ir.binop(BinOp::And, IrType::V128, old, inv)
        }
    };
    write_arranged(env, vd, IrType::V128, out, q);
}

pub(super) fn lift_dup_gp(env: &mut LiftEnv, arr: Arrangement, vd: VecReg, rn: Reg) {
    let full = arr.as_full();
    let ty = IrType::vec_int(full);
    let elem = read_gp_lane(env, arr.lane, rn);
    let first = env.ir.insert_lane(ty, Val::Poison, elem, 0);
    let splat = env.ir.shuffle(ty, first, Val::Poison, &vec![0; full.lanes().into()]);
    write_arranged(env, vd, ty, splat, arr.q);
}

pub(super) fn lift_dup_elem(
    env: &mut LiftEnv,
    arr: Arrangement,
    src_idx: u8,
    vd: VecReg,
    vn: VecReg,
) {
    let full = arr.as_full();
    let ty = IrType::vec_int(full);
    let src = env.read_vec(vn, ty);
    let splat = env.ir.shuffle(ty, src, Val::Poison, &vec![src_idx; full.lanes().into()]);
    write_arranged(env, vd, ty, splat, arr.q);
}

pub(super) fn lift_dup_scalar(
    env: &mut LiftEnv,
    lane: LaneSize,
    src_idx: u8,
    vd: VecReg,
    vn: VecReg,
) {
    let ty = IrType::vec_int(Arrangement::full(lane));
    let src = env.read_vec(vn, ty);
    let elem = env.ir.extract_lane(ty, src, src_idx);
    let low = env.ir.cast(Cast::Zext, ty.lane(), elem, IrType::I64);
    env.write_vec_low(vd, low);
}

pub(super) fn lift_umov(env: &mut LiftEnv, lane: LaneSize, src_idx: u8, rd: Reg, vn: VecReg) {
    let ty = IrType::vec_int(Arrangement::full(lane));
    let src = env.read_vec(vn, ty);
    let elem = env.ir.extract_lane(ty, src, src_idx);
    let val = env.ir.cast(Cast::Zext, ty.lane(), elem, IrType::I64);
    env.write_gp(rd, Width::X64, val);
}

pub(super) fn lift_smov(
    env: &mut LiftEnv,
    lane: LaneSize,
    dst_w: Width,
    src_idx: u8,
    rd: Reg,
    vn: VecReg,
) {
    let ty = IrType::vec_int(Arrangement::full(lane));
    let src = env.read_vec(vn, ty);
    let elem = env.ir.extract_lane(ty, src, src_idx);
    let val = env.ir.cast(Cast::Sext, ty.lane(), elem, IrType::from_width(dst_w));
    env.write_gp(rd, dst_w, val);
}

pub(super) fn lift_ins_gp(env: &mut LiftEnv, lane: LaneSize, idx: u8, vd: VecReg, rn: Reg) {
    let ty = IrType::vec_int(Arrangement::full(lane));
    let dst = env.read_vec(vd, ty);
    let elem = read_gp_lane(env, lane, rn);
    let out = env.ir.insert_lane(ty, dst, elem, idx);
    env.write_vec(vd, ty, out);
}

pub(super) fn lift_ins_elem(
    env: &mut LiftEnv,
    lane: LaneSize,
    dst_idx: u8,
    src_idx: u8,
    vd: VecReg,
    vn: VecReg,
) {
    let ty = IrType::vec_int(Arrangement::full(lane));
    let dst = env.read_vec(vd, ty);
    let src = env.read_vec(vn, ty);
    let elem = env.ir.extract_lane(ty, src, src_idx);
    let out = env.ir.insert_lane(ty, dst, elem, dst_idx);
    env.write_vec(vd, ty, out);
}

pub(super) fn lift_perm(
    env: &mut LiftEnv,
    op: PermOp,
    arr: Arrangement,
    vd: VecReg,
    vn: VecReg,
    vm: VecReg,
) {
    let full = arr.as_full();
    let ty = IrType::vec_int(full);
    let a = env.read_vec(vn, ty);
    let b = env.read_vec(vm, ty);
    let full_n = full.lanes();
    let n = arr.lanes();
    let mut lanes = Vec::with_capacity(full_n.into());
    match op {
        PermOp::Uzp1 | PermOp::Uzp2 => {
            let start = u8::from(op == PermOp::Uzp2);
            for i in (start..n).step_by(2) {
                lanes.push(i);
            }
            for i in (start..n).step_by(2) {
                lanes.push(full_n + i);
            }
        }
        PermOp::Zip1 | PermOp::Zip2 => {
            let half = n / 2;
            let base = if op == PermOp::Zip2 { half } else { 0 };
            for i in 0..half {
                lanes.push(base + i);
                lanes.push(full_n + base + i);
            }
        }
        PermOp::Trn1 | PermOp::Trn2 => {
            let start = u8::from(op == PermOp::Trn2);
            for i in (start..n).step_by(2) {
                lanes.push(i);
                lanes.push(full_n + i);
            }
        }
    }
    lanes.resize(full_n.into(), 0);
    let out = env.ir.shuffle(ty, a, b, &lanes);
    write_arranged(env, vd, ty, out, arr.q);
}

pub(super) fn lift_ext(env: &mut LiftEnv, q: bool, imm4: u8, vd: VecReg, vn: VecReg, vm: VecReg) {
    let ty = IrType::vec_int(Arrangement::full(LaneSize::B8));
    let a = env.read_vec(vn, ty);
    let b = env.read_vec(vm, ty);
    let n: u8 = if q { 16 } else { 8 };
    let mut lanes: Vec<u8> = (0..n)
        .map(|i| {
            let pos = i + imm4;
            if pos < n { pos } else { 16 + (pos - n) }
        })
        .collect();
    lanes.resize(16, 0);
    let out = env.ir.shuffle(ty, a, b, &lanes);
    write_arranged(env, vd, ty, out, q);
}

pub(super) fn lift_tbl(
    env: &mut LiftEnv,
    q: bool,
    tbx: bool,
    len: u8,
    vd: VecReg,
    vn: VecReg,
    vm: VecReg,
) {
    let ty = IrType::vec_int(Arrangement::full(LaneSize::B8));
    let idx = env.read_vec(vm, ty);
    let fallback = if tbx { env.read_vec(vd, ty) } else { Val::Zero };
    let sixteen = splat_b8(env, ty, 16);
    let mut acc = Val::Zero;
    for k in 0..len {
        let treg = env.read_vec(VecReg::from_bits(u32::from(vn.index() + k) & 31), ty);
        let shifted = if k == 0 {
            idx
        } else {
            let off = splat_b8(env, ty, i64::from(k) * 16);
            env.ir.binop(BinOp::Sub, ty, idx, off)
        };
        let oob = env.ir.icmp(Icmp::Uge, ty, shifted, sixteen);
        let oob_mask = env.ir.emit_val(format_args!("sext <16 x i1> {oob} to {ty}"));
        let ctrl = env.ir.binop(BinOp::Or, ty, shifted, oob_mask);
        let part = env.ir.emit_val(format_args!(
            "call <16 x i8> @__xpatch_pshufb(<16 x i8> {treg}, <16 x i8> {ctrl})"
        ));
        acc = if k == 0 { part } else { env.ir.binop(BinOp::Or, ty, acc, part) };
    }
    let out = if tbx {
        let limit = splat_b8(env, ty, i64::from(len) * 16);
        let in_range = env.ir.icmp(Icmp::Ult, ty, idx, limit);
        env.ir.emit_val(format_args!("select <16 x i1> {in_range}, {ty} {acc}, {ty} {fallback}"))
    } else {
        acc
    };
    write_arranged(env, vd, ty, out, q);
}

fn splat_b8(env: &mut LiftEnv, ty: IrType, v: i64) -> Val {
    let lane = env.ir.insert_lane(ty, Val::Poison, v, 0);
    env.ir.shuffle(ty, lane, Val::Poison, &[0; 16])
}

fn read_gp_lane(env: &mut LiftEnv, lane: LaneSize, rn: Reg) -> Val {
    let raw = env.read_gp(rn, Width::X64);
    env.ir.cast(Cast::Trunc, IrType::I64, raw, IrType::from_lane(lane))
}
