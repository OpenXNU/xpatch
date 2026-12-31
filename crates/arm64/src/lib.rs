#![forbid(unsafe_code)]

pub mod bits;
mod encoding;
pub mod error;
pub mod op;
pub mod reg;
pub mod reg_set;

pub use encoding::Encoding;
pub use error::DecodeError;
pub use op::{AddrMode, Arrangement, Cond, Extend, LaneSize, Shift, Width};
pub use reg::{Reg, SpReg, VecReg};
pub use reg_set::{PhysReg, RegSet};

pub const INSN_BYTES: u64 = 4;
