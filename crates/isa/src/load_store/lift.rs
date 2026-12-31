use super::{LoadStore, MemSize, OffsetMode};
use crate::add_sub::lift::apply_extend;
use arm64::{AddrMode, Reg, RegSet, SpReg, VecReg, Width};
use ir::ops::{BinOp, Cast};
use ir::{BaseAccess, ByteRange, IrType, LiftEnv, LiftError, MemAccess, Resolver, Val};

pub(crate) struct Address {
    pub addr: Val,
    new_base: Option<Val>,
    access: MemAccess,
}

pub fn lift(insn: LoadStore, env: &mut LiftEnv, res: &mut dyn Resolver) -> Result<(), LiftError> {
    match insn {
        LoadStore::Gp { load, size, signed, rt, rn, mode } => {
            let at = single_address(env, rn, mode, size.bytes());
            note_transfer(env, load, rn, rt.into());
            write_back_store(env, load, rn, &at);
            lift_gp(env, load, size, signed, rt, &at);
            write_back_load(env, load, rn, &at);
        }
        LoadStore::Vec { load, size, vt, rn, mode } => {
            let at = single_address(env, rn, mode, size.bytes());
            note_transfer(env, load, rn, vt.into());
            write_back_store(env, load, rn, &at);
            lift_vec(env, load, size, vt, at.addr, at.access);
            write_back_load(env, load, rn, &at);
        }
        LoadStore::Pair { load, width, signed, rt, rt2, rn, mode } => {
            let at = pair_address(env, rn, mode, width.bytes());
            note_transfer(env, load, rn, RegSet::from(rt) | rt2.into());
            write_back_store(env, load, rn, &at);
            lift_pair(env, load, width, signed, rt, rt2, &at);
            write_back_load(env, load, rn, &at);
        }
        LoadStore::VecPair { load, size, vt, vt2, rn, mode } => {
            let at = pair_address(env, rn, mode, size.bytes());
            note_transfer(env, load, rn, RegSet::from(vt) | vt2.into());
            let second = env.ir.binop(BinOp::Add, IrType::I64, at.addr, size.bytes());
            write_back_store(env, load, rn, &at);
            lift_vec(env, load, size, vt, at.addr, at.access);
            lift_vec(env, load, size, vt2, second, at.access);
            write_back_load(env, load, rn, &at);
        }
        LoadStore::Literal { size, signed, rt, target } => {
            let addr = res.pc_rel_addr(&mut env.ir, target)?;
            let at = Address { addr, new_base: None, access: MemAccess::Shared };
            lift_gp(env, true, size, signed, rt, &at);
        }
        LoadStore::VecLiteral { size, vt, target } => {
            let addr = res.pc_rel_addr(&mut env.ir, target)?;
            lift_vec(env, true, size, vt, addr, MemAccess::Shared);
        }
        LoadStore::VecStruct(vs) => super::vec_struct::lift(vs, env),
        LoadStore::Prefetch => {}
    }
    Ok(())
}

fn note_transfer(env: &mut LiftEnv, load: bool, rn: SpReg, regs: RegSet) {
    if rn.is_sp() {
        let sp = &mut env.trace.sp;
        if load { &mut sp.restored } else { &mut sp.spilled }.insert(regs);
    } else if let Some(access) = &mut env.trace.base_access
        && !load
        && regs.contains(rn.into())
    {
        access.leaks_base = true;
    }
}

/// A store moves `sp` first, because a signal can overwrite everything below it.
fn write_back_store(env: &mut LiftEnv, load: bool, rn: SpReg, at: &Address) {
    if !load {
        write_back(env, rn, at);
    }
}

fn write_back_load(env: &mut LiftEnv, load: bool, rn: SpReg, at: &Address) {
    if load {
        write_back(env, rn, at);
    }
}

pub(crate) fn write_back(env: &mut LiftEnv, rn: SpReg, at: &Address) {
    if let Some(base) = at.new_base {
        env.write_sp_or_gp(rn, Width::X64, base);
    }
}

fn lift_gp(
    env: &mut LiftEnv,
    load: bool,
    size: MemSize,
    signed: Option<Width>,
    rt: Reg,
    at: &Address,
) {
    let ptr = env.ir.int_to_ptr(at.addr);
    let ty = size.ir_type();
    if load {
        let raw = env.guest_load(ty, ptr, at.access);
        let (width, extend) = match signed {
            Some(width) => (width, Cast::Sext),
            None => (Width::X64, Cast::Zext),
        };
        let val = env.ir.cast(extend, ty, raw, IrType::from_width(width));
        env.write_gp(rt, width, val);
    } else {
        let src = env.read_gp(rt, Width::X64);
        let val = env.ir.cast(Cast::Trunc, IrType::I64, src, ty);
        env.guest_store(ty, val, ptr, at.access);
    }
}

fn lift_pair(
    env: &mut LiftEnv,
    load: bool,
    width: Width,
    signed: bool,
    rt: Reg,
    rt2: Reg,
    at: &Address,
) {
    let ty = IrType::from_width(width);
    let first = env.ir.int_to_ptr(at.addr);
    let second = env.ir.binop(BinOp::Add, IrType::I64, at.addr, width.bytes());
    let second = env.ir.int_to_ptr(second);
    if load {
        let v1 = env.guest_load(ty, first, at.access);
        let v2 = env.guest_load(ty, second, at.access);
        if signed {
            let s1 = env.ir.cast(Cast::Sext, ty, v1, IrType::I64);
            let s2 = env.ir.cast(Cast::Sext, ty, v2, IrType::I64);
            env.write_gp(rt, Width::X64, s1);
            env.write_gp(rt2, Width::X64, s2);
        } else {
            env.write_gp(rt, width, v1);
            env.write_gp(rt2, width, v2);
        }
    } else {
        let v1 = env.read_gp(rt, width);
        let v2 = env.read_gp(rt2, width);
        env.guest_store(ty, v1, first, at.access);
        env.guest_store(ty, v2, second, at.access);
    }
}

fn lift_vec(
    env: &mut LiftEnv,
    load: bool,
    size: MemSize,
    vt: VecReg,
    addr: Val,
    access: MemAccess,
) {
    let ptr = env.ir.int_to_ptr(addr);
    let ty = size.ir_type();
    match (load, size) {
        (true, MemSize::Q128) => {
            let v = env.guest_load(ty, ptr, access);
            env.write_vec(vt, ty, v);
        }
        (false, MemSize::Q128) => {
            let v = env.read_vec(vt, ty);
            env.guest_store(ty, v, ptr, access);
        }
        (true, _) => {
            let raw = env.guest_load(ty, ptr, access);
            let low = env.ir.cast(Cast::Zext, ty, raw, IrType::I64);
            env.write_vec_low(vt, low);
        }
        (false, _) => {
            let low = env.read_vec_low(vt);
            let val = env.ir.cast(Cast::Trunc, IrType::I64, low, ty);
            env.guest_store(ty, val, ptr, access);
        }
    }
}

fn single_address(env: &mut LiftEnv, rn: SpReg, mode: AddrMode, bytes: u32) -> Address {
    match mode {
        AddrMode::UnsignedOffset(off) => address(env, rn, OffsetMode::Offset(off), bytes),
        AddrMode::PreIndex(off) => address(env, rn, OffsetMode::PreIndex(off), bytes),
        AddrMode::PostIndex(off) => address(env, rn, OffsetMode::PostIndex(off), bytes),
        AddrMode::RegOffset { rm, extend, shift } => {
            if rn.is_sp() {
                env.trace.sp.escapes = true;
            }
            let base = env.read_sp_or_gp(rn, Width::X64);
            let off = apply_extend(env, rm, Width::X64, extend, shift);
            // A scaled index counts elements, so the address stays inside of what `base` points to.
            let addr = if env.index_in_frame || shift > 0 {
                let base = env.ir.int_to_ptr(base);
                let ptr = env.ir.ptr_offset(base, off);
                env.ir.ptr_to_int(ptr)
            } else {
                env.ir.binop(BinOp::Add, IrType::I64, base, off)
            };
            Address { addr, new_base: None, access: MemAccess::Shared }
        }
    }
}

fn pair_address(env: &mut LiftEnv, rn: SpReg, mode: OffsetMode, bytes: u32) -> Address {
    address(env, rn, mode, 2 * bytes)
}

pub(crate) fn address(env: &mut LiftEnv, rn: SpReg, mode: OffsetMode, bytes: u32) -> Address {
    let (OffsetMode::Offset(off) | OffsetMode::PreIndex(off) | OffsetMode::PostIndex(off)) = mode;
    let writes_back = !matches!(mode, OffsetMode::Offset(_));
    let after = matches!(mode, OffsetMode::PostIndex(_));
    let range = ByteRange::new(if after { 0 } else { off }, bytes);
    if rn.is_sp() {
        env.trace.sp.access = Some(range);
        if writes_back {
            env.trace.sp.delta = Some(off);
        }
    } else {
        env.trace.base_access = Some(BaseAccess { base: rn, range, leaks_base: writes_back });
    }
    if let Some(addr) = env.arg_address {
        env.trace.reads.insert(rn);
        return Address { addr, new_base: None, access: MemAccess::Shared };
    }
    let base = env.read_sp_or_gp(rn, Width::X64);
    let moved = env.ir.binop(BinOp::Add, IrType::I64, base, off);
    Address {
        addr: if after { base } else { moved },
        new_base: writes_back.then_some(moved),
        access: if rn.is_sp() || env.base_is_frame { MemAccess::Stack } else { MemAccess::Shared },
    }
}
