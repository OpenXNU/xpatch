mod bf16_i8mm;
pub mod cases;
pub mod cases_sat_crypto;
pub mod decode;
mod decode_crypto;
mod decode_elem;
mod decode_imm_unary;
mod decode_scalar_fp16;
pub mod lift;
mod lift_crypto;
mod lift_dot_complex;
mod lift_elem;
pub(crate) mod lift_fp;
mod lift_fp_estimates;
mod lift_perm;
mod lift_sat;
mod lift_sat_shift;
mod lift_shift;
mod lift_unary;
mod ops;
mod reciprocal;
mod saturation;

pub use bf16_i8mm::MixedOp;
pub use ops::*;

use arm64::{Arrangement, LaneSize, Reg, VecReg, Width};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimdOp {
    ModImm {
        op: ModImmOp,
        q: bool,
        vd: VecReg,
        value: u64,
    },
    Bin {
        op: VecBinOp,
        arr: Arrangement,
        scalar: bool,
        vd: VecReg,
        vn: VecReg,
        vm: VecReg,
    },
    Unary {
        op: VecUnaryOp,
        arr: Arrangement,
        scalar: bool,
        vd: VecReg,
        vn: VecReg,
    },
    Shift(RegShift),
    ShiftImm {
        op: ShiftImmOp,
        arr: Arrangement,
        scalar: bool,
        shift: u8,
        vd: VecReg,
        vn: VecReg,
    },
    Across {
        op: AcrossOp,
        arr: Arrangement,
        pair: bool,
        vd: VecReg,
        vn: VecReg,
    },
    ByElem {
        op: ElemOp,
        arr: Arrangement,
        scalar: bool,
        index: u8,
        vd: VecReg,
        vn: VecReg,
        vm: VecReg,
    },
    ThreeDiff {
        op: ThreeDiffOp,
        lane: LaneSize,
        high: bool,
        scalar: bool,
        vd: VecReg,
        vn: VecReg,
        vm: VecReg,
    },
    DupGp {
        arr: Arrangement,
        vd: VecReg,
        rn: Reg,
    },
    DupElem {
        arr: Arrangement,
        src_idx: u8,
        vd: VecReg,
        vn: VecReg,
    },
    DupScalar {
        lane: LaneSize,
        src_idx: u8,
        vd: VecReg,
        vn: VecReg,
    },
    Umov {
        lane: LaneSize,
        src_idx: u8,
        rd: Reg,
        vn: VecReg,
    },
    Smov {
        lane: LaneSize,
        dst_w: Width,
        src_idx: u8,
        rd: Reg,
        vn: VecReg,
    },
    InsGp {
        lane: LaneSize,
        dst_idx: u8,
        vd: VecReg,
        rn: Reg,
    },
    InsElem {
        lane: LaneSize,
        dst_idx: u8,
        src_idx: u8,
        vd: VecReg,
        vn: VecReg,
    },
    Perm {
        op: PermOp,
        arr: Arrangement,
        vd: VecReg,
        vn: VecReg,
        vm: VecReg,
    },
    Ext {
        q: bool,
        imm4: u8,
        vd: VecReg,
        vn: VecReg,
        vm: VecReg,
    },
    Tbl {
        q: bool,
        tbx: bool,
        len: u8,
        vd: VecReg,
        vn: VecReg,
        vm: VecReg,
    },
    Narrow {
        op: NarrowOp,
        dst_lane: LaneSize,
        high: bool,
        scalar: bool,
        vd: VecReg,
        vn: VecReg,
    },
    Widen {
        op: WidenOp,
        src_lane: LaneSize,
        high: bool,
        vd: VecReg,
        vn: VecReg,
    },
    Mixed {
        op: MixedOp,
        index: Option<u8>,
        vd: VecReg,
        vn: VecReg,
        vm: VecReg,
    },
    Crypto {
        op: CryptoOp,
        vd: VecReg,
        vn: VecReg,
        vm: VecReg,
        va: VecReg,
        imm: u8,
    },
}
