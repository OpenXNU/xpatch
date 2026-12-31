use super::{CcmpRhs, CondOp, CsKind, Nzcv};
use arm64::bits::{RM, RN, bit, field};
use arm64::{Cond, DecodeError, Encoding, Reg, Width};

const SELECT: Encoding = Encoding::new(".. 011010100 ......... 0 ...........");
const COMPARE: Encoding = Encoding::new(".. 111010010 .......... 0 ..... 0 ....");
const CFINV: u32 = 0xd500_401f;
const XAFLAG: u32 = 0xd500_403f;
const AXFLAG: u32 = 0xd500_405f;

pub fn decode(_addr: u64, word: u32) -> Result<Option<CondOp>, DecodeError> {
    if SELECT.matches(word) {
        let kind = match (bit(word, 30), bit(word, 10)) {
            (false, false) => CsKind::Sel,
            (false, true) => CsKind::Inc,
            (true, false) => CsKind::Inv,
            (true, true) => CsKind::Neg,
        };
        return Ok(Some(CondOp::Select {
            width: Width::of_insn(word),
            kind,
            rd: Reg::from_bits(word),
            rn: Reg::from_bits(word >> RN),
            rm: Reg::from_bits(word >> RM),
            cond: Cond::from_bits(field(word, 12, 4)),
        }));
    }
    if COMPARE.matches(word) {
        let is_imm = bit(word, 11);
        let rhs = if is_imm {
            CcmpRhs::Imm(field(word, 16, 5) as u8)
        } else {
            CcmpRhs::Reg(Reg::from_bits(word >> RM))
        };
        return Ok(Some(CondOp::Ccmp {
            width: Width::of_insn(word),
            add: !bit(word, 30),
            rn: Reg::from_bits(word >> RN),
            rhs,
            nzcv: Nzcv { n: bit(word, 3), z: bit(word, 2), c: bit(word, 1), v: bit(word, 0) },
            cond: Cond::from_bits(field(word, 12, 4)),
        }));
    }
    match word {
        CFINV => Ok(Some(CondOp::Cfinv)),
        AXFLAG => Ok(Some(CondOp::Axflag)),
        XAFLAG => Ok(Some(CondOp::Xaflag)),
        _ => Ok(None),
    }
}
