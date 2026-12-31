use super::SimdOp;
use super::lift::{write_arranged, write_result};
use super::lift_dot_complex::{DotComplexRegs, lift_dot};
use arm64::bits::{RM, RN, bit, field};
use arm64::{Encoding, VecReg};
use ir::ops::{BinOp, Cast};
use ir::{IrType, LiftEnv, ScalarTy, Val};

const SAME_EXTRA: Encoding = Encoding::new("0 .. 01110 .. 0 ..... 1 .... 1 ..........");
const BY_ELEMENT: Encoding = Encoding::new("0 .. 01111 .. .. .... 1111 . 0 ..........");
const BFCVTN: Encoding = Encoding::new("0 . 001110 10 1 00001 011010 ..........");
const BFCVT: Encoding = Encoding::new("00011110 01 1 000110 10000 ..........");

const V8I8: IrType = IrType::Vec(8, ScalarTy::I8);
const V16I8: IrType = IrType::Vec(16, ScalarTy::I8);
const V8I16: IrType = IrType::Vec(8, ScalarTy::I16);
const V4I32: IrType = IrType::Vec(4, ScalarTy::I32);
const V4F32: IrType = IrType::Vec(4, ScalarTy::F32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MixedOp {
    Dot { signed: [bool; 2], q: bool },
    IntMatrix { signed: [bool; 2] },
    BfDot { q: bool },
    BfMatrix,
    BfMlal { top: bool },
    BfNarrow { high: bool },
    BfScalarNarrow,
}

pub(super) fn decode(word: u32) -> Option<SimdOp> {
    let (q, u, size) = (bit(word, 30), bit(word, 29), field(word, 22, 2));
    let mut vm = field(word, RM, 5);
    let mut index = None;
    let op = if SAME_EXTRA.matches(word) {
        match (q, u, size, field(word, 11, 4)) {
            (_, false, 2, 0b0011) => MixedOp::Dot { signed: [false, true], q },
            (true, false, 2, 0b0100) => MixedOp::IntMatrix { signed: [true, true] },
            (true, true, 2, 0b0100) => MixedOp::IntMatrix { signed: [false, false] },
            (true, false, 2, 0b0101) => MixedOp::IntMatrix { signed: [false, true] },
            (_, true, 1, 0b1111) => MixedOp::BfDot { q },
            (true, true, 1, 0b1101) => MixedOp::BfMatrix,
            (_, true, 3, 0b1111) => MixedOp::BfMlal { top: q },
            _ => return None,
        }
    } else if BY_ELEMENT.matches(word) && !u {
        let (high, low) = (field(word, 11, 1), field(word, 21, 1));
        index = Some((high << 1 | low) as u8);
        match size {
            0 => MixedOp::Dot { signed: [true, false], q },
            1 => MixedOp::BfDot { q },
            2 => MixedOp::Dot { signed: [false, true], q },
            _ => {
                index = Some((high << 2 | low << 1 | field(word, 20, 1)) as u8);
                vm &= 0xf;
                MixedOp::BfMlal { top: q }
            }
        }
    } else if BFCVTN.matches(word) {
        MixedOp::BfNarrow { high: q }
    } else if BFCVT.matches(word) {
        MixedOp::BfScalarNarrow
    } else {
        return None;
    };
    let (vd, vn, vm) =
        (VecReg::from_bits(word), VecReg::from_bits(word >> RN), VecReg::from_bits(vm));
    Some(SimdOp::Mixed { op, index, vd, vn, vm })
}

pub(super) fn lift(env: &mut LiftEnv, op: MixedOp, index: Option<u8>, r: DotComplexRegs) {
    match op {
        MixedOp::Dot { signed, q } => lift_dot(env, signed, q, index, r),
        MixedOp::IntMatrix { signed } => lift_int_matrix(env, signed, r),
        MixedOp::BfDot { q } => lift_bf_dot(env, q, index, r),
        MixedOp::BfMatrix => lift_bf_matrix(env, r),
        MixedOp::BfMlal { top } => lift_bf_mlal(env, top, index, r),
        MixedOp::BfNarrow { high } => lift_bf_narrow(env, high, r),
        MixedOp::BfScalarNarrow => {
            let value = env.read_vec(r.vn, V4I32);
            let half = narrow_lane(env, value, 0);
            let out = env.ir.insert_lane(V8I16, Val::Zero, half, 0);
            write_result(env, r.vd, V8I16, out, true, true);
        }
    }
}

fn lift_int_matrix(env: &mut LiftEnv, signed: [bool; 2], r: DotComplexRegs) {
    let wide = IrType::Vec(8, ScalarTy::I32);
    let [n, m] = [(r.vn, signed[0]), (r.vm, signed[1])].map(|(reg, signed)| {
        let bytes = env.read_vec(reg, V16I8);
        [0u8, 8].map(|start| {
            let lanes: Vec<u8> = (start..start + 8).collect();
            let row = env.ir.shuffle(V16I8, bytes, Val::Poison, &lanes);
            env.ir.cast(if signed { Cast::Sext } else { Cast::Zext }, V8I8, row, wide)
        })
    });
    let mut out = env.read_vec(r.vd, V4I32);
    for lane in 0..4u8 {
        let (row, column) = (n[usize::from(lane / 2)], m[usize::from(lane % 2)]);
        let products = env.ir.binop(BinOp::Mul, wide, row, column);
        let sum = env
            .ir
            .emit_val(format_args!("call i32 @llvm.vector.reduce.add.v8i32(<8 x i32> {products})"));
        let acc = env.ir.extract_lane(V4I32, out, lane);
        let total = env.ir.binop(BinOp::Add, IrType::I32, acc, sum);
        out = env.ir.insert_lane(V4I32, out, total, lane);
    }
    env.write_vec(r.vd, V4I32, out);
}

/// The number of a pair of bfloat lanes in each source.
struct Pairs {
    n: u8,
    m: u8,
}

fn bf_dot_lane(env: &mut LiftEnv, acc: Val, n: Val, m: Val, pairs: Pairs) -> Val {
    let [a0, a1] = [0, 1].map(|k| env.ir.extract_lane(V8I16, n, 2 * pairs.n + k));
    let [b0, b1] = [0, 1].map(|k| env.ir.extract_lane(V8I16, m, 2 * pairs.m + k));
    env.ir.emit_val(format_args!(
        "call float @__xpatch_bfdot(float {acc}, i16 {a0}, i16 {b0}, i16 {a1}, i16 {b1})"
    ))
}

fn lift_bf_dot(env: &mut LiftEnv, q: bool, index: Option<u8>, r: DotComplexRegs) {
    let (n, m) = (env.read_vec(r.vn, V8I16), env.read_vec(r.vm, V8I16));
    let mut out = env.read_vec(r.vd, V4F32);
    for lane in 0..if q { 4 } else { 2 } {
        let acc = env.ir.extract_lane(V4F32, out, lane);
        let pairs = Pairs { n: lane, m: index.unwrap_or(lane) };
        let sum = bf_dot_lane(env, acc, n, m, pairs);
        out = env.ir.insert_lane(V4F32, out, sum, lane);
    }
    write_arranged(env, r.vd, V4F32, out, q);
}

fn lift_bf_matrix(env: &mut LiftEnv, r: DotComplexRegs) {
    let (n, m) = (env.read_vec(r.vn, V8I16), env.read_vec(r.vm, V8I16));
    let mut out = env.read_vec(r.vd, V4F32);
    for lane in 0..4u8 {
        let mut sum = env.ir.extract_lane(V4F32, out, lane);
        for k in 0..2 {
            let pairs = Pairs { n: lane / 2 * 2 + k, m: lane % 2 * 2 + k };
            sum = bf_dot_lane(env, sum, n, m, pairs);
        }
        out = env.ir.insert_lane(V4F32, out, sum, lane);
    }
    env.write_vec(r.vd, V4F32, out);
}

fn lift_bf_mlal(env: &mut LiftEnv, top: bool, index: Option<u8>, r: DotComplexRegs) {
    let (n, m) = (env.read_vec(r.vn, V8I16), env.read_vec(r.vm, V8I16));
    let mut out = env.read_vec(r.vd, V4F32);
    for lane in 0..4u8 {
        let source = 2 * lane + u8::from(top);
        let [a, b] = [(n, source), (m, index.unwrap_or(source))].map(|(v, i)| {
            let half = env.ir.extract_lane(V8I16, v, i);
            let wide = env.ir.cast(Cast::Zext, IrType::I16, half, IrType::I32);
            let bits = env.ir.binop(BinOp::Shl, IrType::I32, wide, 16);
            env.ir.cast(Cast::Bitcast, IrType::I32, bits, IrType::F32)
        });
        let acc = env.ir.extract_lane(V4F32, out, lane);
        let sum = env.ir.fma(IrType::F32, a, b, acc);
        out = env.ir.insert_lane(V4F32, out, sum, lane);
    }
    env.write_vec(r.vd, V4F32, out);
}

fn narrow_lane(env: &mut LiftEnv, singles: Val, lane: u8) -> Val {
    let bits = env.ir.extract_lane(V4I32, singles, lane);
    env.ir.emit_val(format_args!("call i16 @__xpatch_bfcvt(i32 {bits})"))
}

fn lift_bf_narrow(env: &mut LiftEnv, high: bool, r: DotComplexRegs) {
    let singles = env.read_vec(r.vn, V4I32);
    let mut out = if high { env.read_vec(r.vd, V8I16) } else { Val::Zero };
    for lane in 0..4 {
        let half = narrow_lane(env, singles, lane);
        out = env.ir.insert_lane(V8I16, out, half, lane + if high { 4 } else { 0 });
    }
    env.write_vec(r.vd, V8I16, out);
}
