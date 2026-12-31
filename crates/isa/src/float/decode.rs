use super::{FloatOp, FmaOp, FpBinOp, FpPrecision, FpToIntOp, FpUnaryOp, IntRound, RintMode};
use arm64::bits::{RA, RM, RN, bit, field};
use arm64::{Cond, DecodeError, Encoding, Reg, VecReg, Width};

const FP_DP1: Encoding = Encoding::new("00011110 .. 1 ...... 10000 ..........");
const FP_DP2: Encoding = Encoding::new("00011110 .. 1 ..... .... 10 ..........");
const FP_DP3: Encoding = Encoding::new("00011111 .. . ..... . ..... ..........");
const FP_COMPARE: Encoding = Encoding::new("00011110 .. 1 ..... 001000 ....... 000");
const FP_CCMP: Encoding = Encoding::new("00011110 .. 1 ..... .... 01 ..... . ....");
const FP_CSEL: Encoding = Encoding::new("00011110 .. 1 ..... .... 11 ..........");
const FMOV_IMM: Encoding = Encoding::new("00011110 .. 1 ........ 10000000 .....");
const FP_INT: Encoding = Encoding::new(". 0011110 .. 1 ..... 000000 ..........");
const FP_FIX: Encoding = Encoding::new(". 0011110 .. 0 ..... ...... ..........");
const FJCVTZS: Encoding = Encoding::new("00011110 01 1 11110 000000 ..........");

const FTYPE_SHIFT: u32 = 22;
const COND_SHIFT: u32 = 12;
const SCALE_SHIFT: u32 = 10;
const DP1_OP_SHIFT: u32 = 15;
const DP2_OP_SHIFT: u32 = 12;
const INT_OP_SHIFT: u32 = 16;

pub fn decode(_addr: u64, word: u32) -> Result<Option<FloatOp>, DecodeError> {
    if let Some(op) = decode_dp1_or_imm(word) {
        return Ok(Some(op));
    }
    if let Some(op) = decode_dp2_dp3_cond(word) {
        return Ok(Some(op));
    }
    Ok(decode_int_and_fix(word))
}

fn decode_dp1_or_imm(word: u32) -> Option<FloatOp> {
    if FMOV_IMM.matches(word) {
        let prec = prec_from_ftype(field(word, FTYPE_SHIFT, 2))?;
        return Some(FloatOp::FmovImm {
            vd: VecReg::from_bits(word),
            bits: expand_fmov_imm(prec, field(word, 13, 8)),
        });
    }
    if !FP_DP1.matches(word) {
        return None;
    }
    let ftype = field(word, FTYPE_SHIFT, 2);
    let opcode = field(word, DP1_OP_SHIFT, 6);
    let (vd, vn) = (VecReg::from_bits(word), VecReg::from_bits(word >> RN));
    if matches!(opcode, 4 | 5 | 7) {
        let from = prec_from_ftype(ftype)?;
        let to = match opcode {
            4 => FpPrecision::Single,
            5 => FpPrecision::Double,
            _ => FpPrecision::Half,
        };
        return (from != to).then_some(FloatOp::Convert { from, to, vd, vn });
    }
    let prec = prec_from_ftype(ftype)?;
    if opcode == 0 {
        return Some(FloatOp::FmovReg { prec, vd, vn });
    }
    if prec == FpPrecision::Half && matches!(opcode, 16..=19) {
        return None;
    }
    let op = match opcode {
        1 => FpUnaryOp::Abs,
        2 => FpUnaryOp::Neg,
        3 => FpUnaryOp::Sqrt,
        8 => FpUnaryOp::Rint(RintMode::NearestEven),
        14 => FpUnaryOp::Rint(RintMode::CurrentExact),
        15 => FpUnaryOp::Rint(RintMode::Current),
        9 => FpUnaryOp::Rint(RintMode::PlusInf),
        10 => FpUnaryOp::Rint(RintMode::MinusInf),
        11 => FpUnaryOp::Rint(RintMode::TowardZero),
        12 => FpUnaryOp::Rint(RintMode::TiesAway),
        16 => FpUnaryOp::Rint(RintMode::Int32Zero),
        17 => FpUnaryOp::Rint(RintMode::Int32Exact),
        18 => FpUnaryOp::Rint(RintMode::Int64Zero),
        19 => FpUnaryOp::Rint(RintMode::Int64Exact),
        _ => return None,
    };
    Some(FloatOp::Unary { prec, op, vd, vn })
}

fn decode_dp2_dp3_cond(word: u32) -> Option<FloatOp> {
    if FP_DP3.matches(word) {
        let prec = prec_from_ftype(field(word, FTYPE_SHIFT, 2))?;
        let op = match (bit(word, 21), bit(word, 15)) {
            (false, false) => FmaOp::Madd,
            (false, true) => FmaOp::Msub,
            (true, false) => FmaOp::Nmadd,
            (true, true) => FmaOp::Nmsub,
        };
        return Some(FloatOp::MulAdd {
            prec,
            op,
            vd: VecReg::from_bits(word),
            vn: VecReg::from_bits(word >> RN),
            vm: VecReg::from_bits(word >> RM),
            va: VecReg::from_bits(word >> RA),
        });
    }
    if FP_DP2.matches(word) {
        let prec = prec_from_ftype(field(word, FTYPE_SHIFT, 2))?;
        let op = match field(word, DP2_OP_SHIFT, 4) {
            0 => FpBinOp::Mul,
            1 => FpBinOp::Div,
            2 => FpBinOp::Add,
            3 => FpBinOp::Sub,
            4 => FpBinOp::Max,
            5 => FpBinOp::Min,
            6 => FpBinOp::MaxNm,
            7 => FpBinOp::MinNm,
            8 => FpBinOp::Nmul,
            _ => return None,
        };
        return Some(FloatOp::Bin {
            prec,
            op,
            vd: VecReg::from_bits(word),
            vn: VecReg::from_bits(word >> RN),
            vm: VecReg::from_bits(word >> RM),
        });
    }
    decode_cmp_and_sel(word)
}

fn decode_cmp_and_sel(word: u32) -> Option<FloatOp> {
    if FP_COMPARE.matches(word) {
        let prec = prec_from_ftype(field(word, FTYPE_SHIFT, 2))?;
        let with_zero = bit(word, 3);
        if with_zero && field(word, RM, 5) != 0 {
            return None;
        }
        return Some(FloatOp::Cmp {
            prec,
            vn: VecReg::from_bits(word >> RN),
            vm: (!with_zero).then(|| VecReg::from_bits(word >> RM)),
        });
    }
    if FP_CCMP.matches(word) {
        let prec = prec_from_ftype(field(word, FTYPE_SHIFT, 2))?;
        return Some(FloatOp::Ccmp {
            prec,
            cond: Cond::from_bits(field(word, COND_SHIFT, 4)),
            vn: VecReg::from_bits(word >> RN),
            vm: VecReg::from_bits(word >> RM),
            nzcv: field(word, 0, 4) as u8,
        });
    }
    if FP_CSEL.matches(word) {
        let prec = prec_from_ftype(field(word, FTYPE_SHIFT, 2))?;
        return Some(FloatOp::Csel {
            prec,
            cond: Cond::from_bits(field(word, COND_SHIFT, 4)),
            vd: VecReg::from_bits(word),
            vn: VecReg::from_bits(word >> RN),
            vm: VecReg::from_bits(word >> RM),
        });
    }
    None
}

fn decode_int_and_fix(word: u32) -> Option<FloatOp> {
    if FJCVTZS.matches(word) {
        return Some(FloatOp::Fjcvtzs {
            rd: Reg::from_bits(word),
            vn: VecReg::from_bits(word >> RN),
        });
    }
    if FP_INT.matches(word) {
        return decode_float2int(word);
    }
    if FP_FIX.matches(word) {
        return decode_float2fix(word);
    }
    None
}

fn decode_float2int(word: u32) -> Option<FloatOp> {
    let ftype = field(word, FTYPE_SHIFT, 2);
    let rmode = field(word, 19, 2);
    let opcode = field(word, INT_OP_SHIFT, 3);
    let width = Width::of_insn(word);
    if ftype == 2 && width == Width::X64 && rmode == 1 {
        return decode_fmov_high(word, opcode);
    }
    let prec = prec_from_ftype(ftype)?;
    let (rd, rn, vd, vn) = (
        Reg::from_bits(word),
        Reg::from_bits(word >> RN),
        VecReg::from_bits(word),
        VecReg::from_bits(word >> RN),
    );
    match (rmode, opcode) {
        (0, 6) if prec.gp_mov_matches(width) => Some(FloatOp::FmovFpToGp { prec, rd, vn }),
        (0, 7) if prec.gp_mov_matches(width) => Some(FloatOp::FmovGpToFp { prec, vd, rn }),
        (0, 2 | 3) => {
            Some(FloatOp::IntToFp { prec, src_w: width, signed: opcode == 2, fbits: 0, vd, rn })
        }
        (rm, 0 | 1) => {
            let round = match rm {
                0 => IntRound::NearestEven,
                1 => IntRound::PlusInf,
                2 => IntRound::MinusInf,
                _ => IntRound::TowardZero,
            };
            Some(FloatOp::FpToInt(FpToIntOp {
                prec,
                dst_w: width,
                signed: opcode == 0,
                round,
                fbits: 0,
                rd,
                vn,
            }))
        }
        (0, 4 | 5) => Some(FloatOp::FpToInt(FpToIntOp {
            prec,
            dst_w: width,
            signed: opcode == 4,
            round: IntRound::TiesAway,
            fbits: 0,
            rd,
            vn,
        })),
        _ => None,
    }
}

fn decode_fmov_high(word: u32, opcode: u32) -> Option<FloatOp> {
    match opcode {
        6 => Some(FloatOp::FmovHighFpToGp {
            rd: Reg::from_bits(word),
            vn: VecReg::from_bits(word >> RN),
        }),
        7 => Some(FloatOp::FmovHighGpToFp {
            vd: VecReg::from_bits(word),
            rn: Reg::from_bits(word >> RN),
        }),
        _ => None,
    }
}

fn decode_float2fix(word: u32) -> Option<FloatOp> {
    let prec = prec_from_ftype(field(word, FTYPE_SHIFT, 2))?;
    let width = Width::of_insn(word);
    let scale = field(word, SCALE_SHIFT, 6);
    if width == Width::W32 && scale < 32 {
        return None;
    }
    let fbits = (64 - scale) as u8;
    let op = field(word, INT_OP_SHIFT, 5);
    match op {
        2 | 3 => Some(FloatOp::IntToFp {
            prec,
            src_w: width,
            signed: op == 2,
            fbits,
            vd: VecReg::from_bits(word),
            rn: Reg::from_bits(word >> RN),
        }),
        24 | 25 => Some(FloatOp::FpToInt(FpToIntOp {
            prec,
            dst_w: width,
            signed: op == 24,
            round: IntRound::TowardZero,
            fbits,
            rd: Reg::from_bits(word),
            vn: VecReg::from_bits(word >> RN),
        })),
        _ => None,
    }
}

/// The immediate is a sign, three bits of exponent and four bits of fraction.
fn expand_fmov_imm(prec: FpPrecision, imm8: u32) -> u64 {
    let exponent = field(imm8, 4, 2) as i32 + if bit(imm8, 6) { -3 } else { 1 };
    let magnitude = (1.0 + f64::from(field(imm8, 0, 4)) / 16.0) * 2f64.powi(exponent);
    let value = if bit(imm8, 7) { -magnitude } else { magnitude };
    match prec {
        FpPrecision::Half => {
            let sign = u64::from(bit(imm8, 7)) << 15;
            let exp = ((exponent + 15) as u64) << 10;
            let frac = u64::from(field(imm8, 0, 4)) << 6;
            sign | exp | frac
        }
        FpPrecision::Single => u64::from((value as f32).to_bits()),
        FpPrecision::Double => value.to_bits(),
    }
}

const fn prec_from_ftype(ftype: u32) -> Option<FpPrecision> {
    match ftype {
        0 => Some(FpPrecision::Single),
        1 => Some(FpPrecision::Double),
        3 => Some(FpPrecision::Half),
        _ => None,
    }
}
