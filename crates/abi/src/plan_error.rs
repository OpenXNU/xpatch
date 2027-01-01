use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{addr:#x}: {reason}")]
pub struct PlanError {
    pub addr: u64,
    pub reason: String,
}

impl PlanError {
    #[must_use]
    pub fn new(addr: u64, reason: impl Into<String>) -> Self {
        Self { addr, reason: reason.into() }
    }
}
