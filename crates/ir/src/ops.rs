use strum::Display;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Display)]
#[strum(serialize_all = "lowercase")]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Sdiv,
    Udiv,
    And,
    Or,
    Xor,
    Shl,
    Lshr,
    Ashr,
    Fadd,
    Fsub,
    Fmul,
    Fdiv,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Display)]
#[strum(serialize_all = "lowercase")]
pub enum Icmp {
    Eq,
    Ne,
    Slt,
    Sle,
    Sgt,
    Sge,
    Ult,
    Ule,
    Ugt,
    Uge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Display)]
#[strum(serialize_all = "lowercase")]
pub enum Fcmp {
    Oeq,
    Ogt,
    Oge,
    Olt,
    Ole,
    Ord,
    Ult,
    Uge,
    Uno,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Display)]
#[strum(serialize_all = "lowercase")]
pub enum Cast {
    Trunc,
    Zext,
    Sext,
    Bitcast,
    IntToPtr,
    PtrToInt,
    SiToFp,
    UiToFp,
    FpExt,
    FpTrunc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Display)]
#[strum(serialize_all = "lowercase")]
pub enum AtomicOp {
    Add,
    And,
    Xor,
    Or,
    Max,
    Min,
    Umax,
    Umin,
    Xchg,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Display)]
pub enum Overflow {
    #[strum(serialize = "uadd")]
    UnsignedAdd,
    #[strum(serialize = "sadd")]
    SignedAdd,
    #[strum(serialize = "ssub")]
    SignedSub,
}
