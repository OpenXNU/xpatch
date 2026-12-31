use super::{Cssc, MinMax, Rhs, UnaryOp};
use arm64::bits::{RM, RN, field};
use arm64::{Encoding, Reg, Width};

const MIN_MAX_IMM: Encoding = Encoding::new(". 001000111 00 .. ........ ..........");
const MIN_MAX_REG: Encoding = Encoding::new(". 0011010110 ..... 0110 .. ..........");
const UNARY: Encoding = Encoding::new(". 101101011000000 ...... ..........");

pub fn decode(word: u32) -> Option<Cssc> {
    let width = Width::of_insn(word);
    let (rd, rn) = (Reg::from_bits(word), Reg::from_bits(word >> RN));
    if MIN_MAX_IMM.matches(word) {
        let op = min_max(field(word, 18, 2));
        let bits = field(word, 10, 8) as u8;
        let imm = match op {
            MinMax::Smax | MinMax::Smin => i64::from(bits.cast_signed()),
            MinMax::Umax | MinMax::Umin => i64::from(bits),
        };
        return Some(Cssc::MinMax { width, op, rd, rn, rhs: Rhs::Imm(imm) });
    }
    if MIN_MAX_REG.matches(word) {
        let rhs = Rhs::Reg(Reg::from_bits(word >> RM));
        return Some(Cssc::MinMax { width, op: min_max(field(word, 10, 2)), rd, rn, rhs });
    }
    if UNARY.matches(word) {
        let op = match field(word, 10, 6) {
            0b000110 => UnaryOp::Ctz,
            0b000111 => UnaryOp::Cnt,
            0b001000 => UnaryOp::Abs,
            _ => return None,
        };
        return Some(Cssc::Unary { width, op, rd, rn });
    }
    None
}

const fn min_max(bits: u32) -> MinMax {
    match bits {
        0 => MinMax::Smax,
        1 => MinMax::Umax,
        2 => MinMax::Smin,
        _ => MinMax::Umin,
    }
}
