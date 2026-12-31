pub mod cases;
mod conv;
pub mod decode;
pub mod lift;

use arm64::{Cond, Reg, VecReg, Width};
use ir::IrType;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FpPrecision {
    Half,
    Single,
    Double,
}

impl FpPrecision {
    #[must_use]
    pub const fn ir_type(self) -> IrType {
        match self {
            Self::Half => IrType::F16,
            Self::Single => IrType::F32,
            Self::Double => IrType::F64,
        }
    }

    #[must_use]
    pub const fn int_type(self) -> IrType {
        match self {
            Self::Half => IrType::I16,
            Self::Single => IrType::I32,
            Self::Double => IrType::I64,
        }
    }

    #[must_use]
    pub const fn suffix(self) -> &'static str {
        match self {
            Self::Half => "f16",
            Self::Single => "f32",
            Self::Double => "f64",
        }
    }

    #[must_use]
    pub const fn gp_mov_matches(self, width: Width) -> bool {
        match self {
            Self::Half => true,
            Self::Single => matches!(width, Width::W32),
            Self::Double => matches!(width, Width::X64),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FpBinOp {
    Add,
    Sub,
    Mul,
    Div,
    Nmul,
    Max,
    Min,
    MaxNm,
    MinNm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FpUnaryOp {
    Abs,
    Neg,
    Sqrt,
    Rint(RintMode),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RintMode {
    NearestEven,
    PlusInf,
    MinusInf,
    TowardZero,
    TiesAway,
    Current,
    /// Also sets the flag for inexact results.
    CurrentExact,
    Int32Zero,
    Int32Exact,
    Int64Zero,
    Int64Exact,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntRound {
    NearestEven,
    PlusInf,
    MinusInf,
    TowardZero,
    TiesAway,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FmaOp {
    Madd,
    Msub,
    Nmadd,
    Nmsub,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FpToIntOp {
    pub prec: FpPrecision,
    pub dst_w: Width,
    pub signed: bool,
    pub round: IntRound,
    pub fbits: u8,
    pub rd: Reg,
    pub vn: VecReg,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FloatOp {
    FmovGpToFp { prec: FpPrecision, vd: VecReg, rn: Reg },
    FmovFpToGp { prec: FpPrecision, rd: Reg, vn: VecReg },
    FmovHighGpToFp { vd: VecReg, rn: Reg },
    FmovHighFpToGp { rd: Reg, vn: VecReg },
    FmovReg { prec: FpPrecision, vd: VecReg, vn: VecReg },
    FmovImm { vd: VecReg, bits: u64 },
    Unary { prec: FpPrecision, op: FpUnaryOp, vd: VecReg, vn: VecReg },
    Convert { from: FpPrecision, to: FpPrecision, vd: VecReg, vn: VecReg },
    Bin { prec: FpPrecision, op: FpBinOp, vd: VecReg, vn: VecReg, vm: VecReg },
    MulAdd { prec: FpPrecision, op: FmaOp, vd: VecReg, vn: VecReg, vm: VecReg, va: VecReg },
    Cmp { prec: FpPrecision, vn: VecReg, vm: Option<VecReg> },
    Ccmp { prec: FpPrecision, cond: Cond, vn: VecReg, vm: VecReg, nzcv: u8 },
    Csel { prec: FpPrecision, cond: Cond, vd: VecReg, vn: VecReg, vm: VecReg },
    FpToInt(FpToIntOp),
    IntToFp { prec: FpPrecision, src_w: Width, signed: bool, fbits: u8, vd: VecReg, rn: Reg },
    Fjcvtzs { rd: Reg, vn: VecReg },
}
