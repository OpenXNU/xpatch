use super::MulDiv;
use arm64::bits::{RA, RM, RN, bit, field};
use arm64::{DecodeError, Encoding, Reg, SpReg, Width};

const MULTIPLY_ADD: Encoding = Encoding::new(". 0011011000 .....................");
const MULTIPLY_ADD_LONG: Encoding = Encoding::new("10011011 . 01 .....................");
const MULTIPLY_HIGH: Encoding = Encoding::new("10011011 . 10 ..... 011111 ..........");
const DIVIDE: Encoding = Encoding::new(". 0011010110 ..... 00001 ...........");
const CRC32: Encoding = Encoding::new(". 0011010110 ..... 010 ... ..........");
const PACGA: Encoding = Encoding::new("10011010110 ..... 001100 ..........");

pub fn decode(_addr: u64, word: u32) -> Result<Option<MulDiv>, DecodeError> {
    if MULTIPLY_ADD.matches(word) {
        return Ok(Some(MulDiv::Madd {
            width: Width::of_insn(word),
            sub: bit(word, 15),
            rd: Reg::from_bits(word),
            rn: Reg::from_bits(word >> RN),
            rm: Reg::from_bits(word >> RM),
            ra: Reg::from_bits(word >> RA),
        }));
    }
    if MULTIPLY_ADD_LONG.matches(word) {
        let signed = !bit(word, 23);
        return Ok(Some(MulDiv::MaddLong {
            signed,
            sub: bit(word, 15),
            rd: Reg::from_bits(word),
            rn: Reg::from_bits(word >> RN),
            rm: Reg::from_bits(word >> RM),
            ra: Reg::from_bits(word >> RA),
        }));
    }
    if MULTIPLY_HIGH.matches(word) {
        return Ok(Some(MulDiv::MulHigh {
            signed: !bit(word, 23),
            rd: Reg::from_bits(word),
            rn: Reg::from_bits(word >> RN),
            rm: Reg::from_bits(word >> RM),
        }));
    }
    if DIVIDE.matches(word) {
        return Ok(Some(MulDiv::Div {
            width: Width::of_insn(word),
            signed: bit(word, 10),
            rd: Reg::from_bits(word),
            rn: Reg::from_bits(word >> RN),
            rm: Reg::from_bits(word >> RM),
        }));
    }
    if CRC32.matches(word) || PACGA.matches(word) {
        return Ok(decode_crc_or_pacga(word));
    }
    Ok(None)
}

fn decode_crc_or_pacga(word: u32) -> Option<MulDiv> {
    if PACGA.matches(word) {
        return Some(MulDiv::Pacga {
            rd: Reg::from_bits(word),
            rn: Reg::from_bits(word >> RN),
            rm: SpReg::from_bits(word >> RM),
        });
    }
    let sf = bit(word, 31);
    let sz = field(word, 10, 2);
    if sf != (sz == 3) {
        return None;
    }
    Some(MulDiv::Crc32 {
        castagnoli: bit(word, 12),
        bytes: 1u8 << sz,
        rd: Reg::from_bits(word),
        rn: Reg::from_bits(word >> RN),
        rm: Reg::from_bits(word >> RM),
    })
}
