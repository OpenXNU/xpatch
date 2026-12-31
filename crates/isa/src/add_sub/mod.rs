pub mod cases;
pub mod decode;
pub mod lift;

use arm64::{Extend, Reg, Shift, SpReg, Width};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddSub {
    Imm {
        width: Width,
        sub: bool,
        set_flags: bool,
        rd: SpReg,
        rn: SpReg,
        imm: u64,
    },
    ShiftedReg {
        width: Width,
        sub: bool,
        set_flags: bool,
        rd: Reg,
        rn: Reg,
        rm: Reg,
        shift: Shift,
    },
    ExtendedReg {
        width: Width,
        sub: bool,
        set_flags: bool,
        rd: SpReg,
        rn: SpReg,
        rm: Reg,
        extend: Extend,
        shift: u8,
    },
    PcRel {
        rd: Reg,
        target: u64,
        /// `adrp`, which only gives the start of the page.
        page: bool,
    },
    Carry {
        width: Width,
        sub: bool,
        set_flags: bool,
        rd: Reg,
        rn: Reg,
        rm: Reg,
    },
}
