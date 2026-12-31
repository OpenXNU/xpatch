use super::{NarrowOp, RegShift, ShiftImmOp, SimdOp, VecBinOp, VecUnaryOp};
use arm64::bits::{RM, RN, bit, field};
use arm64::{Arrangement, Encoding, LaneSize, VecReg};

const SAME_FP16: Encoding = Encoding::new("0 .. 01110 . 10 ..... 00 ... 1 ..........");
const SCALAR_SAME_FP16: Encoding = Encoding::new("01 . 11110 . 10 ..... 00 ... 1 ..........");
const SCALAR_SAME: Encoding = Encoding::new("01 . 11110 .. 1 .......... 1 ..........");
const MISC_FP16: Encoding = Encoding::new("0 .. 01110 . 111100 ..... 10 ..........");
const SCALAR_MISC_FP16: Encoding = Encoding::new("01 . 11110 . 111100 ..... 10 ..........");
const SCALAR_MISC: Encoding = Encoding::new("01 . 11110 .. 10000 ..... 10 ..........");
const SCALAR_SHIFT_IMM: Encoding = Encoding::new("01 . 111110 ....... ..... 1 ..........");

pub(super) fn decode_scalar_fp16(word: u32) -> Option<SimdOp> {
    decode_same_fp16(word)
        .or_else(|| decode_scalar_same(word))
        .or_else(|| decode_misc_fp16(word))
        .or_else(|| decode_scalar_misc(word))
        .or_else(|| decode_scalar_shift_imm(word))
}

fn decode_same_fp16(word: u32) -> Option<SimdOp> {
    let scalar = if SCALAR_SAME_FP16.matches(word) {
        true
    } else if SAME_FP16.matches(word) {
        false
    } else {
        return None;
    };
    let q = if scalar { true } else { bit(word, 30) };
    let u = bit(word, 29);
    let a = bit(word, 23);
    let op3 = field(word, 11, 3);
    let op = match (u, a, op3) {
        (false, false, 0) if !scalar => VecBinOp::FmaxNm,
        (false, true, 0) if !scalar => VecBinOp::FminNm,
        (false, false, 1) if !scalar => VecBinOp::Fmla,
        (false, true, 1) if !scalar => VecBinOp::Fmls,
        (false, false, 2) if !scalar => VecBinOp::Fadd,
        (false, true, 2) if !scalar => VecBinOp::Fsub,
        (false, false, 3) => VecBinOp::Fmulx,
        (false, false, 4) => VecBinOp::Fcmeq,
        (false, false, 6) if !scalar => VecBinOp::Fmax,
        (false, true, 6) if !scalar => VecBinOp::Fmin,
        (false, false, 7) => VecBinOp::Frecps,
        (false, true, 7) => VecBinOp::Frsqrts,
        (true, false, 0) if !scalar => VecBinOp::FmaxNmp,
        (true, true, 0) if !scalar => VecBinOp::FminNmp,
        (true, false, 2) if !scalar => VecBinOp::Faddp,
        (true, true, 2) => VecBinOp::Fabd,
        (true, false, 3) if !scalar => VecBinOp::Fmul,
        (true, false, 4) => VecBinOp::Fcmge,
        (true, true, 4) => VecBinOp::Fcmgt,
        (true, false, 5) => VecBinOp::Facge,
        (true, true, 5) => VecBinOp::Facgt,
        (true, false, 6) if !scalar => VecBinOp::Fmaxp,
        (true, true, 6) if !scalar => VecBinOp::Fminp,
        (true, false, 7) if !scalar => VecBinOp::Fdiv,
        _ => return None,
    };
    Some(SimdOp::Bin {
        op,
        arr: Arrangement { lane: LaneSize::H16, q },
        scalar,
        vd: VecReg::from_bits(word),
        vn: VecReg::from_bits(word >> RN),
        vm: VecReg::from_bits(word >> RM),
    })
}

fn decode_scalar_same(word: u32) -> Option<SimdOp> {
    if !SCALAR_SAME.matches(word) {
        return None;
    }
    let u = bit(word, 29);
    let size = field(word, 22, 2);
    let opcode = field(word, 11, 5);
    let (vd, vn, vm) =
        (VecReg::from_bits(word), VecReg::from_bits(word >> RN), VecReg::from_bits(word >> RM));
    if matches!(opcode, 0b01000..=0b01011) {
        let saturating = (opcode & 1) != 0;
        let rounding = (opcode & 2) != 0;
        if !saturating && size != 3 {
            return None;
        }
        return Some(SimdOp::Shift(RegShift {
            signed: !u,
            rounding,
            saturating,
            scalar: true,
            arr: Arrangement::full(LaneSize::from_bits(size)),
            vd,
            vn,
            vm,
        }));
    }
    let (op, lane) = decode_scalar_same_int(u, size, opcode)
        .or_else(|| decode_scalar_same_fp(u, size, opcode))?;
    Some(SimdOp::Bin { op, arr: Arrangement::full(lane), scalar: true, vd, vn, vm })
}

fn decode_scalar_same_int(u: bool, size: u32, opcode: u32) -> Option<(VecBinOp, LaneSize)> {
    let lane = LaneSize::from_bits(size);
    let is_d = size == 3;
    let op = match (u, opcode) {
        (false, 0b00001) => VecBinOp::Sqadd,
        (true, 0b00001) => VecBinOp::Uqadd,
        (false, 0b00101) => VecBinOp::Sqsub,
        (true, 0b00101) => VecBinOp::Uqsub,
        (false, 0b00110) if is_d => VecBinOp::Cmgt,
        (false, 0b00111) if is_d => VecBinOp::Cmge,
        (true, 0b00110) if is_d => VecBinOp::Cmhi,
        (true, 0b00111) if is_d => VecBinOp::Cmhs,
        (false, 0b10000) if is_d => VecBinOp::Add,
        (true, 0b10000) if is_d => VecBinOp::Sub,
        (false, 0b10001) if is_d => VecBinOp::Cmtst,
        (true, 0b10001) if is_d => VecBinOp::Cmeq,
        (false, 0b10110) if matches!(size, 1 | 2) => VecBinOp::Sqdmulh,
        (true, 0b10110) if matches!(size, 1 | 2) => VecBinOp::Sqrdmulh,
        _ => return None,
    };
    Some((op, lane))
}

fn decode_scalar_same_fp(u: bool, size: u32, opcode: u32) -> Option<(VecBinOp, LaneSize)> {
    let sz_hi = (size >> 1) != 0;
    let lane = if (size & 1) == 0 { LaneSize::S32 } else { LaneSize::D64 };
    let op = match (u, sz_hi, opcode) {
        (false, false, 0b11011) => VecBinOp::Fmulx,
        (false, false, 0b11100) => VecBinOp::Fcmeq,
        (false, false, 0b11111) => VecBinOp::Frecps,
        (false, true, 0b11111) => VecBinOp::Frsqrts,
        (true, true, 0b11010) => VecBinOp::Fabd,
        (true, false, 0b11100) => VecBinOp::Fcmge,
        (true, true, 0b11100) => VecBinOp::Fcmgt,
        (true, false, 0b11101) => VecBinOp::Facge,
        (true, true, 0b11101) => VecBinOp::Facgt,
        _ => return None,
    };
    Some((op, lane))
}

fn decode_misc_fp16(word: u32) -> Option<SimdOp> {
    let scalar = if SCALAR_MISC_FP16.matches(word) {
        true
    } else if MISC_FP16.matches(word) {
        false
    } else {
        return None;
    };
    let q = if scalar { true } else { bit(word, 30) };
    let u = bit(word, 29);
    let a = bit(word, 23);
    let opcode = field(word, 12, 5);
    let op = decode_misc_fp_op(u, a, opcode, scalar)?;
    Some(SimdOp::Unary {
        op,
        arr: Arrangement { lane: LaneSize::H16, q },
        scalar,
        vd: VecReg::from_bits(word),
        vn: VecReg::from_bits(word >> RN),
    })
}

fn decode_scalar_misc(word: u32) -> Option<SimdOp> {
    if !SCALAR_MISC.matches(word) {
        return None;
    }
    let u = bit(word, 29);
    let size = field(word, 22, 2);
    let opcode = field(word, 12, 5);
    let (vd, vn) = (VecReg::from_bits(word), VecReg::from_bits(word >> RN));
    if let Some(narrow) = match (u, opcode) {
        (false, 0b10100) if size <= 2 => Some(NarrowOp::Sqxtn),
        (true, 0b10100) if size <= 2 => Some(NarrowOp::Uqxtn),
        (true, 0b10010) if size <= 2 => Some(NarrowOp::Sqxtun),
        (true, 0b10110) if size == 1 => Some(NarrowOp::Fcvtxn),
        _ => None,
    } {
        let dst_lane =
            if narrow == NarrowOp::Fcvtxn { LaneSize::S32 } else { LaneSize::from_bits(size) };
        return Some(SimdOp::Narrow { op: narrow, dst_lane, high: false, scalar: true, vd, vn });
    }
    let (op, lane) = decode_scalar_misc_int(u, size, opcode).or_else(|| {
        let sz_hi = (size >> 1) != 0;
        let lane = if (size & 1) == 0 { LaneSize::S32 } else { LaneSize::D64 };
        Some((decode_misc_fp_op(u, sz_hi, opcode, true)?, lane))
    })?;
    Some(SimdOp::Unary { op, arr: Arrangement::full(lane), scalar: true, vd, vn })
}

fn decode_scalar_misc_int(u: bool, size: u32, opcode: u32) -> Option<(VecUnaryOp, LaneSize)> {
    let lane = LaneSize::from_bits(size);
    let is_d = size == 3;
    let op = match (u, opcode) {
        (false, 0b00011) => VecUnaryOp::Suqadd,
        (true, 0b00011) => VecUnaryOp::Usqadd,
        (false, 0b00111) => VecUnaryOp::Sqabs,
        (true, 0b00111) => VecUnaryOp::Sqneg,
        (false, 0b01000) if is_d => VecUnaryOp::Cmgt0,
        (true, 0b01000) if is_d => VecUnaryOp::Cmge0,
        (false, 0b01001) if is_d => VecUnaryOp::Cmeq0,
        (true, 0b01001) if is_d => VecUnaryOp::Cmle0,
        (false, 0b01010) if is_d => VecUnaryOp::Cmlt0,
        (false, 0b01011) if is_d => VecUnaryOp::Abs,
        (true, 0b01011) if is_d => VecUnaryOp::Neg,
        _ => return None,
    };
    Some((op, lane))
}

pub(super) fn decode_misc_fp_op(
    u: bool,
    sz_hi: bool,
    opcode: u32,
    scalar: bool,
) -> Option<VecUnaryOp> {
    let op = match (u, sz_hi, opcode) {
        (false, true, 0b01100) => VecUnaryOp::Fcmgt0,
        (true, true, 0b01100) => VecUnaryOp::Fcmge0,
        (false, true, 0b01101) => VecUnaryOp::Fcmeq0,
        (true, true, 0b01101) => VecUnaryOp::Fcmle0,
        (false, true, 0b01110) => VecUnaryOp::Fcmlt0,
        (false, true, 0b01111) if !scalar => VecUnaryOp::Fabs,
        (true, true, 0b01111) if !scalar => VecUnaryOp::Fneg,
        (false, false, 0b11000) if !scalar => VecUnaryOp::Frintn,
        (false, true, 0b11000) if !scalar => VecUnaryOp::Frintp,
        (false, false, 0b11001) if !scalar => VecUnaryOp::Frintm,
        (false, true, 0b11001) if !scalar => VecUnaryOp::Frintz,
        (true, false, 0b11000) if !scalar => VecUnaryOp::Frinta,
        (true, false, 0b11001) if !scalar => VecUnaryOp::Frintx,
        (true, true, 0b11001) if !scalar => VecUnaryOp::Frinti,
        (false, false, 0b11010) => VecUnaryOp::Fcvtns,
        (true, false, 0b11010) => VecUnaryOp::Fcvtnu,
        (false, true, 0b11010) => VecUnaryOp::Fcvtps,
        (true, true, 0b11010) => VecUnaryOp::Fcvtpu,
        (false, false, 0b11011) => VecUnaryOp::Fcvtms,
        (true, false, 0b11011) => VecUnaryOp::Fcvtmu,
        (false, true, 0b11011) => VecUnaryOp::Fcvtzs,
        (true, true, 0b11011) => VecUnaryOp::Fcvtzu,
        (false, false, 0b11100) => VecUnaryOp::Fcvtas,
        (true, false, 0b11100) => VecUnaryOp::Fcvtau,
        (false, false, 0b11101) => VecUnaryOp::Scvtf,
        (true, false, 0b11101) => VecUnaryOp::Ucvtf,
        (false, true, 0b11101) => VecUnaryOp::Frecpe,
        (true, true, 0b11101) => VecUnaryOp::Frsqrte,
        (false, true, 0b11111) if scalar => VecUnaryOp::Frecpx,
        (true, true, 0b11111) if !scalar => VecUnaryOp::Fsqrt,
        _ => return None,
    };
    Some(op)
}

fn decode_scalar_shift_imm(word: u32) -> Option<SimdOp> {
    if !SCALAR_SHIFT_IMM.matches(word) {
        return None;
    }
    let u = bit(word, 29);
    let immh = field(word, 19, 4);
    let immb = field(word, 16, 3);
    if immh == 0 {
        return None;
    }
    let opcode = field(word, 11, 5);
    let esize_idx = 31 - immh.leading_zeros();
    let lane = LaneSize::from_bits(esize_idx);
    let right = ((lane.bits() * 2) - ((immh << 3) | immb)) as u8;
    let left = (((immh << 3) | immb) - lane.bits()) as u8;
    let is_d = lane == LaneSize::D64;
    let is_narrow = matches!(opcode, 0b10000..=0b10011);
    if is_narrow && is_d {
        return None;
    }
    let (op, shift) = match (u, opcode) {
        (false, 0b00000) if is_d => (ShiftImmOp::Sshr, right),
        (true, 0b00000) if is_d => (ShiftImmOp::Ushr, right),
        (false, 0b00010) if is_d => (ShiftImmOp::Ssra, right),
        (true, 0b00010) if is_d => (ShiftImmOp::Usra, right),
        (false, 0b00100) if is_d => (ShiftImmOp::Srshr, right),
        (true, 0b00100) if is_d => (ShiftImmOp::Urshr, right),
        (false, 0b00110) if is_d => (ShiftImmOp::Srsra, right),
        (true, 0b00110) if is_d => (ShiftImmOp::Ursra, right),
        (true, 0b01000) if is_d => (ShiftImmOp::Sri, right),
        (false, 0b01010) if is_d => (ShiftImmOp::Shl, left),
        (true, 0b01010) if is_d => (ShiftImmOp::Sli, left),
        (true, 0b01100) => (ShiftImmOp::Sqshlu, left),
        (false, 0b01110) => (ShiftImmOp::Sqshl, left),
        (true, 0b01110) => (ShiftImmOp::Uqshl, left),
        (true, 0b10000) => (ShiftImmOp::Sqshrun { high: false, round: false }, right),
        (true, 0b10001) => (ShiftImmOp::Sqshrun { high: false, round: true }, right),
        (false, 0b10010) => (ShiftImmOp::Sqshrn { high: false, round: false }, right),
        (false, 0b10011) => (ShiftImmOp::Sqshrn { high: false, round: true }, right),
        (true, 0b10010) => (ShiftImmOp::Uqshrn { high: false, round: false }, right),
        (true, 0b10011) => (ShiftImmOp::Uqshrn { high: false, round: true }, right),
        (false, 0b11100) if lane != LaneSize::B8 => (ShiftImmOp::Scvtf, right),
        (true, 0b11100) if lane != LaneSize::B8 => (ShiftImmOp::Ucvtf, right),
        (false, 0b11111) if lane != LaneSize::B8 => (ShiftImmOp::Fcvtzs, right),
        (true, 0b11111) if lane != LaneSize::B8 => (ShiftImmOp::Fcvtzu, right),
        _ => return None,
    };
    Some(SimdOp::ShiftImm {
        op,
        arr: Arrangement::full(lane),
        scalar: true,
        shift,
        vd: VecReg::from_bits(word),
        vn: VecReg::from_bits(word >> RN),
    })
}
