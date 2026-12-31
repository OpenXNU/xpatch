use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{addr:#x}: {reason}")]
pub struct LiftError {
    pub addr: u64,
    pub reason: String,
}

impl LiftError {
    #[must_use]
    pub fn new(addr: u64, reason: impl Into<String>) -> Self {
        Self { addr, reason: reason.into() }
    }
}
