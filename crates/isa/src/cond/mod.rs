pub mod cases;
pub mod decode;
pub mod lift;

use arm64::{Cond, Reg, Width};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CsKind {
    Sel,
    Inc,
    Inv,
    Neg,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CcmpRhs {
    Reg(Reg),
    Imm(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Nzcv {
    pub n: bool,
    pub z: bool,
    pub c: bool,
    pub v: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CondOp {
    Select { width: Width, kind: CsKind, rd: Reg, rn: Reg, rm: Reg, cond: Cond },
    Ccmp { width: Width, add: bool, rn: Reg, rhs: CcmpRhs, nzcv: Nzcv, cond: Cond },
    Cfinv,
    Axflag,
    Xaflag,
}
