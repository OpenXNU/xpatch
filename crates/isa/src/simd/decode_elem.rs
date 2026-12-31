use super::{ElemOp, SimdOp, ThreeDiffOp, VecBinOp};
use arm64::bits::{RM, RN, bit, field};
use arm64::{Arrangement, Encoding, LaneSize, VecReg};

const BY_ELEM: Encoding = Encoding::new("0 .. 01111 .. . ..... .... . 0 ..........");
const SCALAR_BY_ELEM: Encoding = Encoding::new("01 . 11111 .. . ..... .... . 0 ..........");
const SAME2: Encoding = Encoding::new("0 .. 01110 .. 0 ..... ..... 1 ..........");
const SCALAR_SAME2: Encoding = Encoding::new("01 1 11110 .. 0 ..... 1000 . 1 ..........");
const SCALAR_THREE_DIFF: Encoding = Encoding::new("01 0 11110 .. 1 ..... .... 00 ..........");

pub(super) fn decode_by_elem(word: u32) -> Option<SimdOp> {
    if BY_ELEM.matches(word) {
        let (op, lane, index, vm_bits) =
            decode_elem_int(word, false).or_else(|| decode_elem_fp(word, false))?;
        return Some(SimdOp::ByElem {
            op,
            arr: Arrangement { lane, q: bit(word, 30) },
            scalar: false,
            index,
            vd: VecReg::from_bits(word),
            vn: VecReg::from_bits(word >> RN),
            vm: VecReg::from_bits(vm_bits),
        });
    }
    if SCALAR_BY_ELEM.matches(word) {
        let (op, lane, index, vm_bits) =
            decode_elem_int(word, true).or_else(|| decode_elem_fp(word, true))?;
        return Some(SimdOp::ByElem {
            op,
            arr: Arrangement::full(lane),
            scalar: true,
            index,
            vd: VecReg::from_bits(word),
            vn: VecReg::from_bits(word >> RN),
            vm: VecReg::from_bits(vm_bits),
        });
    }
    decode_same2_or_scalar_diff(word)
}

fn decode_elem_int(word: u32, scalar: bool) -> Option<(ElemOp, LaneSize, u8, u32)> {
    let (q, u, size, opcode) =
        (bit(word, 30), bit(word, 29), field(word, 22, 2), field(word, 12, 4));
    if !matches!(size, 1 | 2) {
        return None;
    }
    let high = !scalar && q;
    let op = match (u, opcode) {
        (true, 0b0000) if !scalar => ElemOp::Mla,
        (true, 0b0100) if !scalar => ElemOp::Mls,
        (false, 0b1000) if !scalar => ElemOp::Mul,
        (false, 0b0010) if !scalar => ElemOp::Smlal { high },
        (true, 0b0010) if !scalar => ElemOp::Umlal { high },
        (false, 0b0110) if !scalar => ElemOp::Smlsl { high },
        (true, 0b0110) if !scalar => ElemOp::Umlsl { high },
        (false, 0b1010) if !scalar => ElemOp::Smull { high },
        (true, 0b1010) if !scalar => ElemOp::Umull { high },
        (false, 0b0011) => ElemOp::Sqdmlal { high },
        (false, 0b0111) => ElemOp::Sqdmlsl { high },
        (false, 0b1011) => ElemOp::Sqdmull { high },
        (false, 0b1100) => ElemOp::Sqdmulh,
        (false, 0b1101) => ElemOp::Sqrdmulh,
        (true, 0b1101) => ElemOp::Sqrdmlah,
        (true, 0b1111) => ElemOp::Sqrdmlsh,
        (false, 0b1110) if !scalar && size == 2 => ElemOp::Sdot,
        (true, 0b1110) if !scalar && size == 2 => ElemOp::Udot,
        _ => return None,
    };
    let (l, m, h) = (u32::from(bit(word, 21)), u32::from(bit(word, 20)), u32::from(bit(word, 11)));
    let rm4 = field(word, RM, 4);
    Some(if size == 1 {
        (op, LaneSize::H16, ((h << 2) | (l << 1) | m) as u8, rm4)
    } else {
        (op, LaneSize::S32, ((h << 1) | l) as u8, (m << 4) | rm4)
    })
}

fn decode_elem_fp(word: u32, scalar: bool) -> Option<(ElemOp, LaneSize, u8, u32)> {
    let (q, u, size, opcode) =
        (bit(word, 30), bit(word, 29), field(word, 22, 2), field(word, 12, 4));
    let (l, m, h) = (u32::from(bit(word, 21)), u32::from(bit(word, 20)), u32::from(bit(word, 11)));
    let (rm4, rm5) = (field(word, RM, 4), field(word, RM, 5));
    if matches!((u, opcode), (false, 0b0001 | 0b0101 | 0b1001) | (true, 0b1001)) {
        let op = match (u, opcode) {
            (false, 0b0001) => ElemOp::Fmla,
            (false, 0b0101) => ElemOp::Fmls,
            (false, 0b1001) => ElemOp::Fmul,
            _ => ElemOp::Fmulx,
        };
        return match size {
            0 => Some((op, LaneSize::H16, ((h << 2) | (l << 1) | m) as u8, rm4)),
            2 => Some((op, LaneSize::S32, ((h << 1) | l) as u8, rm5)),
            3 if (scalar || q) && l == 0 => Some((op, LaneSize::D64, h as u8, rm5)),
            _ => None,
        };
    }
    if scalar {
        return None;
    }
    if size == 2 && matches!((u, opcode), (false, 0b0000 | 0b0100) | (true, 0b1000 | 0b1100)) {
        let op = match (u, opcode) {
            (false, 0b0000) => ElemOp::Fmlal { high: false },
            (false, 0b0100) => ElemOp::Fmlsl { high: false },
            (true, 0b1000) => ElemOp::Fmlal { high: true },
            _ => ElemOp::Fmlsl { high: true },
        };
        return Some((op, LaneSize::S32, ((h << 2) | (l << 1) | m) as u8, rm4));
    }
    if u && matches!(opcode, 0b0001 | 0b0011 | 0b0101 | 0b0111) {
        let op = ElemOp::Fcmla { rot: ((opcode >> 1) & 3) as u8 };
        return match size {
            1 if q || h == 0 => Some((op, LaneSize::H16, ((h << 1) | l) as u8, rm5)),
            2 if q && l == 0 => Some((op, LaneSize::S32, h as u8, rm5)),
            _ => None,
        };
    }
    None
}

fn decode_same2_or_scalar_diff(word: u32) -> Option<SimdOp> {
    let (vd, vn, vm) =
        (VecReg::from_bits(word), VecReg::from_bits(word >> RN), VecReg::from_bits(word >> RM));
    if SCALAR_SAME2.matches(word) {
        let size = field(word, 22, 2);
        if !matches!(size, 1 | 2) {
            return None;
        }
        let op = if bit(word, 11) { VecBinOp::Sqrdmlsh } else { VecBinOp::Sqrdmlah };
        return Some(SimdOp::Bin {
            op,
            arr: Arrangement::full(LaneSize::from_bits(size)),
            scalar: true,
            vd,
            vn,
            vm,
        });
    }
    if SCALAR_THREE_DIFF.matches(word) {
        let size = field(word, 22, 2);
        if !matches!(size, 1 | 2) {
            return None;
        }
        let op = match field(word, 12, 4) {
            0b1001 => ThreeDiffOp::Sqdmlal,
            0b1011 => ThreeDiffOp::Sqdmlsl,
            0b1101 => ThreeDiffOp::Sqdmull,
            _ => return None,
        };
        return Some(SimdOp::ThreeDiff {
            op,
            lane: LaneSize::from_bits(size),
            high: false,
            scalar: true,
            vd,
            vn,
            vm,
        });
    }
    decode_same2(word, vd, vn, vm)
}

fn decode_same2(word: u32, vd: VecReg, vn: VecReg, vm: VecReg) -> Option<SimdOp> {
    if !SAME2.matches(word) {
        return None;
    }
    let (q, u, size, opcode) =
        (bit(word, 30), bit(word, 29), field(word, 22, 2), field(word, 11, 5));
    let (op, lane) = match (u, size, opcode) {
        (false, 2, 0b10010) => (VecBinOp::Sdot, LaneSize::S32),
        (true, 2, 0b10010) => (VecBinOp::Udot, LaneSize::S32),
        (true, 1 | 2, 0b10000) => (VecBinOp::Sqrdmlah, LaneSize::from_bits(size)),
        (true, 1 | 2, 0b10001) => (VecBinOp::Sqrdmlsh, LaneSize::from_bits(size)),
        (true, 1..=3, 0b11100) => (VecBinOp::Fcadd { rot270: false }, LaneSize::from_bits(size)),
        (true, 1..=3, 0b11110) => (VecBinOp::Fcadd { rot270: true }, LaneSize::from_bits(size)),
        (true, 1..=3, 0b11000..=0b11011) => {
            (VecBinOp::Fcmla { rot: (opcode & 3) as u8 }, LaneSize::from_bits(size))
        }
        _ => return None,
    };
    (!(!q && lane == LaneSize::D64)).then_some(SimdOp::Bin {
        op,
        arr: Arrangement { lane, q },
        scalar: false,
        vd,
        vn,
        vm,
    })
}
