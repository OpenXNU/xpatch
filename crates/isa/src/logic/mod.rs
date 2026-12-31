pub mod cases;
pub mod decode;
pub mod lift;

use arm64::{Reg, Shift, SpReg, Width};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BitOp {
    And,
    Orr,
    Eor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveKind {
    Zero,
    Not,
    Keep,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BitfieldKind {
    Signed,
    Insert,
    Unsigned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VarShiftOp {
    Lsl,
    Lsr,
    Asr,
    Ror,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Rbit,
    Rev16,
    Rev32,
    Rev,
    Clz,
    Cls,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Logic {
    Imm {
        width: Width,
        op: BitOp,
        set_flags: bool,
        rd: SpReg,
        rn: Reg,
        imm: u64,
    },
    ShiftedReg {
        width: Width,
        op: BitOp,
        invert_rm: bool,
        set_flags: bool,
        rd: Reg,
        rn: Reg,
        rm: Reg,
        shift: Shift,
    },
    MoveWide {
        width: Width,
        kind: MoveKind,
        rd: Reg,
        imm16: u16,
        shift: u8,
    },
    Bitfield {
        width: Width,
        kind: BitfieldKind,
        rd: Reg,
        rn: Reg,
        immr: u8,
        imms: u8,
    },
    VarShift {
        width: Width,
        op: VarShiftOp,
        rd: Reg,
        rn: Reg,
        rm: Reg,
    },
    Extr {
        width: Width,
        rd: Reg,
        rn: Reg,
        rm: Reg,
        lsb: u8,
    },
    Unary {
        width: Width,
        op: UnaryOp,
        rd: Reg,
        rn: Reg,
    },
    Rmif {
        rn: Reg,
        lsb: u8,
        mask: u8,
    },
    Setf {
        half: bool,
        rn: Reg,
    },
    Pac {
        rd: Reg,
        rn: Option<SpReg>,
    },
}
