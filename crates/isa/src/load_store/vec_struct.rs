use arm64::bits::{RM, RN, bit, field};
use arm64::{Arrangement, Encoding, LaneSize, Reg, SpReg, VecReg, Width};
use ir::ops::{BinOp, Cast};
use ir::{IrType, LiftEnv, MemAccess, Val};

const MULTI_NO_OFF: Encoding = Encoding::new("0 . 0011000 . 000000 ...... ..........");
const MULTI_POST: Encoding = Encoding::new("0 . 0011001 . 0 ..... ...... ..........");
const SINGLE_NO_OFF: Encoding = Encoding::new("0 . 0011010 .. 00000 ...... ..........");
const SINGLE_POST: Encoding = Encoding::new("0 . 0011011 .. ..... ...... ..........");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VecStructKind {
    Multi { nregs: u8, stride: u8, q: bool },
    Single { nregs: u8, index: u8 },
    Replicate { nregs: u8, q: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostInc {
    None,
    Imm,
    Reg(Reg),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VecStruct {
    pub load: bool,
    pub kind: VecStructKind,
    pub lane: LaneSize,
    pub vt: VecReg,
    pub rn: SpReg,
    pub post: PostInc,
}

pub fn decode(word: u32) -> Option<VecStruct> {
    if MULTI_NO_OFF.matches(word) || MULTI_POST.matches(word) {
        return decode_multi(word, MULTI_POST.matches(word));
    }
    if SINGLE_NO_OFF.matches(word) || SINGLE_POST.matches(word) {
        return decode_single_or_rep(word, SINGLE_POST.matches(word));
    }
    None
}

fn decode_multi(word: u32, is_post: bool) -> Option<VecStruct> {
    let q = bit(word, 30);
    let load = bit(word, 22);
    let size = field(word, 10, 2);
    let (nregs, stride) = match field(word, 12, 4) {
        0b0000 => (4, 4),
        0b0010 => (4, 1),
        0b0100 => (3, 3),
        0b0110 => (3, 1),
        0b0111 => (1, 1),
        0b1000 => (2, 2),
        0b1010 => (2, 1),
        _ => return None,
    };
    if !q && size == 3 && stride > 1 {
        return None;
    }
    Some(VecStruct {
        load,
        kind: VecStructKind::Multi { nregs, stride, q },
        lane: LaneSize::from_bits(size),
        vt: VecReg::from_bits(word),
        rn: SpReg::from_bits(word >> RN),
        post: decode_post(word, is_post),
    })
}

fn decode_single_or_rep(word: u32, is_post: bool) -> Option<VecStruct> {
    let q = bit(word, 30);
    let load = bit(word, 22);
    let r = u8::from(bit(word, 21));
    let scale = field(word, 14, 2);
    let op_lo = u8::from(bit(word, 13));
    let s = u8::from(bit(word, 12));
    let size = field(word, 10, 2);
    let nregs = ((op_lo << 1) | r) + 1;
    let vt = VecReg::from_bits(word);
    let rn = SpReg::from_bits(word >> RN);
    let post = decode_post(word, is_post);
    if scale == 3 {
        if !load || s != 0 {
            return None;
        }
        return Some(VecStruct {
            load: true,
            kind: VecStructKind::Replicate { nregs, q },
            lane: LaneSize::from_bits(size),
            vt,
            rn,
            post,
        });
    }
    let (lane, index) = match scale {
        0 => (LaneSize::B8, (u8::from(q) << 3) | (s << 2) | (size as u8)),
        1 if (size & 1) == 0 => {
            (LaneSize::H16, (u8::from(q) << 2) | (s << 1) | ((size >> 1) as u8))
        }
        2 if size == 0 => (LaneSize::S32, (u8::from(q) << 1) | s),
        2 if size == 1 && s == 0 => (LaneSize::D64, u8::from(q)),
        _ => return None,
    };
    Some(VecStruct { load, kind: VecStructKind::Single { nregs, index }, lane, vt, rn, post })
}

fn decode_post(word: u32, is_post: bool) -> PostInc {
    if !is_post {
        return PostInc::None;
    }
    let rm = Reg::from_bits(word >> RM);
    if rm.is_zero() { PostInc::Imm } else { PostInc::Reg(rm) }
}

pub fn lift(insn: VecStruct, env: &mut LiftEnv) {
    let base = env.read_sp_or_gp(insn.rn, Width::X64);
    if insn.rn.is_sp() {
        env.trace.sp.escapes = true;
    }
    let total_bytes = match insn.kind {
        VecStructKind::Multi { nregs, stride, q } => {
            note_transfer(env, insn, nregs);
            lift_multi(env, insn, base, nregs, stride, q);
            u64::from(nregs) * if q { 16 } else { 8 }
        }
        VecStructKind::Single { nregs, index } => {
            lift_single(env, insn, base, nregs, index);
            u64::from(nregs) * u64::from(insn.lane.bytes())
        }
        VecStructKind::Replicate { nregs, q } => {
            lift_replicate(env, insn, base, nregs, q);
            u64::from(nregs) * u64::from(insn.lane.bytes())
        }
    };
    match insn.post {
        PostInc::None => {}
        PostInc::Imm => {
            let nb = env.ir.binop(BinOp::Add, IrType::I64, base, total_bytes as i64);
            env.write_sp_or_gp(insn.rn, Width::X64, nb);
            if insn.rn.is_sp() {
                env.trace.sp.delta = Some(total_bytes as i64);
            }
        }
        PostInc::Reg(rm) => {
            let delta = env.read_gp(rm, Width::X64);
            let nb = env.ir.binop(BinOp::Add, IrType::I64, base, delta);
            env.write_sp_or_gp(insn.rn, Width::X64, nb);
        }
    }
}

/// Assembly saves several registers at once.
fn note_transfer(env: &mut LiftEnv, insn: VecStruct, nregs: u8) {
    if insn.rn.is_sp() {
        let sp = &mut env.trace.sp;
        let regs = if insn.load { &mut sp.restored } else { &mut sp.spilled };
        for i in 0..nregs {
            regs.insert(VecReg::from_bits(u32::from(insn.vt.index() + i) & 31));
        }
    }
}

fn lift_multi(env: &mut LiftEnv, insn: VecStruct, base: Val, nregs: u8, stride: u8, q: bool) {
    let arr = Arrangement { lane: insn.lane, q };
    if insn.load {
        lift_multi_load(env, insn, base, nregs, stride, arr);
    } else {
        lift_multi_store(env, insn, base, nregs, stride, arr);
    }
}

fn lift_multi_load(
    env: &mut LiftEnv,
    insn: VecStruct,
    base: Val,
    nregs: u8,
    stride: u8,
    arr: Arrangement,
) {
    let chunk_bytes: i64 = if arr.q { 16 } else { 8 };
    let chunk_ty = IrType::vec_int(arr);
    let chunks: Vec<Val> = (0..nregs)
        .map(|k| {
            let addr = env.ir.binop(BinOp::Add, IrType::I64, base, i64::from(k) * chunk_bytes);
            let ptr = env.ir.int_to_ptr(addr);
            env.guest_load(chunk_ty, ptr, MemAccess::Shared)
        })
        .collect();
    let vals = if stride == 1 { chunks } else { deinterleave(env, chunk_ty, arr.lanes(), &chunks) };
    for (r, val) in vals.into_iter().enumerate() {
        let reg = VecReg::from_bits(u32::from(insn.vt.index() + r as u8) & 31);
        if arr.q {
            let raw = env.ir.cast(Cast::Bitcast, chunk_ty, val, IrType::V128);
            env.write_vec(reg, IrType::V128, raw);
        } else {
            let low = env.ir.cast(Cast::Bitcast, chunk_ty, val, IrType::I64);
            env.write_vec_low(reg, low);
        }
    }
}

fn lift_multi_store(
    env: &mut LiftEnv,
    insn: VecStruct,
    base: Val,
    nregs: u8,
    stride: u8,
    arr: Arrangement,
) {
    let chunk_bytes: i64 = if arr.q { 16 } else { 8 };
    let chunk_ty = IrType::vec_int(arr);
    let regs: Vec<Val> = (0..nregs)
        .map(|r| {
            let reg = VecReg::from_bits(u32::from(insn.vt.index() + r) & 31);
            if arr.q {
                env.read_vec(reg, chunk_ty)
            } else {
                let low = env.read_vec_low(reg);
                env.ir.cast(Cast::Bitcast, IrType::I64, low, chunk_ty)
            }
        })
        .collect();
    let chunks = if stride == 1 { regs } else { interleave(env, chunk_ty, arr.lanes(), &regs) };
    for (k, chunk) in chunks.into_iter().enumerate() {
        let addr = env.ir.binop(BinOp::Add, IrType::I64, base, (k as i64) * chunk_bytes);
        let ptr = env.ir.int_to_ptr(addr);
        env.guest_store(chunk_ty, chunk, ptr, MemAccess::Shared);
    }
}

fn deinterleave(env: &mut LiftEnv, ty: IrType, l: u8, chunks: &[Val]) -> Vec<Val> {
    let n = chunks.len() as u8;
    if n == 2 {
        return (0..2u8)
            .map(|r| {
                let idx: Vec<u8> = (0..l).map(|i| i * 2 + r).collect();
                env.ir.shuffle(ty, chunks[0], chunks[1], &idx)
            })
            .collect();
    }
    let IrType::Vec(_, scalar) = ty else { return chunks.to_vec() };
    let wide_ty = IrType::Vec(2 * l, scalar);
    let cat01: Vec<u8> = (0..2 * l).collect();
    let c01 = env.ir.shuffle(ty, chunks[0], chunks[1], &cat01);
    let c23 = if n == 3 {
        let pad: Vec<u8> = (0..l).chain(0..l).collect();
        env.ir.shuffle(ty, chunks[2], Val::Poison, &pad)
    } else {
        env.ir.shuffle(ty, chunks[2], chunks[3], &cat01)
    };
    (0..n)
        .map(|r| {
            let idx: Vec<u8> = (0..l).map(|i| i * n + r).collect();
            env.ir.shuffle(wide_ty, c01, c23, &idx)
        })
        .collect()
}

fn interleave(env: &mut LiftEnv, ty: IrType, l: u8, regs: &[Val]) -> Vec<Val> {
    let n = regs.len() as u8;
    if n == 2 {
        return (0..2u8)
            .map(|k| {
                let base = k * l;
                let idx: Vec<u8> = (0..l)
                    .map(|p| {
                        let pos = base + p;
                        (pos % 2) * l + (pos / 2)
                    })
                    .collect();
                env.ir.shuffle(ty, regs[0], regs[1], &idx)
            })
            .collect();
    }
    let IrType::Vec(_, scalar) = ty else { return regs.to_vec() };
    let wide_ty = IrType::Vec(2 * l, scalar);
    let cat01: Vec<u8> = (0..2 * l).collect();
    let r01 = env.ir.shuffle(ty, regs[0], regs[1], &cat01);
    let r23 = if n == 3 {
        let pad: Vec<u8> = (0..l).chain(0..l).collect();
        env.ir.shuffle(ty, regs[2], Val::Poison, &pad)
    } else {
        env.ir.shuffle(ty, regs[2], regs[3], &cat01)
    };
    (0..n)
        .map(|k| {
            let base = k * l;
            let idx: Vec<u8> = (0..l)
                .map(|p| {
                    let pos = base + p;
                    (pos % n) * l + (pos / n)
                })
                .collect();
            env.ir.shuffle(wide_ty, r01, r23, &idx)
        })
        .collect()
}

fn lift_single(env: &mut LiftEnv, insn: VecStruct, base: Val, nregs: u8, index: u8) {
    let vty = IrType::vec_int(Arrangement::full(insn.lane));
    let ety = IrType::from_lane(insn.lane);
    let ebytes = u64::from(insn.lane.bytes());
    for r in 0..nregs {
        let reg = VecReg::from_bits(u32::from(insn.vt.index() + r) & 31);
        let addr = env.ir.binop(BinOp::Add, IrType::I64, base, (u64::from(r) * ebytes) as i64);
        let ptr = env.ir.int_to_ptr(addr);
        if insn.load {
            let old = env.read_vec(reg, vty);
            let elem = env.guest_load(ety, ptr, MemAccess::Shared);
            let out = env.ir.insert_lane(vty, old, elem, index);
            env.write_vec(reg, vty, out);
        } else {
            let cur = env.read_vec(reg, vty);
            let elem = env.ir.extract_lane(vty, cur, index);
            env.guest_store(ety, elem, ptr, MemAccess::Shared);
        }
    }
}

fn lift_replicate(env: &mut LiftEnv, insn: VecStruct, base: Val, nregs: u8, q: bool) {
    let full = Arrangement::full(insn.lane);
    let vty = IrType::vec_int(full);
    let ety = IrType::from_lane(insn.lane);
    let ebytes = u64::from(insn.lane.bytes());
    for r in 0..nregs {
        let reg = VecReg::from_bits(u32::from(insn.vt.index() + r) & 31);
        let addr = env.ir.binop(BinOp::Add, IrType::I64, base, (u64::from(r) * ebytes) as i64);
        let ptr = env.ir.int_to_ptr(addr);
        let elem = env.guest_load(ety, ptr, MemAccess::Shared);
        let v0 = env.ir.insert_lane(vty, Val::Poison, elem, 0);
        let splat = env.ir.shuffle(vty, v0, Val::Poison, &vec![0; full.lanes().into()]);
        let raw = env.ir.cast(Cast::Bitcast, vty, splat, IrType::V128);
        let out = if q { raw } else { env.ir.insert_lane(IrType::V128, raw, 0, 1) };
        env.write_vec(reg, IrType::V128, out);
    }
}
