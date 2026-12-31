pub mod cases;
pub mod decode;
pub mod lift;

use arm64::{Cond, Reg, Width};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Branch {
    Uncond { target: u64 },
    Call { target: u64 },
    Cond { cond: Cond, target: u64 },
    CompareZero { width: Width, non_zero: bool, rt: Reg, target: u64 },
    TestBit { non_zero: bool, rt: Reg, bit: u8, target: u64 },
    Ret { rn: Reg },
    CallReg { rn: Reg },
    JumpReg { rn: Reg },
    Trap,
    Nop,
}
