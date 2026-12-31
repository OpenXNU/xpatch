//! LLVM expects that the rounding mode never changes and that nobody reads the exception flags.
//! In functions that use them, `strict_fp` selects intrinsics that LLVM neither moves nor folds.
use crate::ops::{BinOp, Cast, Fcmp};
use crate::{IrBuilder, IrType, ScalarTy, Val};

const STRICT: &str = "metadata !\"fpexcept.strict\") strictfp";
const DYNAMIC_ROUNDING: &str = "metadata !\"round.dynamic\", ";
const HALF: &str = "@__xpatch_to_half";

impl BinOp {
    const fn is_float(self) -> bool {
        matches!(self, Self::Fadd | Self::Fsub | Self::Fmul | Self::Fdiv)
    }
}

impl Cast {
    const fn is_float(self) -> bool {
        matches!(self, Self::SiToFp | Self::UiToFp | Self::FpExt | Self::FpTrunc)
    }
}

impl IrBuilder {
    pub fn binop(&mut self, op: BinOp, ty: IrType, a: impl Into<Val>, b: impl Into<Val>) -> Val {
        let (a, b) = (a.into(), b.into());
        if self.strict_fp && op.is_float() {
            self.strict_op(&op.to_string(), ty, &[a, b])
        } else {
            self.emit_val(format_args!("{op} {ty} {a}, {b}"))
        }
    }

    pub fn cast(&mut self, op: Cast, from: IrType, v: impl Into<Val>, to: IrType) -> Val {
        let v = v.into();
        if from == to {
            v
        } else if self.strict_fp && op.is_float() {
            self.strict_cast(op, from, v, to)
        } else {
            self.emit_val(format_args!("{op} {from} {v} to {to}"))
        }
    }

    pub fn fcmp(&mut self, pred: Fcmp, ty: IrType, a: impl Into<Val>, b: impl Into<Val>) -> Val {
        let (a, b) = (a.into(), b.into());
        if !self.strict_fp {
            return self.emit_val(format_args!("fcmp {pred} {ty} {a}, {b}"));
        }
        let (suffix, result) = (ty.suffix(), ty.compare_result());
        self.emit_val(format_args!(
            "call {result} @llvm.experimental.constrained.fcmp.{suffix}({ty} {a}, {ty} {b}, \
             metadata !\"{pred}\", {STRICT}"
        ))
    }

    /// LLVM computes a half fma in float, which rounds twice. In double the product and the rounding are exact.
    pub fn fma(&mut self, ty: IrType, a: Val, b: Val, c: Val) -> Val {
        if ty == IrType::F16 {
            let [a, b, c] = [a, b, c].map(|v| self.cast(Cast::FpExt, ty, v, IrType::F64));
            let product = self.binop(BinOp::Fmul, IrType::F64, a, b);
            let sum = self.binop(BinOp::Fadd, IrType::F64, product, c);
            return self.cast(Cast::FpTrunc, IrType::F64, sum, ty);
        }
        if self.strict_fp {
            return self.strict_op("fma", ty, &[a, b, c]);
        }
        let suffix = ty.suffix();
        self.emit_val(format_args!("call {ty} @llvm.fma.{suffix}({ty} {a}, {ty} {b}, {ty} {c})"))
    }

    /// `name` is `sqrt` or an intrinsic that rounds to a whole number.
    pub fn fp_unary(&mut self, name: &str, ty: IrType, v: Val) -> Val {
        if self.strict_fp {
            return self.strict_op(name, ty, &[v]);
        }
        let suffix = ty.suffix();
        self.emit_val(format_args!("call {ty} @llvm.{name}.{suffix}({ty} {v})"))
    }

    /// Rounds with the intrinsic, or towards zero. Numbers that do not fit give the nearest one.
    pub fn fp_to_int(
        &mut self,
        signed: bool,
        round: Option<&str>,
        from: IrType,
        v: Val,
        to: IrType,
    ) -> Val {
        if self.strict_fp && from == IrType::F16 {
            let wide = self.cast(Cast::FpExt, from, v, IrType::F64);
            return self.fp_to_int(signed, round, IrType::F64, wide, to);
        }
        if self.strict_fp {
            // Sets the flags for numbers that are not whole or do not fit.
            let (int, float) = (to.suffix(), from.suffix());
            self.emit_val(format_args!(
                "call {to} @llvm.experimental.constrained.fptosi.{int}.{float}({from} {v}, {STRICT}"
            ));
        }
        let rounded = round.map_or(v, |name| self.fp_unary(name, from, v));
        let name = if signed { "fptosi" } else { "fptoui" };
        let whole = if from == IrType::Vec(4, ScalarTy::F32) {
            self.emit_val(format_args!("call {to} @__xpatch_{name}_sat_v4i32({from} {rounded})"))
        } else {
            let (int, float) = (to.suffix(), from.suffix());
            self.emit_val(format_args!(
                "call {to} @llvm.{name}.sat.{int}.{float}({from} {rounded})"
            ))
        };
        if self.strict_fp { self.pin(to, whole) } else { whole }
    }

    /// Comparisons treat subnormal numbers as zero if the mode for that is selected.
    pub fn flush_subnormal(&mut self, ty: IrType, v: Val) -> Val {
        let int = match ty {
            IrType::F32 => IrType::I32,
            IrType::F64 => IrType::I64,
            _ => return v,
        };
        if !self.strict_fp {
            return v;
        }
        let is_zero = self.fcmp(Fcmp::Oeq, ty, v, Val::Zero);
        let bits = self.cast(Cast::Bitcast, ty, v, int);
        let sign = self.binop(BinOp::And, int, bits, int.signed_min());
        let zero = self.cast(Cast::Bitcast, int, sign, ty);
        self.select(is_zero, ty, zero, v)
    }

    /// Keeps an operation without a strict variant before the next change of the flags.
    fn pin(&mut self, ty: IrType, v: Val) -> Val {
        let class = if matches!(ty, IrType::Vec(..)) { "x" } else { "r" };
        self.emit_val(format_args!("call {ty} asm sideeffect \"\", \"={class},0\"({ty} {v})"))
    }

    fn strict_op(&mut self, name: &str, ty: IrType, args: &[Val]) -> Val {
        if let IrType::Vec(lanes, ScalarTy::F16) = ty {
            return (0..lanes).fold(Val::Zero, |out, lane| {
                let args: Vec<Val> = args.iter().map(|&v| self.extract_lane(ty, v, lane)).collect();
                let result = self.strict_op(name, IrType::F16, &args);
                self.insert_lane(ty, out, result, lane)
            });
        }
        if ty == IrType::F16 {
            let wide = |&v: &Val| self.cast(Cast::FpExt, ty, v, IrType::F64);
            let args: Vec<Val> = args.iter().map(wide).collect();
            let result = self.strict_op(name, IrType::F64, &args);
            return self.cast(Cast::FpTrunc, IrType::F64, result, ty);
        }
        let rounding = match name {
            "ceil" | "floor" | "round" | "roundeven" | "trunc" => "",
            _ => DYNAMIC_ROUNDING,
        };
        let suffix = ty.suffix();
        let args: String = args.iter().map(|v| format!("{ty} {v}, ")).collect();
        self.emit_val(format_args!(
            "call {ty} @llvm.experimental.constrained.{name}.{suffix}({args}{rounding}{STRICT}"
        ))
    }

    fn strict_cast(&mut self, op: Cast, from: IrType, v: Val, to: IrType) -> Val {
        if let (IrType::Vec(lanes, _), IrType::F16) = (from, to.lane()) {
            return (0..lanes).fold(Val::Zero, |out, lane| {
                let v = self.extract_lane(from, v, lane);
                let half = self.strict_cast(op, from.lane(), v, IrType::F16);
                self.insert_lane(to, out, half, lane)
            });
        }
        if to == IrType::F16 {
            // Rounding twice in the same direction does not change the result, and only numbers
            // that are too large for a half are rounded to the nearest double.
            let wide =
                self.cast(if op == Cast::FpTrunc { Cast::FpExt } else { op }, from, v, IrType::F64);
            return self.emit_val(format_args!("call half {HALF}(double {wide}) strictfp"));
        }
        let rounding = if op == Cast::FpExt { "" } else { DYNAMIC_ROUNDING };
        let (new, old) = (to.suffix(), from.suffix());
        self.emit_val(format_args!(
            "call {to} @llvm.experimental.constrained.{op}.{new}.{old}({from} {v}, {rounding}{STRICT}"
        ))
    }
}
