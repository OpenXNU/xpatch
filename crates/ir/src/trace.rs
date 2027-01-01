use arm64::{RegSet, SpReg};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LiftTrace {
    pub reads: RegSet,
    pub writes: RegSet,
    pub reads_flags: bool,
    pub writes_flags: bool,
    pub sp: SpUse,
    pub address_copy: Option<AddressCopy>,
    pub base_access: Option<BaseAccess>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AddressCopy {
    pub from: SpReg,
    pub to: SpReg,
    pub offset: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BaseAccess {
    pub base: SpReg,
    pub range: ByteRange,
    /// The base is changed by the instruction or is also the value that is stored.
    pub leaks_base: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SpUse {
    pub spilled: RegSet,
    pub restored: RegSet,
    pub escapes: bool,
    pub delta: Option<i64>,
    pub access: Option<ByteRange>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ByteRange {
    pub start: i64,
    pub end: i64,
}

impl ByteRange {
    #[must_use]
    pub const fn new(start: i64, bytes: u32) -> Self {
        Self { start, end: start.saturating_add(bytes as i64) }
    }
}
