use super::AddSub;
use arm64::bits::{RM, RN, bit, field, sign_extend};
use arm64::{DecodeError, Encoding, Extend, Reg, Shift, SpReg, Width};

const PC_RELATIVE: Encoding = Encoding::new("... 10000 ........................");
const IMMEDIATE: Encoding = Encoding::new("... 100010 .......................");
const SHIFTED_REG: Encoding = Encoding::new("... 01011 .. 0 .....................");
const EXTENDED_REG: Encoding = Encoding::new("... 01011001 .....................");
const WITH_CARRY: Encoding = Encoding::new("... 11010000 ..... 000000 ..........");
const PAGE_BYTES: u64 = 4096;
const MAX_EXTENDED_SHIFT: u8 = 4;

pub fn decode(addr: u64, word: u32) -> Result<Option<AddSub>, DecodeError> {
    if PC_RELATIVE.matches(word) {
        return Ok(Some(decode_pcrel(addr, word)));
    }
    if IMMEDIATE.matches(word) {
        return decode_imm(addr, word).map(Some);
    }
    if SHIFTED_REG.matches(word) {
        return decode_shifted_reg(addr, word).map(Some);
    }
    if EXTENDED_REG.matches(word) {
        return decode_extended_reg(addr, word).map(Some);
    }
    if WITH_CARRY.matches(word) {
        return Ok(Some(AddSub::Carry {
            width: Width::of_insn(word),
            sub: bit(word, 30),
            set_flags: bit(word, 29),
            rd: Reg::from_bits(word),
            rn: Reg::from_bits(word >> RN),
            rm: Reg::from_bits(word >> RM),
        }));
    }
    Ok(None)
}

fn decode_pcrel(addr: u64, word: u32) -> AddSub {
    let is_adrp = bit(word, 31);
    let immlo = field(word, 29, 2);
    let immhi = field(word, 5, 19);
    let imm21 = sign_extend((immhi << 2) | immlo, 21);
    let target = if is_adrp {
        (addr & !(PAGE_BYTES - 1)).wrapping_add_signed(imm21 * PAGE_BYTES as i64)
    } else {
        addr.wrapping_add_signed(imm21)
    };
    AddSub::PcRel { rd: Reg::from_bits(word), target, page: is_adrp }
}

fn decode_imm(addr: u64, word: u32) -> Result<AddSub, DecodeError> {
    let width = Width::of_insn(word);
    let sub = bit(word, 30);
    let set_flags = bit(word, 29);
    let sh = field(word, 22, 1);
    if bit(word, 23) {
        return Err(DecodeError::new(addr, word, "reserved add/sub immediate shift"));
    }
    let imm = u64::from(field(word, 10, 12)) << (sh * 12);
    Ok(AddSub::Imm {
        width,
        sub,
        set_flags,
        rd: SpReg::from_bits(word),
        rn: SpReg::from_bits(word >> RN),
        imm,
    })
}

fn decode_shifted_reg(addr: u64, word: u32) -> Result<AddSub, DecodeError> {
    let width = Width::of_insn(word);
    let sub = bit(word, 30);
    let set_flags = bit(word, 29);
    let stype = field(word, 22, 2);
    let amt = field(word, 10, 6) as u8;
    if amt >= width.bits() as u8 {
        return Err(DecodeError::new(addr, word, "add/sub shift out of range"));
    }
    let shift = match stype {
        0 => Shift::Lsl(amt),
        1 => Shift::Lsr(amt),
        2 => Shift::Asr(amt),
        _ => return Err(DecodeError::new(addr, word, "reserved add/sub shift type")),
    };
    Ok(AddSub::ShiftedReg {
        width,
        sub,
        set_flags,
        rd: Reg::from_bits(word),
        rn: Reg::from_bits(word >> RN),
        rm: Reg::from_bits(word >> RM),
        shift,
    })
}

fn decode_extended_reg(addr: u64, word: u32) -> Result<AddSub, DecodeError> {
    let opt = field(word, 22, 2);
    if opt != 0 {
        return Err(DecodeError::new(addr, word, "reserved add/sub extended opt"));
    }
    let shift = field(word, 10, 3) as u8;
    if shift > MAX_EXTENDED_SHIFT {
        return Err(DecodeError::new(addr, word, "add/sub extended shift > 4"));
    }
    Ok(AddSub::ExtendedReg {
        width: Width::of_insn(word),
        sub: bit(word, 30),
        set_flags: bit(word, 29),
        rd: SpReg::from_bits(word),
        rn: SpReg::from_bits(word >> RN),
        rm: Reg::from_bits(word >> RM),
        extend: Extend::from_bits(field(word, 13, 3)),
        shift,
    })
}
