use core::fmt;

const REG_MASK: u32 = 0x1f;
const ZR_OR_SP: u8 = 31;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Reg(u8);

impl Reg {
    pub const COUNT: usize = ZR_OR_SP as usize;
    pub const XZR: Self = Self(ZR_OR_SP);
    pub const X1: Self = Self(1);
    pub const X16: Self = Self(16);
    pub const LR: Self = Self(30);

    #[must_use]
    pub const fn from_bits(bits: u32) -> Self {
        Self((bits & REG_MASK) as u8)
    }

    #[must_use]
    pub const fn index(self) -> u8 {
        self.0
    }

    #[must_use]
    pub const fn is_zero(self) -> bool {
        self.0 == ZR_OR_SP
    }
}

impl fmt::Display for Reg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0 == ZR_OR_SP { f.write_str("xzr") } else { write!(f, "x{}", self.0) }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SpReg(u8);

impl SpReg {
    pub const SP: Self = Self(ZR_OR_SP);
    pub const FP: Self = Self(29);

    #[must_use]
    pub const fn from_bits(bits: u32) -> Self {
        Self((bits & REG_MASK) as u8)
    }

    #[must_use]
    pub const fn index(self) -> u8 {
        self.0
    }

    #[must_use]
    pub const fn is_sp(self) -> bool {
        self.0 == ZR_OR_SP
    }
}

impl fmt::Display for SpReg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0 == ZR_OR_SP { f.write_str("sp") } else { write!(f, "x{}", self.0) }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VecReg(u8);

impl VecReg {
    #[must_use]
    pub const fn from_bits(bits: u32) -> Self {
        Self((bits & REG_MASK) as u8)
    }

    #[must_use]
    pub const fn index(self) -> u8 {
        self.0
    }
}

impl fmt::Display for VecReg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "v{}", self.0)
    }
}
