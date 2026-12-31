use super::Branch;
use arm64::bits::{RN, bit, field, sign_extend};
use arm64::{Cond, DecodeError, Encoding, INSN_BYTES, Reg, Width};

const UNCONDITIONAL: Encoding = Encoding::new(". 00101 ..........................");
const CONDITIONAL: Encoding = Encoding::new("01010100 ................... 0 ....");
const COMPARE_ZERO: Encoding = Encoding::new(". 011010 .........................");
const TEST_BIT: Encoding = Encoding::new(". 011011 .........................");
const RETURN: Encoding = Encoding::new("1101011001011111000000 ..... 00000");
const RETURN_AUTHENTICATED: Encoding = Encoding::new("110101100101111100001 . 1111111111");
const CALL_REG: Encoding = Encoding::new("1101011000111111000000 ..... 00000");
const CALL_REG_AUTHENTICATED: Encoding = Encoding::new("1101011 . 0011111100001 . ..... .....");
const JUMP_REG: Encoding = Encoding::new("1101011000011111000000 ..... 00000");
const JUMP_REG_AUTHENTICATED: Encoding = Encoding::new("1101011 . 0001111100001 . ..... .....");
const BREAKPOINT: Encoding = Encoding::new("11010100001 ................ 00000");
const HINT: Encoding = Encoding::new("11010101000000110010 ....... 11111");

fn branch_target(addr: u64, word: u32, lo: u32, width: u32) -> u64 {
    let insns = sign_extend(field(word, lo, width), width);
    addr.wrapping_add_signed(insns * INSN_BYTES as i64)
}

pub fn decode(addr: u64, word: u32) -> Result<Option<Branch>, DecodeError> {
    if UNCONDITIONAL.matches(word) {
        let target = branch_target(addr, word, 0, 26);
        return Ok(Some(if bit(word, 31) {
            Branch::Call { target }
        } else {
            Branch::Uncond { target }
        }));
    }
    if CONDITIONAL.matches(word) {
        let target = branch_target(addr, word, 5, 19);
        return Ok(Some(Branch::Cond { cond: Cond::from_bits(field(word, 0, 4)), target }));
    }
    if COMPARE_ZERO.matches(word) {
        let target = branch_target(addr, word, 5, 19);
        return Ok(Some(Branch::CompareZero {
            width: Width::of_insn(word),
            non_zero: bit(word, 24),
            rt: Reg::from_bits(word),
            target,
        }));
    }
    if TEST_BIT.matches(word) {
        let target = branch_target(addr, word, 5, 14);
        let b5 = field(word, 31, 1);
        let b40 = field(word, 19, 5);
        return Ok(Some(Branch::TestBit {
            non_zero: bit(word, 24),
            rt: Reg::from_bits(word),
            bit: ((b5 << 5) | b40) as u8,
            target,
        }));
    }
    if RETURN.matches(word) {
        return Ok(Some(Branch::Ret { rn: Reg::from_bits(word >> RN) }));
    }
    if RETURN_AUTHENTICATED.matches(word) {
        return Ok(Some(Branch::Ret { rn: Reg::LR }));
    }
    let rn = Reg::from_bits(word >> RN);
    if CALL_REG.matches(word)
        || (CALL_REG_AUTHENTICATED.matches(word) && (bit(word, 24) || field(word, 0, 5) == 31))
    {
        return Ok(Some(Branch::CallReg { rn }));
    }
    if JUMP_REG.matches(word)
        || (JUMP_REG_AUTHENTICATED.matches(word) && (bit(word, 24) || field(word, 0, 5) == 31))
    {
        return Ok(Some(Branch::JumpReg { rn }));
    }
    if BREAKPOINT.matches(word) {
        return Ok(Some(Branch::Trap));
    }
    if HINT.matches(word) {
        return Ok(Some(Branch::Nop));
    }
    Ok(None)
}
