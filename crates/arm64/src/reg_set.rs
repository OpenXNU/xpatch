use crate::{Reg, SpReg, VecReg};
use core::fmt;
use core::ops::{BitAnd, BitOr, BitOrAssign, RangeInclusive, Sub};

const GP_COUNT: u8 = 32;
const VEC_COUNT: u8 = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PhysReg {
    Gp(u8),
    Vec(u8),
}

impl PhysReg {
    pub const SP: Self = Self::Gp(SpReg::SP.index());

    const fn bit(self) -> u64 {
        match self {
            Self::Gp(n) => 1 << n,
            Self::Vec(n) => 1 << (GP_COUNT + n),
        }
    }
}

impl fmt::Display for PhysReg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Gp(n) => write!(f, "r{n}"),
            Self::Vec(n) => write!(f, "v{n}"),
        }
    }
}

impl From<SpReg> for PhysReg {
    fn from(r: SpReg) -> Self {
        Self::Gp(r.index())
    }
}

impl From<VecReg> for PhysReg {
    fn from(r: VecReg) -> Self {
        Self::Vec(r.index())
    }
}

/// The zero register is never a member, because it holds no state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RegSet(u64);

impl RegSet {
    pub const EMPTY: Self = Self(0);
    pub const ALL: Self = Self(u64::MAX);
    pub const SP: Self = Self(PhysReg::SP.bit());

    #[must_use]
    pub const fn gp(regs: RangeInclusive<u8>) -> Self {
        let (mut set, mut n) = (0, *regs.start());
        while n <= *regs.end() {
            set |= PhysReg::Gp(n).bit();
            n += 1;
        }
        Self(set)
    }

    #[must_use]
    pub const fn vec(regs: RangeInclusive<u8>) -> Self {
        let (mut set, mut n) = (0, *regs.start());
        while n <= *regs.end() {
            set |= PhysReg::Vec(n).bit();
            n += 1;
        }
        Self(set)
    }

    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[must_use]
    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    pub fn insert(&mut self, regs: impl Into<Self>) {
        *self = self.union(regs.into());
    }

    #[must_use]
    pub const fn contains(self, reg: PhysReg) -> bool {
        self.0 & reg.bit() != 0
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[must_use]
    pub const fn is_subset(self, other: Self) -> bool {
        self.without(other).is_empty()
    }

    pub fn iter(self) -> impl Iterator<Item = PhysReg> {
        let gp = (0..GP_COUNT).map(PhysReg::Gp);
        let vec = (0..VEC_COUNT).map(PhysReg::Vec);
        gp.chain(vec).filter(move |&r| self.contains(r))
    }
}

impl fmt::Display for RegSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, reg) in self.iter().enumerate() {
            write!(f, "{}{reg}", if i == 0 { "" } else { ", " })?;
        }
        Ok(())
    }
}

impl From<Reg> for RegSet {
    fn from(r: Reg) -> Self {
        if r.is_zero() { Self::EMPTY } else { Self(PhysReg::Gp(r.index()).bit()) }
    }
}

impl<R: Into<PhysReg>> From<R> for RegSet {
    fn from(r: R) -> Self {
        Self(r.into().bit())
    }
}

impl BitOr for RegSet {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        self.union(rhs)
    }
}

impl BitOrAssign for RegSet {
    fn bitor_assign(&mut self, rhs: Self) {
        *self = self.union(rhs);
    }
}

impl BitAnd for RegSet {
    type Output = Self;
    fn bitand(self, rhs: Self) -> Self {
        Self(self.0 & rhs.0)
    }
}

impl Sub for RegSet {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        self.without(rhs)
    }
}
