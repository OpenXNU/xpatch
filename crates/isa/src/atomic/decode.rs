use super::AtomicOp;
use crate::load_store::MemSize;
use arm64::bits::{RA, RM, RN, bit, field, sign_extend};
use arm64::{DecodeError, Encoding, Reg, SpReg, Width};
use ir::ops;

const LSE_RMW: Encoding = Encoding::new(".. 111000 .. 1 ..... 0 ... 00 ..........");
const LSE_SWP: Encoding = Encoding::new(".. 111000 .. 1 ..... 100000 ..........");
const CAS: Encoding = Encoding::new(".. 0010001 . 1 ..... . 11111 ..........");
const CASP: Encoding = Encoding::new("0 . 0010000 . 1 ..... . 11111 ..........");
const LDAR: Encoding = Encoding::new(".. 00100011011111 . 11111 ..........");
/// Like `ldar`, but an earlier `stlr` to another address can finish later.
const LDAPR: Encoding = Encoding::new(".. 11100010111111110000 ..........");
const STLR: Encoding = Encoding::new(".. 00100010011111 . 11111 ..........");
const LDAPSTL_UR: Encoding = Encoding::new(".. 011001 .. 0 ......... 00 ..........");
const LDXR: Encoding = Encoding::new(".. 00100001011111 . 11111 ..........");
const STXR: Encoding = Encoding::new(".. 001000000 ..... . 11111 ..........");
const LDXP: Encoding = Encoding::new("1 . 00100001111111 . ..... ..........");
const STXP: Encoding = Encoding::new("1 . 001000001 ..... . ..... ..........");
const BARRIER: Encoding = Encoding::new("11010101000000110011 .... ... 11111");
const SB: u32 = 0xd503_30ff;
const SIZE: u32 = 30;
const CLREX: u32 = 0b010;
const DSB: u32 = 0b100;
const DMB: u32 = 0b101;
const ISB: u32 = 0b110;

pub fn decode(_addr: u64, word: u32) -> Result<Option<AtomicOp>, DecodeError> {
    if let Some(op) = decode_lse(word) {
        return Ok(Some(op));
    }
    if let Some(op) = decode_ordered(word) {
        return Ok(Some(op));
    }
    if let Some(op) = decode_exclusive(word) {
        return Ok(Some(op));
    }
    if word == SB {
        return Ok(Some(AtomicOp::Fence));
    }
    if BARRIER.matches(word) {
        return Ok(match field(word, 5, 3) {
            CLREX => Some(AtomicOp::ClearExcl),
            DSB | DMB | ISB => Some(AtomicOp::Fence),
            _ => None,
        });
    }
    Ok(None)
}

fn decode_lse(word: u32) -> Option<AtomicOp> {
    let rs = Reg::from_bits(word >> RM);
    let rn = SpReg::from_bits(word >> RN);
    let rt = Reg::from_bits(word);
    if LSE_RMW.matches(word) {
        let (op, invert) = match field(word, 12, 3) {
            0 => (ops::AtomicOp::Add, false),
            1 => (ops::AtomicOp::And, true),
            2 => (ops::AtomicOp::Xor, false),
            3 => (ops::AtomicOp::Or, false),
            4 => (ops::AtomicOp::Max, false),
            5 => (ops::AtomicOp::Min, false),
            6 => (ops::AtomicOp::Umax, false),
            _ => (ops::AtomicOp::Umin, false),
        };
        return Some(AtomicOp::Rmw { op, size: size(word), invert, rs, rt, rn });
    }
    if LSE_SWP.matches(word) {
        return Some(AtomicOp::Rmw {
            op: ops::AtomicOp::Xchg,
            size: size(word),
            invert: false,
            rs,
            rt,
            rn,
        });
    }
    if CAS.matches(word) {
        return Some(AtomicOp::Cas { size: size(word), rs, rt, rn });
    }
    if CASP.matches(word) && (rs.index() & 1) == 0 && (rt.index() & 1) == 0 {
        return Some(AtomicOp::Casp { width: atomic_width(word), rs, rt, rn });
    }
    None
}

fn decode_ordered(word: u32) -> Option<AtomicOp> {
    let rn = SpReg::from_bits(word >> RN);
    let rt = Reg::from_bits(word);
    if LDAR.matches(word) || LDAPR.matches(word) {
        return Some(AtomicOp::Load { size: size(word), signed: None, offset: 0, rt, rn });
    }
    if STLR.matches(word) {
        return Some(AtomicOp::Store { size: size(word), offset: 0, rt, rn });
    }
    if LDAPSTL_UR.matches(word) {
        let sz = size(word);
        let offset = sign_extend(field(word, 12, 9), 9);
        return match (sz, field(word, 22, 2)) {
            (_, 0) => Some(AtomicOp::Store { size: sz, offset, rt, rn }),
            (_, 1) => Some(AtomicOp::Load { size: sz, signed: None, offset, rt, rn }),
            (MemSize::B8 | MemSize::H16 | MemSize::W32, 2) => {
                Some(AtomicOp::Load { size: sz, signed: Some(Width::X64), offset, rt, rn })
            }
            (MemSize::B8 | MemSize::H16, 3) => {
                Some(AtomicOp::Load { size: sz, signed: Some(Width::W32), offset, rt, rn })
            }
            _ => None,
        };
    }
    None
}

fn decode_exclusive(word: u32) -> Option<AtomicOp> {
    let rn = SpReg::from_bits(word >> RN);
    let rt = Reg::from_bits(word);
    if LDXR.matches(word) {
        return Some(AtomicOp::LoadExcl { size: size(word), rt, rn });
    }
    if STXR.matches(word) {
        return Some(AtomicOp::StoreExcl {
            size: size(word),
            rs: Reg::from_bits(word >> RM),
            rt,
            rn,
        });
    }
    if LDXP.matches(word) {
        return Some(AtomicOp::LoadExclPair {
            width: atomic_width(word),
            rt,
            rt2: Reg::from_bits(word >> RA),
            rn,
        });
    }
    if STXP.matches(word) {
        return Some(AtomicOp::StoreExclPair {
            width: atomic_width(word),
            rs: Reg::from_bits(word >> RM),
            rt,
            rt2: Reg::from_bits(word >> RA),
            rn,
        });
    }
    None
}

const fn size(word: u32) -> MemSize {
    match field(word, SIZE, 2) {
        0 => MemSize::B8,
        1 => MemSize::H16,
        2 => MemSize::W32,
        _ => MemSize::X64,
    }
}

const fn atomic_width(word: u32) -> Width {
    if bit(word, 30) { Width::X64 } else { Width::W32 }
}
