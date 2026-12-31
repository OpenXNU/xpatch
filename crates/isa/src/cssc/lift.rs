use super::{Cssc, MinMax, Rhs, UnaryOp};
use ir::ops::{BinOp, Icmp};
use ir::{IrType, LiftEnv};

pub fn lift(insn: Cssc, env: &mut LiftEnv) {
    match insn {
        Cssc::MinMax { width, op, rd, rn, rhs } => {
            let ty = IrType::from_width(width);
            let a = env.read_gp(rn, width);
            let b = match rhs {
                Rhs::Reg(rm) => env.read_gp(rm, width),
                Rhs::Imm(imm) => imm.into(),
            };
            let pred = match op {
                MinMax::Smax => Icmp::Sgt,
                MinMax::Umax => Icmp::Ugt,
                MinMax::Smin => Icmp::Slt,
                MinMax::Umin => Icmp::Ult,
            };
            let take_a = env.ir.icmp(pred, ty, a, b);
            let out = env.ir.select(take_a, ty, a, b);
            env.write_gp(rd, width, out);
        }
        Cssc::Unary { width, op, rd, rn } => {
            let ty = IrType::from_width(width);
            let a = env.read_gp(rn, width);
            let out = match op {
                UnaryOp::Ctz => {
                    env.ir.emit_val(format_args!("call {ty} @llvm.cttz.{ty}({ty} {a}, i1 false)"))
                }
                UnaryOp::Cnt => {
                    env.ir.emit_val(format_args!("call {ty} @llvm.ctpop.{ty}({ty} {a})"))
                }
                UnaryOp::Abs => {
                    let negated = env.ir.binop(BinOp::Sub, ty, 0, a);
                    let negative = env.ir.icmp(Icmp::Slt, ty, a, 0);
                    env.ir.select(negative, ty, negated, a)
                }
            };
            env.write_gp(rd, width, out);
        }
    }
}
