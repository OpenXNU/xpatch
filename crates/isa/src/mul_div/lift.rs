use super::MulDiv;
use arm64::Width;
use ir::ops::{BinOp, Cast, Icmp};
use ir::{IrType, LiftEnv, LiftError};

pub fn lift(insn: MulDiv, env: &mut LiftEnv) -> Result<(), LiftError> {
    match insn {
        MulDiv::Madd { width, sub, rd, rn, rm, ra } => {
            let ty = IrType::from_width(width);
            let a = env.read_gp(rn, width);
            let b = env.read_gp(rm, width);
            let acc = env.read_gp(ra, width);
            let prod = env.ir.binop(BinOp::Mul, ty, a, b);
            let res = env.ir.binop(if sub { BinOp::Sub } else { BinOp::Add }, ty, acc, prod);
            env.write_gp(rd, width, res);
        }
        MulDiv::MaddLong { signed, sub, rd, rn, rm, ra } => {
            let ext = if signed { Cast::Sext } else { Cast::Zext };
            let a32 = env.read_gp(rn, Width::W32);
            let b32 = env.read_gp(rm, Width::W32);
            let a = env.ir.cast(ext, IrType::I32, a32, IrType::I64);
            let b = env.ir.cast(ext, IrType::I32, b32, IrType::I64);
            let acc = env.read_gp(ra, Width::X64);
            let prod = env.ir.binop(BinOp::Mul, IrType::I64, a, b);
            let res =
                env.ir.binop(if sub { BinOp::Sub } else { BinOp::Add }, IrType::I64, acc, prod);
            env.write_gp(rd, Width::X64, res);
        }
        MulDiv::MulHigh { signed, rd, rn, rm } => {
            let ext = if signed { Cast::Sext } else { Cast::Zext };
            let a64 = env.read_gp(rn, Width::X64);
            let b64 = env.read_gp(rm, Width::X64);
            let a = env.ir.cast(ext, IrType::I64, a64, IrType::I128);
            let b = env.ir.cast(ext, IrType::I64, b64, IrType::I128);
            let prod = env.ir.binop(BinOp::Mul, IrType::I128, a, b);
            let hi = env.ir.binop(BinOp::Lshr, IrType::I128, prod, 64);
            let res = env.ir.cast(Cast::Trunc, IrType::I128, hi, IrType::I64);
            env.write_gp(rd, Width::X64, res);
        }
        MulDiv::Div { width, signed, rd, rn, rm } => {
            lift_div(env, width, signed, rd, rn, rm);
        }
        MulDiv::Crc32 { castagnoli, bytes, rd, rn, rm } => {
            let acc = env.read_gp(rn, Width::W32);
            let data = env.read_gp(rm, Width::X64);
            let bits = u32::from(bytes) * 8;
            let poly: i32 =
                if castagnoli { 0x82f6_3b78_u32 as i32 } else { 0xedb8_8320_u32 as i32 };
            let out = env.ir.emit_val(format_args!(
                "call i32 @__xpatch_crc32(i32 {acc}, i64 {data}, i32 {bits}, i32 {poly})"
            ));
            env.write_gp(rd, Width::W32, out);
        }
        MulDiv::Pacga { rd, rn, rm } => {
            // x86_64 has no arm64e GAKey; produce a deterministic 32-bit tag in bits 63:32.
            let a = env.read_gp(rn, Width::X64);
            let b = env.read_sp_or_gp(rm, Width::X64);
            let x = env.ir.binop(BinOp::Xor, IrType::I64, a, b);
            let mix = env.ir.binop(BinOp::Mul, IrType::I64, x, 0x9e37_79b9_7f4a_7c15_u64 as i64);
            let tag = env.ir.binop(BinOp::And, IrType::I64, mix, 0xffff_ffff_0000_0000_u64 as i64);
            env.write_gp(rd, Width::X64, tag);
        }
    }
    Ok(())
}

/// x86 traps on x / 0 and MIN / -1. arm64 gives 0 and MIN.
fn lift_div(
    env: &mut LiftEnv,
    width: Width,
    signed: bool,
    rd: arm64::Reg,
    rn: arm64::Reg,
    rm: arm64::Reg,
) {
    let ty = IrType::from_width(width);
    let a = env.read_gp(rn, width);
    let b = env.read_gp(rm, width);
    let by_zero = env.ir.icmp(Icmp::Eq, ty, b, 0);
    let safe_b = env.ir.select(by_zero, ty, 1, b);
    let quotient = if signed {
        let a_is_min = env.ir.icmp(Icmp::Eq, ty, a, ty.signed_min());
        let b_is_neg1 = env.ir.icmp(Icmp::Eq, ty, b, -1);
        // A `select` and not an `and`, so LLVM can see that the program has checked this before.
        let overflow = env.ir.select(a_is_min, IrType::I1, b_is_neg1, false);
        let safe_a = env.ir.select(overflow, ty, 0, a);
        let q = env.ir.binop(BinOp::Sdiv, ty, safe_a, safe_b);
        env.ir.select(overflow, ty, ty.signed_min(), q)
    } else {
        env.ir.binop(BinOp::Udiv, ty, a, safe_b)
    };
    let out = env.ir.select(by_zero, ty, 0, quotient);
    env.write_gp(rd, width, out);
}
