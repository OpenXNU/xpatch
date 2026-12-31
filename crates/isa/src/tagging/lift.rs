use super::Tagging;
use crate::load_store::lift::{address, write_back};
use arm64::{SpReg, Width};
use ir::ops::BinOp;
use ir::{IrType, LiftEnv, LiftError, Val};

const TAG_SHIFT: u32 = 56;
const TAG_BITS: i64 = 0xf;
/// The bits above are ignored in the distance of two pointers.
const ADDRESS_BITS: u32 = 56;

fn without_tag(env: &mut LiftEnv, value: Val) -> Val {
    env.ir.binop(BinOp::And, IrType::I64, value, !(TAG_BITS << TAG_SHIFT))
}

fn read(env: &mut LiftEnv, reg: SpReg) -> Val {
    if reg.is_sp() {
        env.trace.sp.escapes = true;
    }
    env.read_sp_or_gp(reg, Width::X64)
}

fn write(env: &mut LiftEnv, reg: SpReg, value: Val) -> Result<(), LiftError> {
    if reg.is_sp() {
        return Err(LiftError::new(env.addr, "tagged stack pointers are not supported"));
    }
    env.write_sp_or_gp(reg, Width::X64, value);
    Ok(())
}

fn read_address(env: &mut LiftEnv, reg: SpReg) -> Val {
    let value = read(env, reg);
    let unused = Width::X64.bits() - ADDRESS_BITS;
    let shifted = env.ir.binop(BinOp::Shl, IrType::I64, value, unused);
    env.ir.binop(BinOp::Ashr, IrType::I64, shifted, unused)
}

pub fn lift(insn: Tagging, env: &mut LiftEnv) -> Result<(), LiftError> {
    match insn {
        Tagging::Add { rd, rn, offset } => {
            let base = read(env, rn);
            let sum = env.ir.binop(BinOp::Add, IrType::I64, base, offset);
            let sum = without_tag(env, sum);
            write(env, rd, sum)?;
        }
        Tagging::Insert { rd, rn } => {
            let value = read(env, rn);
            let value = without_tag(env, value);
            write(env, rd, value)?;
        }
        Tagging::Mask { rd, rn, rm } => {
            let value = read(env, rn);
            let tag = env.ir.binop(BinOp::Lshr, IrType::I64, value, TAG_SHIFT);
            let tag = env.ir.binop(BinOp::And, IrType::I64, tag, TAG_BITS);
            let bit = env.ir.binop(BinOp::Shl, IrType::I64, 1, tag);
            let mask = env.read_gp(rm, Width::X64);
            let mask = env.ir.binop(BinOp::Or, IrType::I64, mask, bit);
            env.write_gp(rd, Width::X64, mask);
        }
        Tagging::Distance { set_flags, rd, rn, rm } => {
            let (a, b) = (read_address(env, rn), read_address(env, rm));
            let distance = if set_flags {
                env.set_sub_flags(IrType::I64, a, b)
            } else {
                env.ir.binop(BinOp::Sub, IrType::I64, a, b)
            };
            env.write_gp(rd, Width::X64, distance);
        }
        Tagging::Load { rt } => {
            let value = env.read_gp(rt, Width::X64);
            let value = without_tag(env, value);
            env.write_gp(rt, Width::X64, value);
        }
        Tagging::Store { clear, bytes, rn, mode } => {
            let at = address(env, rn, mode, bytes);
            write_back(env, rn, &at);
            if clear {
                let ptr = env.ir.int_to_ptr(at.addr);
                env.ir.emit_void(format_args!(
                    "call void @llvm.memset.p0.i64(ptr {ptr}, i8 0, i64 {bytes}, i1 false)"
                ));
            }
        }
        Tagging::Nothing => {}
    }
    Ok(())
}
