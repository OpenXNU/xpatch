//! Memory tagging. x86_64 has no tags for memory, so the instructions behave as on an arm64
//! system where the program is not allowed to use them: all tags are zero.
pub mod cases;
pub mod decode;
pub mod lift;

use crate::load_store::OffsetMode;
use arm64::{Reg, SpReg};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tagging {
    /// `addg` and `subg`. The offset is negative for `subg`.
    Add { rd: SpReg, rn: SpReg, offset: i64 },
    /// `irg`
    Insert { rd: SpReg, rn: SpReg },
    /// `gmi`
    Mask { rd: Reg, rn: SpReg, rm: Reg },
    /// `subp` and `subps`
    Distance { set_flags: bool, rd: Reg, rn: SpReg, rm: SpReg },
    /// `ldg`
    Load { rt: Reg },
    /// `stg`, `st2g` and the variants that also clear the memory.
    Store { clear: bool, bytes: u32, rn: SpReg, mode: OffsetMode },
    /// `dc gva` and `msr tco`
    Nothing,
}
