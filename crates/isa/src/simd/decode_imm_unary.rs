use super::decode_scalar_fp16::decode_misc_fp_op;
use super::{AcrossOp, ModImmOp, NarrowOp, ShiftImmOp, SimdOp, VecUnaryOp, WidenOp};
use arm64::bits::{RN, bit, field};
use arm64::{Arrangement, Encoding, LaneSize, VecReg};

const MOD_IMM: Encoding = Encoding::new("0 .. 0111100000 ... .... . 1 ..........");
const TWO_REG_MISC: Encoding = Encoding::new("0 .. 01110 .. 10000 ..... 10 ..........");
const ACROSS_LANES: Encoding = Encoding::new("0 .. 01110 .. 11000 ..... 10 ..........");
const SCALAR_PAIRWISE: Encoding = Encoding::new("01 . 11110 .. 11000 ..... 10 ..........");
const SHIFT_IMM: Encoding = Encoding::new("0 .. 011110 ....... ..... 1 ..........");

pub(super) fn decode_mod_imm(word: u32) -> Option<SimdOp> {
    if !MOD_IMM.matches(word) {
        return None;
    }
    let q = bit(word, 30);
    let op_bit = bit(word, 29);
    let cmode = field(word, 12, 4);
    let o2 = bit(word, 11);
    let imm8 = (field(word, 16, 3) << 5) | field(word, 5, 5);
    if o2 {
        return (!op_bit && cmode == 15).then(|| SimdOp::ModImm {
            op: ModImmOp::Mov,
            q,
            vd: VecReg::from_bits(word),
            value: expand_f16_imm_rep(imm8),
        });
    }
    let (op, value) = expand_mod_imm(op_bit, cmode, imm8, q)?;
    Some(SimdOp::ModImm { op, q, vd: VecReg::from_bits(word), value })
}

fn expand_mod_imm(op_bit: bool, cmode: u32, imm8: u32, q: bool) -> Option<(ModImmOp, u64)> {
    let rep32 = |v: u32| u64::from(v) | (u64::from(v) << 32);
    let rep16 = |v: u16| rep32(u32::from(v) | (u32::from(v) << 16));
    let shift = ((cmode >> 1) & 3) * 8;
    match (op_bit, cmode) {
        (false, 0 | 2 | 4 | 6) => Some((ModImmOp::Mov, rep32(imm8 << shift))),
        (false, 1 | 3 | 5 | 7) => Some((ModImmOp::Orr, rep32(imm8 << shift))),
        (false, 8 | 10) => Some((ModImmOp::Mov, rep16((imm8 as u16) << ((cmode & 2) * 4)))),
        (false, 9 | 11) => Some((ModImmOp::Orr, rep16((imm8 as u16) << ((cmode & 2) * 4)))),
        (false, 12) => Some((ModImmOp::Mov, rep32((imm8 << 8) | 0xff))),
        (false, 13) => Some((ModImmOp::Mov, rep32((imm8 << 16) | 0xffff))),
        (false, 14) => Some((ModImmOp::Mov, u64::from_ne_bytes([imm8 as u8; 8]))),
        (false, 15) => Some((ModImmOp::Mov, rep32(expand_f32_imm(imm8)))),
        (true, 0 | 2 | 4 | 6) => Some((ModImmOp::Mov, rep32(!(imm8 << shift)))),
        (true, 1 | 3 | 5 | 7) => Some((ModImmOp::Bic, rep32(imm8 << shift))),
        (true, 8 | 10) => Some((ModImmOp::Mov, rep16(!((imm8 as u16) << ((cmode & 2) * 4))))),
        (true, 9 | 11) => Some((ModImmOp::Bic, rep16((imm8 as u16) << ((cmode & 2) * 4)))),
        (true, 12) => Some((ModImmOp::Mov, rep32(!((imm8 << 8) | 0xff)))),
        (true, 13) => Some((ModImmOp::Mov, rep32(!((imm8 << 16) | 0xffff)))),
        (true, 14) => {
            let bytes = core::array::from_fn(|i| if bit(imm8, i as u32) { 0xff } else { 0 });
            Some((ModImmOp::Mov, u64::from_le_bytes(bytes)))
        }
        (true, 15) if q => Some((ModImmOp::Mov, expand_f64_imm(imm8))),
        _ => None,
    }
}

fn expand_f16_imm_rep(imm8: u32) -> u64 {
    let exp = field(imm8, 4, 2) as i32 + if bit(imm8, 6) { -3 } else { 1 };
    let h = ((u16::from(bit(imm8, 7)) << 15)
        | (((exp + 15) as u16) << 10)
        | ((field(imm8, 0, 4) as u16) << 6)) as u64;
    h | (h << 16) | (h << 32) | (h << 48)
}

fn expand_f32_imm(imm8: u32) -> u32 {
    let exp = field(imm8, 4, 2) as i32 + if bit(imm8, 6) { -3 } else { 1 };
    let mag = (1.0 + f64::from(field(imm8, 0, 4)) / 16.0) * 2f64.powi(exp);
    (if bit(imm8, 7) { -mag } else { mag } as f32).to_bits()
}

fn expand_f64_imm(imm8: u32) -> u64 {
    let exp = field(imm8, 4, 2) as i32 + if bit(imm8, 6) { -3 } else { 1 };
    let mag = (1.0 + f64::from(field(imm8, 0, 4)) / 16.0) * 2f64.powi(exp);
    (if bit(imm8, 7) { -mag } else { mag }).to_bits()
}

pub(super) fn decode_two_reg(word: u32) -> Option<SimdOp> {
    if !TWO_REG_MISC.matches(word) {
        return None;
    }
    let q = bit(word, 30);
    let u = bit(word, 29);
    let size = field(word, 22, 2);
    let opcode = field(word, 12, 5);
    let (vd, vn) = (VecReg::from_bits(word), VecReg::from_bits(word >> RN));
    if let Some(op) = decode_two_reg_narrow_widen(q, u, size, opcode, vd, vn) {
        return Some(op);
    }
    let (op, lane) =
        decode_two_reg_int(u, size, opcode).or_else(|| decode_two_reg_fp(u, size, opcode))?;
    if !q && lane == LaneSize::D64 {
        return None;
    }
    Some(SimdOp::Unary { op, arr: Arrangement { lane, q }, scalar: false, vd, vn })
}

fn decode_two_reg_narrow_widen(
    q: bool,
    u: bool,
    size: u32,
    opcode: u32,
    vd: VecReg,
    vn: VecReg,
) -> Option<SimdOp> {
    if let Some((op, dst_lane)) = match (u, opcode) {
        (false, 0b10010) if size <= 2 => Some((NarrowOp::Xtn, LaneSize::from_bits(size))),
        (false, 0b10100) if size <= 2 => Some((NarrowOp::Sqxtn, LaneSize::from_bits(size))),
        (true, 0b10100) if size <= 2 => Some((NarrowOp::Uqxtn, LaneSize::from_bits(size))),
        (true, 0b10010) if size <= 2 => Some((NarrowOp::Sqxtun, LaneSize::from_bits(size))),
        (false, 0b10110) if size <= 1 => {
            Some((NarrowOp::Fcvtn, if size == 0 { LaneSize::H16 } else { LaneSize::S32 }))
        }
        (true, 0b10110) if size == 1 => Some((NarrowOp::Fcvtxn, LaneSize::S32)),
        _ => None,
    } {
        return Some(SimdOp::Narrow { op, dst_lane, high: q, scalar: false, vd, vn });
    }
    let (op, src_lane) = match (u, opcode) {
        (true, 0b10011) if size <= 2 => (WidenOp::Shll, LaneSize::from_bits(size)),
        (false, 0b10111) if size <= 1 => {
            (WidenOp::Fcvtl, if size == 0 { LaneSize::H16 } else { LaneSize::S32 })
        }
        _ => return None,
    };
    Some(SimdOp::Widen { op, src_lane, high: q, vd, vn })
}

fn decode_two_reg_int(u: bool, size: u32, opcode: u32) -> Option<(VecUnaryOp, LaneSize)> {
    let lane = LaneSize::from_bits(size);
    let no_d = size != 3;
    let op = match (u, opcode) {
        (false, 0b00000) if size <= 2 => VecUnaryOp::Rev64,
        (false, 0b00001) if size == 0 => VecUnaryOp::Rev16,
        (true, 0b00000) if size <= 1 => VecUnaryOp::Rev32,
        (false, 0b00010) if no_d => VecUnaryOp::Saddlp,
        (true, 0b00010) if no_d => VecUnaryOp::Uaddlp,
        (false, 0b00011) => VecUnaryOp::Suqadd,
        (true, 0b00011) => VecUnaryOp::Usqadd,
        (false, 0b00110) if no_d => VecUnaryOp::Sadalp,
        (true, 0b00110) if no_d => VecUnaryOp::Uadalp,
        (false, 0b00111) => VecUnaryOp::Sqabs,
        (true, 0b00111) => VecUnaryOp::Sqneg,
        (false, 0b00100) if no_d => VecUnaryOp::Cls,
        (true, 0b00100) if no_d => VecUnaryOp::Clz,
        (false, 0b00101) if size == 0 => VecUnaryOp::Cnt,
        (true, 0b00101) if size == 0 => VecUnaryOp::Not,
        (true, 0b00101) if size == 1 => return Some((VecUnaryOp::Rbit, LaneSize::B8)),
        (false, 0b01000) => VecUnaryOp::Cmgt0,
        (true, 0b01000) => VecUnaryOp::Cmge0,
        (false, 0b01001) => VecUnaryOp::Cmeq0,
        (true, 0b01001) => VecUnaryOp::Cmle0,
        (false, 0b01010) => VecUnaryOp::Cmlt0,
        (false, 0b01011) => VecUnaryOp::Abs,
        (true, 0b01011) => VecUnaryOp::Neg,
        _ => return None,
    };
    Some((op, lane))
}

fn decode_two_reg_fp(u: bool, size: u32, opcode: u32) -> Option<(VecUnaryOp, LaneSize)> {
    let sz_hi = (size >> 1) != 0;
    let lane = if (size & 1) == 0 { LaneSize::S32 } else { LaneSize::D64 };
    let extra = match (u, sz_hi, opcode) {
        (false, false, 0b11110) => Some(VecUnaryOp::Frint32z),
        (true, false, 0b11110) => Some(VecUnaryOp::Frint32x),
        (false, false, 0b11111) => Some(VecUnaryOp::Frint64z),
        (true, false, 0b11111) => Some(VecUnaryOp::Frint64x),
        (false, true, 0b11100) if lane == LaneSize::S32 => Some(VecUnaryOp::Urecpe),
        (true, true, 0b11100) if lane == LaneSize::S32 => Some(VecUnaryOp::Ursqrte),
        _ => None,
    };
    let op = extra.or_else(|| decode_misc_fp_op(u, sz_hi, opcode, false))?;
    Some((op, lane))
}

pub(super) fn decode_across(word: u32) -> Option<SimdOp> {
    if SCALAR_PAIRWISE.matches(word) {
        return decode_scalar_pairwise(word);
    }
    if !ACROSS_LANES.matches(word) {
        return None;
    }
    let q = bit(word, 30);
    let u = bit(word, 29);
    let size = field(word, 22, 2);
    let opcode = field(word, 12, 5);
    let (vd, vn) = (VecReg::from_bits(word), VecReg::from_bits(word >> RN));
    if matches!(opcode, 0b01100 | 0b01111) {
        if (size & 1) != 0 || (u && !q) {
            return None;
        }
        let op = match ((size >> 1) != 0, opcode) {
            (false, 0b01100) => AcrossOp::FmaxNmv,
            (true, 0b01100) => AcrossOp::FminNmv,
            (false, 0b01111) => AcrossOp::Fmaxv,
            (true, 0b01111) => AcrossOp::Fminv,
            _ => return None,
        };
        let lane = if u { LaneSize::S32 } else { LaneSize::H16 };
        return Some(SimdOp::Across { op, arr: Arrangement { lane, q }, pair: false, vd, vn });
    }
    if size == 3 || (!q && size == 2) {
        return None;
    }
    let op = match (u, opcode) {
        (false, 0b00011) => AcrossOp::Saddlv,
        (true, 0b00011) => AcrossOp::Uaddlv,
        (false, 0b01010) => AcrossOp::Smaxv,
        (true, 0b01010) => AcrossOp::Umaxv,
        (false, 0b11010) => AcrossOp::Sminv,
        (true, 0b11010) => AcrossOp::Uminv,
        (false, 0b11011) => AcrossOp::Addv,
        _ => return None,
    };
    Some(SimdOp::Across {
        op,
        arr: Arrangement { lane: LaneSize::from_bits(size), q },
        pair: false,
        vd,
        vn,
    })
}

fn decode_scalar_pairwise(word: u32) -> Option<SimdOp> {
    let u = bit(word, 29);
    let size = field(word, 22, 2);
    let opcode = field(word, 12, 5);
    let (vd, vn) = (VecReg::from_bits(word), VecReg::from_bits(word >> RN));
    if !u && size == 3 && opcode == 0b11011 {
        return Some(SimdOp::Across {
            op: AcrossOp::Addv,
            arr: Arrangement { lane: LaneSize::D64, q: true },
            pair: true,
            vd,
            vn,
        });
    }
    let sz_hi = (size >> 1) != 0;
    let arr = if !u {
        if (size & 1) != 0 {
            return None;
        }
        Arrangement { lane: LaneSize::H16, q: false }
    } else {
        let is_d = (size & 1) != 0;
        Arrangement { lane: if is_d { LaneSize::D64 } else { LaneSize::S32 }, q: is_d }
    };
    let op = match (sz_hi, opcode) {
        (false, 0b01100) => AcrossOp::FmaxNmv,
        (true, 0b01100) => AcrossOp::FminNmv,
        (false, 0b01101) => AcrossOp::Faddp,
        (false, 0b01111) => AcrossOp::Fmaxv,
        (true, 0b01111) => AcrossOp::Fminv,
        _ => return None,
    };
    Some(SimdOp::Across { op, arr, pair: true, vd, vn })
}

pub(super) fn decode_shift_imm(word: u32) -> Option<SimdOp> {
    if !SHIFT_IMM.matches(word) {
        return None;
    }
    let q = bit(word, 30);
    let u = bit(word, 29);
    let immh = field(word, 19, 4);
    let immb = field(word, 16, 3);
    if immh == 0 {
        return None;
    }
    let opcode = field(word, 11, 5);
    let lane = LaneSize::from_bits(31 - immh.leading_zeros());
    let right = ((lane.bits() * 2) - ((immh << 3) | immb)) as u8;
    let left = (((immh << 3) | immb) - lane.bits()) as u8;
    let is_ln = matches!(opcode, 0b10000..=0b10100);
    if (!is_ln && !q && lane == LaneSize::D64) || (is_ln && lane == LaneSize::D64) {
        return None;
    }
    let (op, shift) = decode_vec_shift_imm_op(u, opcode, q, lane, left, right)?;
    Some(SimdOp::ShiftImm {
        op,
        arr: Arrangement { lane, q },
        scalar: false,
        shift,
        vd: VecReg::from_bits(word),
        vn: VecReg::from_bits(word >> RN),
    })
}

fn decode_vec_shift_imm_op(
    u: bool,
    opcode: u32,
    q: bool,
    lane: LaneSize,
    left: u8,
    right: u8,
) -> Option<(ShiftImmOp, u8)> {
    Some(match (u, opcode) {
        (false, 0b00000) => (ShiftImmOp::Sshr, right),
        (true, 0b00000) => (ShiftImmOp::Ushr, right),
        (false, 0b00010) => (ShiftImmOp::Ssra, right),
        (true, 0b00010) => (ShiftImmOp::Usra, right),
        (false, 0b00100) => (ShiftImmOp::Srshr, right),
        (true, 0b00100) => (ShiftImmOp::Urshr, right),
        (false, 0b00110) => (ShiftImmOp::Srsra, right),
        (true, 0b00110) => (ShiftImmOp::Ursra, right),
        (true, 0b01000) => (ShiftImmOp::Sri, right),
        (false, 0b01010) => (ShiftImmOp::Shl, left),
        (true, 0b01010) => (ShiftImmOp::Sli, left),
        (true, 0b01100) => (ShiftImmOp::Sqshlu, left),
        (false, 0b01110) => (ShiftImmOp::Sqshl, left),
        (true, 0b01110) => (ShiftImmOp::Uqshl, left),
        (false, 0b10000) => (ShiftImmOp::Shrn { high: q, round: false }, right),
        (false, 0b10001) => (ShiftImmOp::Shrn { high: q, round: true }, right),
        (true, 0b10000) => (ShiftImmOp::Sqshrun { high: q, round: false }, right),
        (true, 0b10001) => (ShiftImmOp::Sqshrun { high: q, round: true }, right),
        (false, 0b10010) => (ShiftImmOp::Sqshrn { high: q, round: false }, right),
        (false, 0b10011) => (ShiftImmOp::Sqshrn { high: q, round: true }, right),
        (true, 0b10010) => (ShiftImmOp::Uqshrn { high: q, round: false }, right),
        (true, 0b10011) => (ShiftImmOp::Uqshrn { high: q, round: true }, right),
        (false, 0b10100) => (ShiftImmOp::Sshll { high: q }, left),
        (true, 0b10100) => (ShiftImmOp::Ushll { high: q }, left),
        (false, 0b11100) if lane != LaneSize::B8 => (ShiftImmOp::Scvtf, right),
        (true, 0b11100) if lane != LaneSize::B8 => (ShiftImmOp::Ucvtf, right),
        (false, 0b11111) if lane != LaneSize::B8 => (ShiftImmOp::Fcvtzs, right),
        (true, 0b11111) if lane != LaneSize::B8 => (ShiftImmOp::Fcvtzu, right),
        _ => return None,
    })
}
