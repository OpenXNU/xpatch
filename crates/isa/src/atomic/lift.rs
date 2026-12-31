use super::AtomicOp;
use crate::load_store::MemSize;
use arm64::{Reg, SpReg, Width};
use ir::ops::{BinOp, Cast};
use ir::{IrType, LiftEnv, LiftError, Val, ops};

pub fn lift(insn: AtomicOp, env: &mut LiftEnv) -> Result<(), LiftError> {
    match insn {
        AtomicOp::Rmw { op, size, invert, rs, rt, rn } => {
            lift_rmw(env, op, size, invert, rs, rt, rn);
        }
        AtomicOp::Cas { size, rs, rt, rn } => lift_cas(env, size, rs, rt, rn),
        AtomicOp::Casp { width, rs, rt, rn } => lift_casp(env, width, rs, rt, rn),
        AtomicOp::Load { size, signed, offset, rt, rn } => {
            lift_load(env, size, signed, offset, rt, rn);
        }
        AtomicOp::Store { size, offset, rt, rn } => lift_store(env, size, offset, rt, rn),
        AtomicOp::LoadExcl { size, rt, rn } => lift_ldxr(env, size, rt, rn),
        AtomicOp::StoreExcl { size, rs, rt, rn } => lift_stxr(env, size, rs, rt, rn),
        AtomicOp::LoadExclPair { width, rt, rt2, rn } => lift_ldxp(env, width, rt, rt2, rn),
        AtomicOp::StoreExclPair { width, rs, rt, rt2, rn } => {
            lift_stxp(env, width, rs, rt, rt2, rn);
        }
        AtomicOp::ClearExcl => env.ir.emit_void(format_args!("call void @__xpatch_clrex()")),
        AtomicOp::Fence => env.ir.emit_void(format_args!("fence seq_cst")),
    }
    Ok(())
}

fn lift_rmw(
    env: &mut LiftEnv,
    op: ops::AtomicOp,
    size: MemSize,
    invert: bool,
    rs: Reg,
    rt: Reg,
    rn: SpReg,
) {
    let (ty, align) = (size.ir_type(), size.bytes());
    let ptr = address(env, rn, 0, align);
    let raw = env.read_gp(rs, Width::X64);
    let trunc = env.ir.cast(Cast::Trunc, IrType::I64, raw, ty);
    let val = if invert { env.ir.not(ty, trunc) } else { trunc };
    let old = env.ir.emit_val(format_args!(
        "atomicrmw volatile {op} ptr {ptr}, {ty} {val} seq_cst, align {align}"
    ));
    let out = env.ir.cast(Cast::Zext, ty, old, IrType::I64);
    env.write_gp(rt, Width::X64, out);
}

fn lift_cas(env: &mut LiftEnv, size: MemSize, rs: Reg, rt: Reg, rn: SpReg) {
    let (ty, align) = (size.ir_type(), size.bytes());
    let ptr = address(env, rn, 0, align);
    let cmp_raw = env.read_gp(rs, Width::X64);
    let new_raw = env.read_gp(rt, Width::X64);
    let cmp = env.ir.cast(Cast::Trunc, IrType::I64, cmp_raw, ty);
    let new = env.ir.cast(Cast::Trunc, IrType::I64, new_raw, ty);
    let pair = env.ir.emit_val(format_args!(
        "cmpxchg volatile ptr {ptr}, {ty} {cmp}, {ty} {new} seq_cst seq_cst, align {align}"
    ));
    let old = env.ir.emit_val(format_args!("extractvalue {{ {ty}, i1 }} {pair}, 0"));
    let out = env.ir.cast(Cast::Zext, ty, old, IrType::I64);
    env.write_gp(rs, Width::X64, out);
}

fn lift_casp(env: &mut LiftEnv, width: Width, rs: Reg, rt: Reg, rn: SpReg) {
    let rs2 = Reg::from_bits(u32::from(rs.index()) + 1);
    let rt2 = Reg::from_bits(u32::from(rt.index()) + 1);
    let ptr = address(env, rn, 0, width.bytes() * 2);
    let cmp = pack_pair(env, width, rs, rs2);
    let new = pack_pair(env, width, rt, rt2);
    let old = if width == Width::W32 {
        let pair = env.ir.emit_val(format_args!(
            "cmpxchg volatile ptr {ptr}, i64 {cmp}, i64 {new} seq_cst seq_cst, align 8"
        ));
        env.ir.emit_val(format_args!("extractvalue {{ i64, i1 }} {pair}, 0"))
    } else {
        let pair = env.ir.emit_val(format_args!(
            "call {{ i128, i1 }} @__xpatch_cmpxchg128(ptr {ptr}, i128 {cmp}, i128 {new})"
        ));
        env.ir.emit_val(format_args!("extractvalue {{ i128, i1 }} {pair}, 0"))
    };
    unpack_pair(env, width, old, rs, rs2);
}

fn lift_load(
    env: &mut LiftEnv,
    size: MemSize,
    signed: Option<Width>,
    offset: i64,
    rt: Reg,
    rn: SpReg,
) {
    let (ty, align) = (size.ir_type(), size.bytes());
    let ptr = address(env, rn, offset, align);
    let raw = env
        .ir
        .emit_val(format_args!("load atomic volatile {ty}, ptr {ptr} acquire, align {align}"));
    let (width, ext) = match signed {
        Some(w) => (w, Cast::Sext),
        None => (Width::X64, Cast::Zext),
    };
    let val = env.ir.cast(ext, ty, raw, IrType::from_width(width));
    env.write_gp(rt, width, val);
}

fn lift_store(env: &mut LiftEnv, size: MemSize, offset: i64, rt: Reg, rn: SpReg) {
    let (ty, align) = (size.ir_type(), size.bytes());
    let ptr = address(env, rn, offset, align);
    let raw = env.read_gp(rt, Width::X64);
    let val = env.ir.cast(Cast::Trunc, IrType::I64, raw, ty);
    env.ir.emit_void(format_args!(
        "store atomic volatile {ty} {val}, ptr {ptr} seq_cst, align {align}"
    ));
}

fn lift_ldxr(env: &mut LiftEnv, size: MemSize, rt: Reg, rn: SpReg) {
    let (ty, align) = (size.ir_type(), size.bytes());
    let ptr = address(env, rn, 0, align);
    let raw = env
        .ir
        .emit_val(format_args!("load atomic volatile {ty}, ptr {ptr} acquire, align {align}"));
    let val = env.ir.cast(Cast::Zext, ty, raw, IrType::I64);
    env.ir.emit_void(format_args!("call void @__xpatch_excl_mark(ptr {ptr}, i64 {val}, i64 0)"));
    env.write_gp(rt, Width::X64, val);
}

fn lift_stxr(env: &mut LiftEnv, size: MemSize, rs: Reg, rt: Reg, rn: SpReg) {
    let (ty, align) = (size.ir_type(), size.bytes());
    let ptr = address(env, rn, 0, align);
    let raw = env.read_gp(rt, Width::X64);
    let val = env.ir.cast(Cast::Trunc, IrType::I64, raw, ty);
    let helper = match size {
        MemSize::B8 => "@__xpatch_stxr8",
        MemSize::H16 => "@__xpatch_stxr16",
        MemSize::W32 => "@__xpatch_stxr32",
        _ => "@__xpatch_stxr64",
    };
    let status = env.ir.emit_val(format_args!("call i32 {helper}(ptr {ptr}, {ty} {val})"));
    env.write_gp(rs, Width::W32, status);
}

fn lift_ldxp(env: &mut LiftEnv, width: Width, rt: Reg, rt2: Reg, rn: SpReg) {
    let ptr = address(env, rn, 0, width.bytes() * 2);
    if width == Width::W32 {
        let val =
            env.ir.emit_val(format_args!("load atomic volatile i64, ptr {ptr} acquire, align 8"));
        env.ir
            .emit_void(format_args!("call void @__xpatch_excl_mark(ptr {ptr}, i64 {val}, i64 0)"));
        unpack_pair(env, Width::W32, val, rt, rt2);
    } else {
        let val = env.ir.emit_val(format_args!("call i128 @__xpatch_load128(ptr {ptr})"));
        let lo = env.ir.cast(Cast::Trunc, IrType::I128, val, IrType::I64);
        let hi128 = env.ir.binop(BinOp::Lshr, IrType::I128, val, 64);
        let hi = env.ir.cast(Cast::Trunc, IrType::I128, hi128, IrType::I64);
        env.ir.emit_void(format_args!(
            "call void @__xpatch_excl_mark(ptr {ptr}, i64 {lo}, i64 {hi})"
        ));
        env.write_gp(rt, Width::X64, lo);
        env.write_gp(rt2, Width::X64, hi);
    }
}

fn lift_stxp(env: &mut LiftEnv, width: Width, rs: Reg, rt: Reg, rt2: Reg, rn: SpReg) {
    let ptr = address(env, rn, 0, width.bytes() * 2);
    let packed = pack_pair(env, width, rt, rt2);
    let status = if width == Width::W32 {
        env.ir.emit_val(format_args!("call i32 @__xpatch_stxr64(ptr {ptr}, i64 {packed})"))
    } else {
        env.ir.emit_val(format_args!("call i32 @__xpatch_stxp64(ptr {ptr}, i128 {packed})"))
    };
    env.write_gp(rs, Width::W32, status);
}

fn pack_pair(env: &mut LiftEnv, width: Width, r0: Reg, r1: Reg) -> Val {
    let (half_ty, full_ty, shift) = match width {
        Width::W32 => (IrType::I32, IrType::I64, 32),
        Width::X64 => (IrType::I64, IrType::I128, 64),
    };
    let a = env.read_gp(r0, width);
    let b = env.read_gp(r1, width);
    let lo = env.ir.cast(Cast::Zext, half_ty, a, full_ty);
    let hi = env.ir.cast(Cast::Zext, half_ty, b, full_ty);
    let hi_sh = env.ir.binop(BinOp::Shl, full_ty, hi, shift);
    env.ir.binop(BinOp::Or, full_ty, lo, hi_sh)
}

fn unpack_pair(env: &mut LiftEnv, width: Width, packed: Val, r0: Reg, r1: Reg) {
    let (half_ty, full_ty, shift) = match width {
        Width::W32 => (IrType::I32, IrType::I64, 32),
        Width::X64 => (IrType::I64, IrType::I128, 64),
    };
    let lo = env.ir.cast(Cast::Trunc, full_ty, packed, half_ty);
    let hi_full = env.ir.binop(BinOp::Lshr, full_ty, packed, shift);
    let hi = env.ir.cast(Cast::Trunc, full_ty, hi_full, half_ty);
    env.write_gp(r0, width, lo);
    env.write_gp(r1, width, hi);
}

fn address(env: &mut LiftEnv, rn: SpReg, offset: i64, bytes: u32) -> Val {
    if rn.is_sp() {
        env.note_sp_access(offset, bytes);
    }
    let base = env.read_sp_or_gp(rn, Width::X64);
    let addr = if offset == 0 { base } else { env.ir.binop(BinOp::Add, IrType::I64, base, offset) };
    env.ir.int_to_ptr(addr)
}
