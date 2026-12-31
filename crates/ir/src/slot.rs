use crate::IrType;
use arm64::{PhysReg, Reg, SpReg, VecReg};
use core::fmt;
use strum::{Display, EnumIter};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Display, EnumIter)]
pub enum Flag {
    #[strum(serialize = "nf")]
    Negative,
    #[strum(serialize = "zf")]
    Zero,
    #[strum(serialize = "cf")]
    Carry,
    #[strum(serialize = "vf")]
    Overflow,
    /// N != V. LLVM does not find the plain compare again when it is built from N and V.
    #[strum(serialize = "ltf")]
    Less,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Reg(PhysReg),
    Flag(Flag),
}

impl Slot {
    #[must_use]
    pub const fn ty(self) -> IrType {
        match self {
            Self::Reg(PhysReg::Gp(_)) => IrType::I64,
            Self::Reg(PhysReg::Vec(_)) => IrType::V128,
            Self::Flag(_) => IrType::I1,
        }
    }
}

impl fmt::Display for Slot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Reg(r) => r.fmt(f),
            Self::Flag(flag) => flag.fmt(f),
        }
    }
}

impl From<PhysReg> for Slot {
    fn from(r: PhysReg) -> Self {
        Self::Reg(r)
    }
}

impl From<Reg> for Slot {
    fn from(r: Reg) -> Self {
        Self::Reg(PhysReg::Gp(r.index()))
    }
}

impl From<SpReg> for Slot {
    fn from(r: SpReg) -> Self {
        Self::Reg(r.into())
    }
}

impl From<VecReg> for Slot {
    fn from(r: VecReg) -> Self {
        Self::Reg(r.into())
    }
}

impl From<Flag> for Slot {
    fn from(flag: Flag) -> Self {
        Self::Flag(flag)
    }
}
