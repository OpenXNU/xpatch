use super::{ElemOp, NarrowOp, ShiftImmOp, SimdOp, ThreeDiffOp, VecBinOp, VecUnaryOp};

impl SimdOp {
    pub(crate) const fn saturates(self) -> bool {
        match self {
            Self::Shift(shift) => shift.saturating,
            Self::Bin { op, .. } => matches!(
                op,
                VecBinOp::Sqadd
                    | VecBinOp::Uqadd
                    | VecBinOp::Sqsub
                    | VecBinOp::Uqsub
                    | VecBinOp::Sqdmulh
                    | VecBinOp::Sqrdmulh
                    | VecBinOp::Sqrdmlah
                    | VecBinOp::Sqrdmlsh
            ),
            Self::Unary { op, .. } => matches!(
                op,
                VecUnaryOp::Sqabs | VecUnaryOp::Sqneg | VecUnaryOp::Suqadd | VecUnaryOp::Usqadd
            ),
            Self::ShiftImm { op, .. } => matches!(
                op,
                ShiftImmOp::Sqshl
                    | ShiftImmOp::Uqshl
                    | ShiftImmOp::Sqshlu
                    | ShiftImmOp::Sqshrn { .. }
                    | ShiftImmOp::Uqshrn { .. }
                    | ShiftImmOp::Sqshrun { .. }
            ),
            Self::ByElem { op, .. } => matches!(
                op,
                ElemOp::Sqdmulh
                    | ElemOp::Sqrdmulh
                    | ElemOp::Sqrdmlah
                    | ElemOp::Sqrdmlsh
                    | ElemOp::Sqdmull { .. }
                    | ElemOp::Sqdmlal { .. }
                    | ElemOp::Sqdmlsl { .. }
            ),
            Self::ThreeDiff { op, .. } => {
                matches!(op, ThreeDiffOp::Sqdmull | ThreeDiffOp::Sqdmlal | ThreeDiffOp::Sqdmlsl)
            }
            Self::Narrow { op, .. } => {
                matches!(op, NarrowOp::Sqxtn | NarrowOp::Uqxtn | NarrowOp::Sqxtun)
            }
            _ => false,
        }
    }
}
