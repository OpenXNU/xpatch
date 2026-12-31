use crate::Val;
use arm64::{Arrangement, LaneSize, Width};
use core::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IrType {
    I1,
    I8,
    I16,
    I32,
    I64,
    I128,
    F16,
    F32,
    F64,
    Ptr,
    Vec(u8, ScalarTy),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScalarTy {
    I8,
    I16,
    I32,
    I64,
    F16,
    F32,
    F64,
}

impl IrType {
    pub const V128: Self = Self::Vec(2, ScalarTy::I64);

    #[must_use]
    pub const fn from_width(w: Width) -> Self {
        match w {
            Width::W32 => Self::I32,
            Width::X64 => Self::I64,
        }
    }

    #[must_use]
    pub const fn fp_from_width(w: Width) -> Self {
        match w {
            Width::W32 => Self::F32,
            Width::X64 => Self::F64,
        }
    }

    #[must_use]
    pub const fn from_lane(lane: LaneSize) -> Self {
        match lane {
            LaneSize::B8 => Self::I8,
            LaneSize::H16 => Self::I16,
            LaneSize::S32 => Self::I32,
            LaneSize::D64 => Self::I64,
        }
    }

    #[must_use]
    pub const fn vec_int(arr: Arrangement) -> Self {
        let scalar = match arr.lane {
            LaneSize::B8 => ScalarTy::I8,
            LaneSize::H16 => ScalarTy::I16,
            LaneSize::S32 => ScalarTy::I32,
            LaneSize::D64 => ScalarTy::I64,
        };
        Self::Vec(arr.lanes(), scalar)
    }

    #[must_use]
    pub const fn vec_fp(arr: Arrangement) -> Option<Self> {
        match arr.lane {
            LaneSize::H16 => Some(Self::Vec(arr.lanes(), ScalarTy::F16)),
            LaneSize::S32 => Some(Self::Vec(arr.lanes(), ScalarTy::F32)),
            LaneSize::D64 => Some(Self::Vec(arr.lanes(), ScalarTy::F64)),
            LaneSize::B8 => None,
        }
    }

    #[must_use]
    pub const fn lane(self) -> Self {
        match self {
            Self::Vec(_, scalar) => match scalar {
                ScalarTy::I8 => Self::I8,
                ScalarTy::I16 => Self::I16,
                ScalarTy::I32 => Self::I32,
                ScalarTy::I64 => Self::I64,
                ScalarTy::F16 => Self::F16,
                ScalarTy::F32 => Self::F32,
                ScalarTy::F64 => Self::F64,
            },
            scalar => scalar,
        }
    }

    /// The name of the type in intrinsics.
    #[must_use]
    pub fn suffix(self) -> String {
        match self {
            Self::F16 => "f16".to_string(),
            Self::F32 => "f32".to_string(),
            Self::F64 => "f64".to_string(),
            Self::Vec(n, _) => format!("v{n}{}", self.lane().suffix()),
            other => other.to_string(),
        }
    }

    #[must_use]
    pub fn compare_result(self) -> String {
        match self {
            Self::Vec(n, _) => format!("<{n} x i1>"),
            _ => "i1".to_string(),
        }
    }

    #[must_use]
    pub const fn all_ones(self) -> Val {
        match self {
            Self::I1 => Val::Bool(true),
            _ => Val::Int(-1),
        }
    }

    #[must_use]
    pub const fn signed_min(self) -> Val {
        match self {
            Self::I32 => Val::Int(i32::MIN as i64),
            _ => Val::Int(i64::MIN),
        }
    }
}

impl fmt::Display for ScalarTy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::I8 => "i8",
            Self::I16 => "i16",
            Self::I32 => "i32",
            Self::I64 => "i64",
            Self::F16 => "half",
            Self::F32 => "float",
            Self::F64 => "double",
        })
    }
}

impl fmt::Display for IrType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::I1 => f.write_str("i1"),
            Self::I8 => f.write_str("i8"),
            Self::I16 => f.write_str("i16"),
            Self::I32 => f.write_str("i32"),
            Self::I64 => f.write_str("i64"),
            Self::I128 => f.write_str("i128"),
            Self::F16 => f.write_str("half"),
            Self::F32 => f.write_str("float"),
            Self::F64 => f.write_str("double"),
            Self::Ptr => f.write_str("ptr"),
            Self::Vec(n, scalar) => write!(f, "<{n} x {scalar}>"),
        }
    }
}
