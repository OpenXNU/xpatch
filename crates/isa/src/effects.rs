use ir::LiftTrace;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BranchKind {
    Fallthrough,
    Jump(u64),
    CondJump(u64),
    Call(u64),
    CallIndirect { returns: bool },
    JumpIndirect,
    Ret,
    Trap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Effects {
    pub trace: LiftTrace,
    pub branch: BranchKind,
}
