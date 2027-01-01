pub mod cases;
pub mod decode;
pub mod lift;

use arm64::Reg;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserSysReg {
    Nzcv,
    DczidEl0,
    /// Set while SME has registers that were not saved yet, so it is always zero.
    Tpidr2El0,
    CtrEl0,
    TpidrEl0,
    TpidrroEl0,
    CntfrqEl0,
    CntvctEl0,
    Dit,
    Fpcr,
    Fpsr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SysOp {
    Mrs {
        reg: UserSysReg,
        rt: Reg,
    },
    Msr {
        reg: UserSysReg,
        rt: Reg,
    },
    MsrDitImm {
        value: bool,
    },
    DcZva {
        rt: Reg,
    },
    /// A system call of macOS.
    Svc,
}
