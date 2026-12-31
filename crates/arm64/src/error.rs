use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{addr:#x}: {word:#010x}: {reason}")]
pub struct DecodeError {
    pub addr: u64,
    pub word: u32,
    pub reason: &'static str,
}

impl DecodeError {
    #[must_use]
    pub const fn new(addr: u64, word: u32, reason: &'static str) -> Self {
        Self { addr, word, reason }
    }
}
