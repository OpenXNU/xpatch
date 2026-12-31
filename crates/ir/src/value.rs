use core::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Val {
    Temp(u32),
    Int(i64),
    Bool(bool),
    Zero,
    Undef,
    Poison,
}

impl fmt::Display for Val {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Temp(id) => write!(f, "%t{id}"),
            Self::Int(n) => write!(f, "{n}"),
            Self::Bool(b) => write!(f, "{b}"),
            Self::Zero => f.write_str("zeroinitializer"),
            Self::Undef => f.write_str("undef"),
            Self::Poison => f.write_str("poison"),
        }
    }
}

macro_rules! val_from_int {
    ($($t:ty),+) => {
        $(impl From<$t> for Val {
            fn from(n: $t) -> Self {
                Self::Int(n.into())
            }
        })+
    };
}
val_from_int!(i32, i64, u8, u32);

impl From<u64> for Val {
    fn from(n: u64) -> Self {
        Self::Int(n as i64)
    }
}

impl From<bool> for Val {
    fn from(b: bool) -> Self {
        Self::Bool(b)
    }
}
