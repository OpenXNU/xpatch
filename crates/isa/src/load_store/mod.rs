pub mod cases;
pub mod decode;
pub mod lift;
pub mod vec_struct;

use arm64::{AddrMode, Reg, SpReg, VecReg, Width};
use ir::IrType;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemSize {
    B8,
    H16,
    W32,
    X64,
    Q128,
}

impl MemSize {
    #[must_use]
    pub const fn bytes(self) -> u32 {
        match self {
            Self::B8 => 1,
            Self::H16 => 2,
            Self::W32 => 4,
            Self::X64 => 8,
            Self::Q128 => 16,
        }
    }

    #[must_use]
    pub const fn ir_type(self) -> IrType {
        match self {
            Self::B8 => IrType::I8,
            Self::H16 => IrType::I16,
            Self::W32 => IrType::I32,
            Self::X64 => IrType::I64,
            Self::Q128 => IrType::V128,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OffsetMode {
    Offset(i64),
    PreIndex(i64),
    PostIndex(i64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadStore {
    Gp { load: bool, size: MemSize, signed: Option<Width>, rt: Reg, rn: SpReg, mode: AddrMode },
    Pair { load: bool, width: Width, signed: bool, rt: Reg, rt2: Reg, rn: SpReg, mode: OffsetMode },
    VecPair { load: bool, size: MemSize, vt: VecReg, vt2: VecReg, rn: SpReg, mode: OffsetMode },
    Vec { load: bool, size: MemSize, vt: VecReg, rn: SpReg, mode: AddrMode },
    Literal { size: MemSize, signed: Option<Width>, rt: Reg, target: u64 },
    VecLiteral { size: MemSize, vt: VecReg, target: u64 },
    VecStruct(vec_struct::VecStruct),
    Prefetch,
}
