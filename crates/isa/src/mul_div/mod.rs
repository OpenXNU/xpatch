pub mod cases;
pub mod decode;
pub mod lift;

use arm64::{Reg, SpReg, Width};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MulDiv {
    Madd { width: Width, sub: bool, rd: Reg, rn: Reg, rm: Reg, ra: Reg },
    MaddLong { signed: bool, sub: bool, rd: Reg, rn: Reg, rm: Reg, ra: Reg },
    MulHigh { signed: bool, rd: Reg, rn: Reg, rm: Reg },
    Div { width: Width, signed: bool, rd: Reg, rn: Reg, rm: Reg },
    Crc32 { castagnoli: bool, bytes: u8, rd: Reg, rn: Reg, rm: Reg },
    Pacga { rd: Reg, rn: Reg, rm: SpReg },
}
