use super::decode_crypto::decode_crypto;
use super::decode_elem::decode_by_elem;
use super::decode_imm_unary::{decode_across, decode_mod_imm, decode_shift_imm, decode_two_reg};
use super::decode_scalar_fp16::decode_scalar_fp16;
use super::{PermOp, RegShift, SimdOp, ThreeDiffOp, VecBinOp};
use arm64::bits::{RM, RN, bit, field};
use arm64::{Arrangement, DecodeError, Encoding, LaneSize, Reg, VecReg, Width};

const THREE_SAME: Encoding = Encoding::new("0 .. 01110 .. 1 .......... 1 ..........");
const DUP_ELEMENT: Encoding = Encoding::new("0 . 001110000 ..... 000001 ..........");
const DUP_SCALAR: Encoding = Encoding::new("01011110000 ..... 000001 ..........");
const DUP_GP: Encoding = Encoding::new("0 . 001110000 ..... 000011 ..........");
const SMOV: Encoding = Encoding::new("0 . 001110000 ..... 001011 ..........");
const UMOV: Encoding = Encoding::new("0 . 001110000 ..... 001111 ..........");
const INS_GP: Encoding = Encoding::new("01001110000 ..... 000111 ..........");
const INS_ELEMENT: Encoding = Encoding::new("01101110000 ..... 0 .... 1 ..........");
const PERMUTE: Encoding = Encoding::new("0 . 001110 .. 0 ..... 0 ... 10 ..........");
const EXT: Encoding = Encoding::new("0 . 101110000 ..... 0 .... 0 ..........");
const TBL_TBX: Encoding = Encoding::new("0 . 001110000 ..... 0 .. . 00 ..........");
const THREE_DIFF: Encoding = Encoding::new("0 .. 01110 .. 1 ..... .... 00 ..........");

pub fn decode(_addr: u64, word: u32) -> Result<Option<SimdOp>, DecodeError> {
    if let Some(op) = decode_mod_imm(word)
        .or_else(|| decode_three_same(word))
        .or_else(|| decode_copy(word))
        .or_else(|| decode_perm_ext_tbl(word))
        .or_else(|| decode_two_reg(word))
        .or_else(|| decode_across(word))
        .or_else(|| decode_shift_imm(word))
        .or_else(|| decode_by_elem(word))
        .or_else(|| decode_three_diff(word))
        .or_else(|| decode_scalar_fp16(word))
        .or_else(|| decode_crypto(word))
        .or_else(|| super::bf16_i8mm::decode(word))
    {
        return Ok(Some(op));
    }
    Ok(None)
}

fn decode_three_same(word: u32) -> Option<SimdOp> {
    if !THREE_SAME.matches(word) {
        return None;
    }
    let q = bit(word, 30);
    let u = bit(word, 29);
    let size = field(word, 22, 2);
    let opcode = field(word, 11, 5);
    let (vd, vn, vm) =
        (VecReg::from_bits(word), VecReg::from_bits(word >> RN), VecReg::from_bits(word >> RM));
    if matches!(opcode, 0b01000..=0b01011) {
        let lane = LaneSize::from_bits(size);
        return (!(!q && lane == LaneSize::D64)).then_some(SimdOp::Shift(RegShift {
            signed: !u,
            rounding: (opcode & 2) != 0,
            saturating: (opcode & 1) != 0,
            scalar: false,
            arr: Arrangement { lane, q },
            vd,
            vn,
            vm,
        }));
    }
    if opcode == 0b00011 {
        let op = decode_bitwise_op(u, size);
        return Some(SimdOp::Bin {
            op,
            arr: Arrangement { lane: LaneSize::B8, q },
            scalar: false,
            vd,
            vn,
            vm,
        });
    }
    if matches!((u, size & 1, opcode), (false, 0, 0b11101) | (true, 0, 0b11001)) {
        let op =
            if (size & 2) != 0 { VecBinOp::Fmlsl { high: u } } else { VecBinOp::Fmlal { high: u } };
        return Some(SimdOp::Bin {
            op,
            arr: Arrangement { lane: LaneSize::S32, q },
            scalar: false,
            vd,
            vn,
            vm,
        });
    }
    let (op, lane) =
        decode_three_same_int(u, size, opcode).or_else(|| decode_three_same_fp(u, size, opcode))?;
    (!(!q && lane == LaneSize::D64)).then_some(SimdOp::Bin {
        op,
        arr: Arrangement { lane, q },
        scalar: false,
        vd,
        vn,
        vm,
    })
}

const fn decode_bitwise_op(u: bool, size: u32) -> VecBinOp {
    match (u, size) {
        (false, 0) => VecBinOp::And,
        (false, 1) => VecBinOp::Bic,
        (false, 2) => VecBinOp::Orr,
        (false, 3) => VecBinOp::Orn,
        (true, 0) => VecBinOp::Eor,
        (true, 1) => VecBinOp::Bsl,
        (true, 2) => VecBinOp::Bit,
        _ => VecBinOp::Bif,
    }
}

fn decode_three_same_int(u: bool, size: u32, opcode: u32) -> Option<(VecBinOp, LaneSize)> {
    let lane = LaneSize::from_bits(size);
    let no_d = size != 3;
    let op = match (u, opcode) {
        (false, 0b00000) if no_d => VecBinOp::Shadd,
        (true, 0b00000) if no_d => VecBinOp::Uhadd,
        (false, 0b00001) => VecBinOp::Sqadd,
        (true, 0b00001) => VecBinOp::Uqadd,
        (false, 0b00010) if no_d => VecBinOp::Srhadd,
        (true, 0b00010) if no_d => VecBinOp::Urhadd,
        (false, 0b00100) if no_d => VecBinOp::Shsub,
        (true, 0b00100) if no_d => VecBinOp::Uhsub,
        (false, 0b00101) => VecBinOp::Sqsub,
        (true, 0b00101) => VecBinOp::Uqsub,
        (false, 0b00110) => VecBinOp::Cmgt,
        (false, 0b00111) => VecBinOp::Cmge,
        (true, 0b00110) => VecBinOp::Cmhi,
        (true, 0b00111) => VecBinOp::Cmhs,
        (false, 0b01100) if no_d => VecBinOp::Smax,
        (false, 0b01101) if no_d => VecBinOp::Smin,
        (true, 0b01100) if no_d => VecBinOp::Umax,
        (true, 0b01101) if no_d => VecBinOp::Umin,
        (false, 0b01110) if no_d => VecBinOp::Sabd,
        (true, 0b01110) if no_d => VecBinOp::Uabd,
        (false, 0b01111) if no_d => VecBinOp::Saba,
        (true, 0b01111) if no_d => VecBinOp::Uaba,
        (false, 0b10000) => VecBinOp::Add,
        (true, 0b10000) => VecBinOp::Sub,
        (false, 0b10001) => VecBinOp::Cmtst,
        (true, 0b10001) => VecBinOp::Cmeq,
        (false, 0b10010) if no_d => VecBinOp::Mla,
        (true, 0b10010) if no_d => VecBinOp::Mls,
        (false, 0b10011) if no_d => VecBinOp::Mul,
        (false, 0b10100) if no_d => VecBinOp::Smaxp,
        (false, 0b10101) if no_d => VecBinOp::Sminp,
        (true, 0b10100) if no_d => VecBinOp::Umaxp,
        (true, 0b10101) if no_d => VecBinOp::Uminp,
        (false, 0b10110) if matches!(size, 1 | 2) => VecBinOp::Sqdmulh,
        (true, 0b10110) if matches!(size, 1 | 2) => VecBinOp::Sqrdmulh,
        (false, 0b10111) => VecBinOp::Addp,
        _ => return None,
    };
    Some((op, lane))
}

fn decode_three_same_fp(u: bool, size: u32, opcode: u32) -> Option<(VecBinOp, LaneSize)> {
    let sz_hi = (size >> 1) != 0;
    let lane = if (size & 1) == 0 { LaneSize::S32 } else { LaneSize::D64 };
    let op = match (u, sz_hi, opcode) {
        (false, false, 0b11000) => VecBinOp::FmaxNm,
        (false, true, 0b11000) => VecBinOp::FminNm,
        (false, false, 0b11001) => VecBinOp::Fmla,
        (false, true, 0b11001) => VecBinOp::Fmls,
        (false, false, 0b11010) => VecBinOp::Fadd,
        (false, true, 0b11010) => VecBinOp::Fsub,
        (false, false, 0b11011) => VecBinOp::Fmulx,
        (false, false, 0b11100) => VecBinOp::Fcmeq,
        (false, false, 0b11110) => VecBinOp::Fmax,
        (false, true, 0b11110) => VecBinOp::Fmin,
        (false, false, 0b11111) => VecBinOp::Frecps,
        (false, true, 0b11111) => VecBinOp::Frsqrts,
        (true, false, 0b11000) => VecBinOp::FmaxNmp,
        (true, true, 0b11000) => VecBinOp::FminNmp,
        (true, false, 0b11010) => VecBinOp::Faddp,
        (true, true, 0b11010) => VecBinOp::Fabd,
        (true, false, 0b11011) => VecBinOp::Fmul,
        (true, false, 0b11100) => VecBinOp::Fcmge,
        (true, true, 0b11100) => VecBinOp::Fcmgt,
        (true, false, 0b11101) => VecBinOp::Facge,
        (true, true, 0b11101) => VecBinOp::Facgt,
        (true, false, 0b11110) => VecBinOp::Fmaxp,
        (true, true, 0b11110) => VecBinOp::Fminp,
        (true, false, 0b11111) => VecBinOp::Fdiv,
        _ => return None,
    };
    Some((op, lane))
}

fn decode_copy(word: u32) -> Option<SimdOp> {
    if DUP_SCALAR.matches(word) {
        let (lane, src_idx) = decode_imm5_lane(field(word, 16, 5))?;
        return Some(SimdOp::DupScalar {
            lane,
            src_idx,
            vd: VecReg::from_bits(word),
            vn: VecReg::from_bits(word >> RN),
        });
    }
    if DUP_ELEMENT.matches(word) {
        let q = bit(word, 30);
        let (lane, src_idx) = decode_imm5_lane(field(word, 16, 5))?;
        return (!(!q && lane == LaneSize::D64)).then_some(SimdOp::DupElem {
            arr: Arrangement { lane, q },
            src_idx,
            vd: VecReg::from_bits(word),
            vn: VecReg::from_bits(word >> RN),
        });
    }
    if SMOV.matches(word) {
        let q = bit(word, 30);
        let (lane, src_idx) = decode_imm5_lane(field(word, 16, 5))?;
        if lane == LaneSize::D64 || (!q && lane == LaneSize::S32) {
            return None;
        }
        return Some(SimdOp::Smov {
            lane,
            dst_w: if q { Width::X64 } else { Width::W32 },
            src_idx,
            rd: Reg::from_bits(word),
            vn: VecReg::from_bits(word >> RN),
        });
    }
    decode_umov_dup_ins(word)
}

fn decode_umov_dup_ins(word: u32) -> Option<SimdOp> {
    if UMOV.matches(word) {
        let q = bit(word, 30);
        let (lane, src_idx) = decode_imm5_lane(field(word, 16, 5))?;
        return (q == (lane == LaneSize::D64)).then_some(SimdOp::Umov {
            lane,
            src_idx,
            rd: Reg::from_bits(word),
            vn: VecReg::from_bits(word >> RN),
        });
    }
    if DUP_GP.matches(word) {
        let q = bit(word, 30);
        let (lane, idx) = decode_imm5_lane(field(word, 16, 5))?;
        return (idx == 0 && !(!q && lane == LaneSize::D64)).then_some(SimdOp::DupGp {
            arr: Arrangement { lane, q },
            vd: VecReg::from_bits(word),
            rn: Reg::from_bits(word >> RN),
        });
    }
    if INS_GP.matches(word) {
        let (lane, dst_idx) = decode_imm5_lane(field(word, 16, 5))?;
        return Some(SimdOp::InsGp {
            lane,
            dst_idx,
            vd: VecReg::from_bits(word),
            rn: Reg::from_bits(word >> RN),
        });
    }
    if INS_ELEMENT.matches(word) {
        let (lane, dst_idx) = decode_imm5_lane(field(word, 16, 5))?;
        let shift = lane.bytes().trailing_zeros();
        let imm4 = field(word, 11, 4);
        if (imm4 & ((1 << shift) - 1)) != 0 {
            return None;
        }
        let src_idx = (imm4 >> shift) as u8;
        return Some(SimdOp::InsElem {
            lane,
            dst_idx,
            src_idx,
            vd: VecReg::from_bits(word),
            vn: VecReg::from_bits(word >> RN),
        });
    }
    None
}

fn decode_perm_ext_tbl(word: u32) -> Option<SimdOp> {
    if PERMUTE.matches(word) {
        let q = bit(word, 30);
        let lane = LaneSize::from_bits(field(word, 22, 2));
        if !q && lane == LaneSize::D64 {
            return None;
        }
        let op = match field(word, 12, 3) {
            1 => PermOp::Uzp1,
            2 => PermOp::Trn1,
            3 => PermOp::Zip1,
            5 => PermOp::Uzp2,
            6 => PermOp::Trn2,
            7 => PermOp::Zip2,
            _ => return None,
        };
        return Some(SimdOp::Perm {
            op,
            arr: Arrangement { lane, q },
            vd: VecReg::from_bits(word),
            vn: VecReg::from_bits(word >> RN),
            vm: VecReg::from_bits(word >> RM),
        });
    }
    if EXT.matches(word) {
        let q = bit(word, 30);
        let imm4 = field(word, 11, 4) as u8;
        if !q && imm4 >= 8 {
            return None;
        }
        return Some(SimdOp::Ext {
            q,
            imm4,
            vd: VecReg::from_bits(word),
            vn: VecReg::from_bits(word >> RN),
            vm: VecReg::from_bits(word >> RM),
        });
    }
    if TBL_TBX.matches(word) {
        return Some(SimdOp::Tbl {
            q: bit(word, 30),
            tbx: bit(word, 12),
            len: (field(word, 13, 2) + 1) as u8,
            vd: VecReg::from_bits(word),
            vn: VecReg::from_bits(word >> RN),
            vm: VecReg::from_bits(word >> RM),
        });
    }
    None
}

fn decode_imm5_lane(imm5: u32) -> Option<(LaneSize, u8)> {
    let size = imm5.trailing_zeros();
    (size <= 3).then(|| (LaneSize::from_bits(size), (imm5 >> (size + 1)) as u8))
}

fn decode_three_diff(word: u32) -> Option<SimdOp> {
    if !THREE_DIFF.matches(word) {
        return None;
    }
    let high = bit(word, 30);
    let u = bit(word, 29);
    let size = field(word, 22, 2);
    if size == 3 {
        return None;
    }
    let op = match (u, field(word, 12, 4)) {
        (false, 0b0000) => ThreeDiffOp::Saddl,
        (true, 0b0000) => ThreeDiffOp::Uaddl,
        (false, 0b0001) => ThreeDiffOp::Saddw,
        (true, 0b0001) => ThreeDiffOp::Uaddw,
        (false, 0b0010) => ThreeDiffOp::Ssubl,
        (true, 0b0010) => ThreeDiffOp::Usubl,
        (false, 0b0011) => ThreeDiffOp::Ssubw,
        (true, 0b0011) => ThreeDiffOp::Usubw,
        (false, 0b0100) => ThreeDiffOp::Addhn,
        (true, 0b0100) => ThreeDiffOp::Raddhn,
        (false, 0b0101) => ThreeDiffOp::Sabal,
        (true, 0b0101) => ThreeDiffOp::Uabal,
        (false, 0b0110) => ThreeDiffOp::Subhn,
        (true, 0b0110) => ThreeDiffOp::Rsubhn,
        (false, 0b0111) => ThreeDiffOp::Sabdl,
        (true, 0b0111) => ThreeDiffOp::Uabdl,
        (false, 0b1000) => ThreeDiffOp::Smlal,
        (true, 0b1000) => ThreeDiffOp::Umlal,
        (false, 0b1001) if size != 0 => ThreeDiffOp::Sqdmlal,
        (false, 0b1010) => ThreeDiffOp::Smlsl,
        (true, 0b1010) => ThreeDiffOp::Umlsl,
        (false, 0b1011) if size != 0 => ThreeDiffOp::Sqdmlsl,
        (false, 0b1100) => ThreeDiffOp::Smull,
        (true, 0b1100) => ThreeDiffOp::Umull,
        (false, 0b1101) if size != 0 => ThreeDiffOp::Sqdmull,
        _ => return None,
    };
    Some(SimdOp::ThreeDiff {
        op,
        lane: LaneSize::from_bits(size),
        high,
        scalar: false,
        vd: VecReg::from_bits(word),
        vn: VecReg::from_bits(word >> RN),
        vm: VecReg::from_bits(word >> RM),
    })
}
