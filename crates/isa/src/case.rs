#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaseKind {
    Integer,
    Flags,
    Memory,
    FloatExact,
    FloatArith,
    SimdInt,
    SimdFloatArith,
    Atomic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VarField {
    Gp { shift: u8, allow_zr: bool },
    Vec { shift: u8 },
    Imm { shift: u8, width: u8 },
    Cond { shift: u8 },
}

#[derive(Debug, Clone, Copy)]
pub struct TestCase {
    pub name: &'static str,
    pub words: &'static [u32],
    pub kind: CaseKind,
    pub vary: &'static [VarField],
}
