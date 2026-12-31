use super::Branch;
use arm64::{INSN_BYTES, Reg, Width};
use ir::ops::{BinOp, Icmp};
use ir::{IrType, Label, LiftEnv, LiftError, Resolver};

pub fn lift(insn: Branch, env: &mut LiftEnv, res: &mut dyn Resolver) -> Result<(), LiftError> {
    let fall = Label(env.addr + INSN_BYTES);
    match insn {
        Branch::Uncond { target } => {
            res.emit_jump(env, target)?;
            env.terminated = true;
        }
        Branch::Call { target } => {
            res.emit_call(env, target, false)?;
        }
        Branch::CallReg { rn } => {
            let target = env.read_gp(rn, Width::X64);
            res.emit_indirect(env, target, false)?;
        }
        Branch::JumpReg { rn } => {
            let target = env.read_gp(rn, Width::X64);
            res.emit_indirect(env, target, true)?;
            env.terminated = true;
        }
        Branch::Cond { cond, target } => {
            let taken = env.eval_cond(cond);
            res.emit_cond_jump(env, taken, target, fall)?;
            env.terminated = true;
        }
        Branch::CompareZero { width, non_zero, rt, target } => {
            let ty = IrType::from_width(width);
            let val = env.read_gp(rt, width);
            let pred = if non_zero { Icmp::Ne } else { Icmp::Eq };
            let taken = env.ir.icmp(pred, ty, val, 0);
            res.emit_cond_jump(env, taken, target, fall)?;
            env.terminated = true;
        }
        Branch::TestBit { non_zero, rt, bit, target } => {
            let val = env.read_gp(rt, Width::X64);
            let mask = 1u64 << bit;
            let masked = env.ir.binop(BinOp::And, IrType::I64, val, mask);
            let pred = if non_zero { Icmp::Ne } else { Icmp::Eq };
            let taken = env.ir.icmp(pred, IrType::I64, masked, 0);
            res.emit_cond_jump(env, taken, target, fall)?;
            env.terminated = true;
        }
        Branch::Ret { rn } => {
            if rn != Reg::LR {
                return Err(LiftError::new(env.addr, format!("ret {rn} is not supported")));
            }
            res.emit_ret(env);
            env.terminated = true;
        }
        Branch::Trap => {
            env.ir.trap();
            env.terminated = true;
        }
        Branch::Nop => {}
    }
    Ok(())
}
