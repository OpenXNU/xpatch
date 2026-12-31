use super::{BitOp, BitfieldKind, Logic, MoveKind, UnaryOp, VarShiftOp};
use arm64::bits::{RM, RN, bit, decode_bitmask, field};
use arm64::{DecodeError, Encoding, Reg, Shift, SpReg, Width};

const IMMEDIATE: Encoding = Encoding::new("... 100100 .......................");
const SHIFTED_REG: Encoding = Encoding::new("... 01010 ........................");
const MOVE_WIDE: Encoding = Encoding::new("... 100101 .......................");
const BITFIELD: Encoding = Encoding::new("... 100110 .......................");
const VARIABLE_SHIFT: Encoding = Encoding::new(". 0011010110 ..... 0010 ............");
const EXTRACT: Encoding = Encoding::new(". 00100111 . 0 ..... ...... ..........");
const DP_1SRC: Encoding = Encoding::new(". 101101011000000000 ... ..........");
const PAC_TWO_REG: Encoding = Encoding::new("1101101011000001000 ... ..........");
const PAC_ONE_REG: Encoding = Encoding::new("1101101011000001001 ... 11111 .....");
const XPAC: Encoding = Encoding::new("110110101100000101000 . 11111 .....");
const RMIF: Encoding = Encoding::new("10111010000 ...... 00001 ..... 0 ....");
const SETF: Encoding = Encoding::new("00111010000000000 . 0010 ..... 01101");

pub fn decode(addr: u64, word: u32) -> Result<Option<Logic>, DecodeError> {
    if IMMEDIATE.matches(word) {
        return decode_imm(addr, word).map(Some);
    }
    if SHIFTED_REG.matches(word) {
        return decode_shifted_reg(addr, word).map(Some);
    }
    if MOVE_WIDE.matches(word) {
        return decode_move_wide(addr, word).map(Some);
    }
    if BITFIELD.matches(word) {
        return decode_bitfield(addr, word).map(Some);
    }
    if VARIABLE_SHIFT.matches(word) {
        return Ok(Some(decode_var_shift(word)));
    }
    if EXTRACT.matches(word) {
        return Ok(decode_extr(word));
    }
    if DP_1SRC.matches(word) {
        return Ok(decode_dp_1src(word));
    }
    if PAC_TWO_REG.matches(word) {
        return Ok(Some(Logic::Pac {
            rd: Reg::from_bits(word),
            rn: Some(SpReg::from_bits(word >> RN)),
        }));
    }
    if PAC_ONE_REG.matches(word) || XPAC.matches(word) {
        return Ok(Some(Logic::Pac { rd: Reg::from_bits(word), rn: None }));
    }
    if RMIF.matches(word) {
        return Ok(Some(Logic::Rmif {
            rn: Reg::from_bits(word >> RN),
            lsb: field(word, 15, 6) as u8,
            mask: field(word, 0, 4) as u8,
        }));
    }
    if SETF.matches(word) {
        return Ok(Some(Logic::Setf { half: bit(word, 14), rn: Reg::from_bits(word >> RN) }));
    }
    Ok(None)
}

fn decode_imm(addr: u64, word: u32) -> Result<Logic, DecodeError> {
    let width = Width::of_insn(word);
    let opc = field(word, 29, 2);
    let n = field(word, 22, 1);
    let immr = field(word, 16, 6);
    let imms = field(word, 10, 6);
    let imm = decode_bitmask(n, immr, imms, width)
        .ok_or_else(|| DecodeError::new(addr, word, "invalid logical bitmask immediate"))?;
    let (op, set_flags) = match opc {
        0 => (BitOp::And, false),
        1 => (BitOp::Orr, false),
        2 => (BitOp::Eor, false),
        _ => (BitOp::And, true),
    };
    Ok(Logic::Imm {
        width,
        op,
        set_flags,
        rd: SpReg::from_bits(word),
        rn: Reg::from_bits(word >> RN),
        imm,
    })
}

fn decode_shifted_reg(addr: u64, word: u32) -> Result<Logic, DecodeError> {
    let width = Width::of_insn(word);
    let opc = field(word, 29, 2);
    let stype = field(word, 22, 2);
    let invert_rm = bit(word, 21);
    let amt = field(word, 10, 6) as u8;
    if amt >= width.bits() as u8 {
        return Err(DecodeError::new(addr, word, "logical shift amount out of range"));
    }
    let shift = match stype {
        0 => Shift::Lsl(amt),
        1 => Shift::Lsr(amt),
        2 => Shift::Asr(amt),
        _ => Shift::Ror(amt),
    };
    let (op, set_flags) = match opc {
        0 => (BitOp::And, false),
        1 => (BitOp::Orr, false),
        2 => (BitOp::Eor, false),
        _ => (BitOp::And, true),
    };
    Ok(Logic::ShiftedReg {
        width,
        op,
        invert_rm,
        set_flags,
        rd: Reg::from_bits(word),
        rn: Reg::from_bits(word >> RN),
        rm: Reg::from_bits(word >> RM),
        shift,
    })
}

fn decode_move_wide(addr: u64, word: u32) -> Result<Logic, DecodeError> {
    let width = Width::of_insn(word);
    let hw = field(word, 21, 2) as u8;
    if matches!(width, Width::W32) && hw >= 2 {
        return Err(DecodeError::new(addr, word, "32-bit move wide hw >= 2"));
    }
    let kind = match field(word, 29, 2) {
        0 => MoveKind::Not,
        2 => MoveKind::Zero,
        3 => MoveKind::Keep,
        _ => return Err(DecodeError::new(addr, word, "reserved move wide opc")),
    };
    Ok(Logic::MoveWide {
        width,
        kind,
        rd: Reg::from_bits(word),
        imm16: field(word, 5, 16) as u16,
        shift: hw * 16,
    })
}

fn decode_bitfield(addr: u64, word: u32) -> Result<Logic, DecodeError> {
    if field(word, 31, 1) != field(word, 22, 1) {
        return Err(DecodeError::new(addr, word, "bitfield sf != N"));
    }
    let width = Width::of_insn(word);
    let immr = field(word, 16, 6) as u8;
    let imms = field(word, 10, 6) as u8;
    if immr >= width.bits() as u8 || imms >= width.bits() as u8 {
        return Err(DecodeError::new(addr, word, "bitfield immediate out of range"));
    }
    let kind = match field(word, 29, 2) {
        0 => BitfieldKind::Signed,
        1 => BitfieldKind::Insert,
        2 => BitfieldKind::Unsigned,
        _ => return Err(DecodeError::new(addr, word, "reserved bitfield opc")),
    };
    Ok(Logic::Bitfield {
        width,
        kind,
        rd: Reg::from_bits(word),
        rn: Reg::from_bits(word >> RN),
        immr,
        imms,
    })
}

fn decode_var_shift(word: u32) -> Logic {
    let op = match field(word, 10, 2) {
        0 => VarShiftOp::Lsl,
        1 => VarShiftOp::Lsr,
        2 => VarShiftOp::Asr,
        _ => VarShiftOp::Ror,
    };
    Logic::VarShift {
        width: Width::of_insn(word),
        op,
        rd: Reg::from_bits(word),
        rn: Reg::from_bits(word >> RN),
        rm: Reg::from_bits(word >> RM),
    }
}

fn decode_extr(word: u32) -> Option<Logic> {
    if field(word, 31, 1) != field(word, 22, 1) {
        return None;
    }
    let width = Width::of_insn(word);
    let lsb = field(word, 10, 6) as u8;
    if lsb >= width.bits() as u8 {
        return None;
    }
    Some(Logic::Extr {
        width,
        rd: Reg::from_bits(word),
        rn: Reg::from_bits(word >> RN),
        rm: Reg::from_bits(word >> RM),
        lsb,
    })
}

fn decode_dp_1src(word: u32) -> Option<Logic> {
    let width = Width::of_insn(word);
    let op = match (width, field(word, 10, 3)) {
        (_, 0) => UnaryOp::Rbit,
        (_, 1) => UnaryOp::Rev16,
        (Width::W32, 2) => UnaryOp::Rev,
        (Width::X64, 2) => UnaryOp::Rev32,
        (Width::X64, 3) => UnaryOp::Rev,
        (_, 4) => UnaryOp::Clz,
        (_, 5) => UnaryOp::Cls,
        _ => return None,
    };
    Some(Logic::Unary { width, op, rd: Reg::from_bits(word), rn: Reg::from_bits(word >> RN) })
}
