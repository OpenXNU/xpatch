//! Common short sequence compression: minimum, maximum and bit counts of integers.
pub mod decode;
pub mod lift;

use arm64::{Reg, Width};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MinMax {
    Smax,
    Umax,
    Smin,
    Umin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Ctz,
    Cnt,
    Abs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rhs {
    Reg(Reg),
    Imm(i64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cssc {
    MinMax { width: Width, op: MinMax, rd: Reg, rn: Reg, rhs: Rhs },
    Unary { width: Width, op: UnaryOp, rd: Reg, rn: Reg },
}
