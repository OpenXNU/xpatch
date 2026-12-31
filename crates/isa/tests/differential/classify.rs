use isa::add_sub::AddSub;
use isa::float::FloatOp;
use isa::logic::Logic;
use isa::mul_div::MulDiv;
use isa::simd::{AcrossOp, ElemOp, MixedOp, NarrowOp, SimdOp, VecBinOp, VecUnaryOp, WidenOp};
use isa::{CaseKind, Insn};

pub(crate) fn is_testable_dp(insn: Insn) -> bool {
    match insn {
        Insn::AddSub(AddSub::PcRel { .. })
        | Insn::Logic(Logic::Pac { .. })
        | Insn::MulDiv(MulDiv::Pacga { .. }) => false,
        Insn::AddSub(_)
        | Insn::Logic(_)
        | Insn::MulDiv(_)
        | Insn::Cond(_)
        | Insn::Float(_)
        | Insn::Simd(_) => true,
        _ => false,
    }
}

pub(crate) fn op_tag(insn: Insn) -> String {
    match insn {
        Insn::AddSub(a) => format!("add:{:?}", core::mem::discriminant(&a)),
        Insn::Logic(l) => format!("log:{:?}", core::mem::discriminant(&l)),
        Insn::MulDiv(m) => format!("mul:{:?}", core::mem::discriminant(&m)),
        Insn::Cond(c) => format!("cnd:{:?}", core::mem::discriminant(&c)),
        Insn::Float(f) => float_tag(f),
        Insn::Simd(s) => simd_tag(s),
        _ => String::new(),
    }
}

fn float_tag(f: FloatOp) -> String {
    match f {
        FloatOp::Bin { op, .. } => format!("fb:{op:?}"),
        FloatOp::Unary { op, .. } => format!("fu:{op:?}"),
        FloatOp::MulAdd { op, .. } => format!("fm:{op:?}"),
        FloatOp::Convert { from, to, .. } => format!("fc:{from:?}:{to:?}"),
        FloatOp::IntToFp { signed, fbits, .. } => format!("fi:{signed}:{}", fbits != 0),
        FloatOp::FpToInt(op) => format!("if:{}:{:?}:{}", op.signed, op.round, op.fbits != 0),
        other => format!("fo:{:?}", core::mem::discriminant(&other)),
    }
}

fn simd_tag(s: SimdOp) -> String {
    match s {
        SimdOp::Bin { op, scalar, .. } => format!("sb:{op:?}:{scalar}"),
        SimdOp::Unary { op, scalar, .. } => format!("su:{op:?}:{scalar}"),
        SimdOp::Shift(rs) => {
            format!("ss:{}:{}:{}:{}", rs.signed, rs.rounding, rs.saturating, rs.scalar)
        }
        SimdOp::ShiftImm { op, scalar, .. } => format!("si:{op:?}:{scalar}"),
        SimdOp::Across { op, .. } => format!("sa:{op:?}"),
        SimdOp::ByElem { op, scalar, .. } => format!("se:{op:?}:{scalar}"),
        SimdOp::ThreeDiff { op, scalar, .. } => format!("sd:{op:?}:{scalar}"),
        SimdOp::Perm { op, .. } => format!("sp:{op:?}"),
        SimdOp::Narrow { op, scalar, .. } => format!("sn:{op:?}:{scalar}"),
        SimdOp::Widen { op, .. } => format!("sw:{op:?}"),
        SimdOp::Mixed { op, .. } => format!("sm:{op:?}"),
        SimdOp::Crypto { op, .. } => format!("sc:{op:?}"),
        other => format!("so:{:?}", core::mem::discriminant(&other)),
    }
}

pub(crate) fn classify_insn(insn: Insn) -> CaseKind {
    match insn {
        Insn::Float(f) => classify_float(f),
        Insn::Simd(s) => {
            if is_simd_fp_arith(s) {
                CaseKind::SimdFloatArith
            } else {
                CaseKind::SimdInt
            }
        }
        _ => CaseKind::Integer,
    }
}

fn classify_float(f: FloatOp) -> CaseKind {
    match f {
        FloatOp::Bin { .. }
        | FloatOp::MulAdd { .. }
        | FloatOp::Convert { .. }
        | FloatOp::Unary {
            op: isa::float::FpUnaryOp::Sqrt | isa::float::FpUnaryOp::Rint(_), ..
        } => CaseKind::FloatArith,
        _ => CaseKind::FloatExact,
    }
}

fn is_simd_fp_arith(s: SimdOp) -> bool {
    match s {
        SimdOp::Bin { op, .. } => is_simd_fp_bin(op),
        SimdOp::Unary { op, .. } => is_simd_fp_unary(op),
        SimdOp::Mixed { op, .. } => !matches!(op, MixedOp::Dot { .. } | MixedOp::IntMatrix { .. }),
        SimdOp::Across {
            op:
                AcrossOp::Faddp
                | AcrossOp::Fmaxv
                | AcrossOp::Fminv
                | AcrossOp::FmaxNmv
                | AcrossOp::FminNmv,
            ..
        }
        | SimdOp::ByElem {
            op:
                ElemOp::Fmul
                | ElemOp::Fmulx
                | ElemOp::Fmla
                | ElemOp::Fmls
                | ElemOp::Fmlal { .. }
                | ElemOp::Fmlsl { .. }
                | ElemOp::Fcmla { .. },
            ..
        }
        | SimdOp::Narrow { op: NarrowOp::Fcvtn | NarrowOp::Fcvtxn, .. }
        | SimdOp::Widen { op: WidenOp::Fcvtl, .. } => true,
        _ => false,
    }
}

const fn is_simd_fp_bin(op: VecBinOp) -> bool {
    use VecBinOp::*;
    matches!(
        op,
        Fadd | Fsub
            | Fmul
            | Fmulx
            | Fdiv
            | Fmla
            | Fmls
            | Fmlal { .. }
            | Fmlsl { .. }
            | Fmax
            | Fmin
            | FmaxNm
            | FminNm
            | Faddp
            | Fmaxp
            | Fminp
            | FmaxNmp
            | FminNmp
            | Fabd
            | Frecps
            | Frsqrts
            | Fcadd { .. }
            | Fcmla { .. }
    )
}

const fn is_simd_fp_unary(op: VecUnaryOp) -> bool {
    use VecUnaryOp::*;
    matches!(
        op,
        Fsqrt
            | Frintn
            | Frintp
            | Frintm
            | Frintz
            | Frinta
            | Frintx
            | Frinti
            | Frint32z
            | Frint32x
            | Frint64z
            | Frint64x
            | Frecpe
            | Frsqrte
    )
}
