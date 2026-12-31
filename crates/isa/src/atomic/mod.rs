pub mod cases;
pub mod decode;
pub mod lift;

use crate::load_store::MemSize;
use arm64::{Reg, SpReg, Width};
use ir::ops;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AtomicOp {
    Rmw { op: ops::AtomicOp, size: MemSize, invert: bool, rs: Reg, rt: Reg, rn: SpReg },
    Cas { size: MemSize, rs: Reg, rt: Reg, rn: SpReg },
    Casp { width: Width, rs: Reg, rt: Reg, rn: SpReg },
    Load { size: MemSize, signed: Option<Width>, offset: i64, rt: Reg, rn: SpReg },
    Store { size: MemSize, offset: i64, rt: Reg, rn: SpReg },
    LoadExcl { size: MemSize, rt: Reg, rn: SpReg },
    StoreExcl { size: MemSize, rs: Reg, rt: Reg, rn: SpReg },
    LoadExclPair { width: Width, rt: Reg, rt2: Reg, rn: SpReg },
    StoreExclPair { width: Width, rs: Reg, rt: Reg, rt2: Reg, rn: SpReg },
    ClearExcl,
    Fence,
}
