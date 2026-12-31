use crate::addresses::{Addresses, external_symbol};
use crate::exceptions::{emit_landing_pads, unwind_label};
use crate::pointer_calls::Callee;
use crate::ret_shape::{RetShape, direct_symbol, reg_type};
use crate::{async_functions, cpu, pointer_calls, select_chain, swift_calls};
use abi::{AsyncArgs, Convention, DecodedFn, FnPlan, ProgramPlan, STACK_ALIGN};
use arm64::{INSN_BYTES, PhysReg, RegSet};
use ir::ops::BinOp;
use ir::{Flag, IrBuilder, IrType, Label, LiftEnv, LiftError, Resolver, Val};
use isa::Insn;
use isa::add_sub::AddSub;
use isa::branch::Branch;
use macho::{ExceptionTable, Retain};
use patch::Arm64Layout;
use std::collections::{BTreeMap, BTreeSet};
use strum::IntoEnumIterator;

const CALLER_ARGS: &str = "caller_args";

pub struct ModuleCtx<'a> {
    pub exceptions: &'a BTreeMap<u64, ExceptionTable>,
    pub addresses: &'a Addresses<'a>,
    pub plan: &'a ProgramPlan,
    pub native_layouts: &'a BTreeMap<u64, (String, Arm64Layout)>,
    pub untyped: &'a BTreeMap<u64, String>,
    /// The part of `untyped` that is in other translated files.
    pub shared: &'a BTreeMap<u64, String>,
    pub retains: &'a BTreeMap<u64, Retain>,
    pub convention: Convention,
    pub swift_results: &'a BTreeMap<u64, RegSet>,
    pub strict_fp: BTreeSet<u64>,
}

pub fn emit_direct_fn(
    ir: &mut IrBuilder,
    f: &DecodedFn,
    plan: &FnPlan,
    ctx: &ModuleCtx<'_>,
) -> Result<(), LiftError> {
    let shape = RetShape::new(plan.live_out);
    let exceptions = ctx.exceptions.get(&f.start);
    let personality = exceptions
        .map(|table| format!(" personality ptr {}", external_symbol(&table.personality)))
        .unwrap_or_default();
    // `_Unwind_Resume` continues with the caller, so that has to stay a function of its own.
    let noinline = if plan.dynamic_stack || exceptions.is_some() { " noinline" } else { "" };
    let symbol = direct_symbol(f.start);
    let definition = match &plan.async_abi {
        Some(abi) => async_functions::definition(&symbol, &abi.args),
        None => format!("{} @{symbol}({})", shape.definition(), format_params(plan)),
    };
    ir.strict_fp = ctx.strict_fp.contains(&f.start);
    let strict = if ir.strict_fp { " strictfp" } else { "" };
    ir.raw_line(&format!("define internal {definition} #0{noinline}{strict}{personality} {{"));
    ir.label("entry");
    if let Some(abi) = &plan.async_abi {
        async_functions::emit_params(ir, plan, &abi.args, CALLER_ARGS);
    }
    emit_slots(ir, plan, ctx.convention);
    ir.br(Label(f.start));

    let block_addrs: BTreeSet<u64> = f.insns.iter().map(|&(a, _)| a).collect();
    let mut env = LiftEnv::new(core::mem::take(ir));
    env.private_frame = plan.private_frame;
    env.real_stack = plan.dynamic_stack;
    let mut res = FnResolver { ctx, f, block_addrs: &block_addrs, shape: &shape, plan };
    for &(addr, insn) in &f.insns {
        env.ir.label(Label(addr));
        env.addr = addr;
        env.base_is_frame = plan.base_accesses.contains(&addr);
        env.index_in_frame = plan.indexed_accesses.contains(&addr);
        env.terminated = false;
        env.ir.unwind_to = unwind_label(f, addr);
        if let Some(pointer) = f.symbol_addresses.get(&addr) {
            let value = ctx.addresses.pointer(pointer.target)?;
            if pointer.is_loaded {
                let value = env.ir.load(IrType::I64, value);
                env.ir.store_slot(pointer.rd, value);
            } else {
                env.ir.store_slot_expr(pointer.rd, format_args!("ptrtoint (ptr {value} to i64)"));
            }
        } else if let Some(&var) = f.thread_vars.get(&addr) {
            let var = ctx.addresses.thread_var(var);
            let ptr =
                env.ir.emit_val(format_args!("call ptr @llvm.threadlocal.address.p0(ptr {var})"));
            let value = env.ir.ptr_to_int(ptr);
            env.ir.store_slot(PhysReg::Gp(0), value);
            if matches!(insn, Insn::Branch(Branch::JumpReg { .. })) {
                res.emit_ret(&mut env);
                env.terminated = true;
            }
        } else {
            env.arg_address = plan.arg_addresses.get(&addr).map(|&offset| {
                let ptr = env.ir.ptr_offset(format_args!("%{CALLER_ARGS}"), offset.cast_unsigned());
                env.ir.ptr_to_int(ptr)
            });
            match (insn, env.arg_address) {
                (Insn::AddSub(AddSub::Imm { rd, .. }), Some(address)) => {
                    env.ir.store_slot(rd, address);
                }
                _ => isa::lift(insn, &mut env, &mut res)?,
            }
        }
        let next = addr + INSN_BYTES;
        if env.terminated {
            continue;
        } else if let Some(chain) = f.select_chains.get(&addr) {
            select_chain::emit(&mut env, chain, Label(next));
        } else if block_addrs.contains(&next) {
            env.ir.br(Label(next));
        } else {
            env.ir.trap();
        }
    }
    *ir = env.ir;
    ir.unwind_to = None;
    ir.strict_fp = false;
    if let Some(table) = exceptions {
        emit_landing_pads(ir, f, table);
    }
    ir.raw_line("}\n");
    Ok(())
}

fn emit_slots(ir: &mut IrBuilder, plan: &FnPlan, convention: Convention) {
    let is_param = |reg| match &plan.async_abi {
        Some(abi) => async_functions::has_param(&abi.args, reg),
        None => true,
    };
    for reg in plan.used_regs.iter() {
        if plan.live_in.contains(reg) && is_param(reg) {
            ir.alloca_slot(reg, format_args!("%{}", param_name(reg)));
        } else {
            ir.alloca_slot(reg, Val::Zero);
        }
    }
    for flag in Flag::iter() {
        ir.alloca_slot(flag, false);
    }
    if !plan.direct_calls.is_empty() {
        swift_calls::emit_error_slot(ir);
    }
    if !plan.pointer_calls.is_empty() {
        pointer_calls::emit_error_place(ir, convention);
    }
    emit_frame(ir, plan);
}

/// `sp` starts at the end of the frame. The stack arguments, which follow it on arm64, are read
/// from the memory of the caller instead.
fn emit_frame(ir: &mut IrBuilder, plan: &FnPlan) {
    let frame = plan.frame_size;
    let top = if plan.dynamic_stack {
        emit_real_stack(ir)
    } else if frame > 0 {
        let stack = ir.emit_val(format_args!("alloca [{frame} x i8], align {STACK_ALIGN}"));
        ir.ptr_offset(stack, frame)
    } else {
        return;
    };
    let sp = ir.ptr_to_int(top);
    ir.store_slot(PhysReg::SP, sp);
}

/// Returns the real stack pointer. The size goes through an empty `asm`, because LLVM would
/// move an allocation of a known size to another place.
fn emit_real_stack(ir: &mut IrBuilder) -> Val {
    let size = ir.emit_val(format_args!("call i64 asm \"\", \"=r,0\"(i64 0)"));
    ir.emit_val(format_args!("alloca i8, i64 {size}, align {STACK_ALIGN}"))
}

fn param_name(reg: PhysReg) -> String {
    format!("p_{reg}")
}

fn format_params(plan: &FnPlan) -> String {
    let mut params: Vec<String> =
        plan.live_in.iter().map(|r| format!("{} %{}", reg_type(r), param_name(r))).collect();
    if plan.caller_arg_bytes > 0 {
        params.push(format!("ptr %{CALLER_ARGS}"));
    }
    params.join(", ")
}

pub fn segment_symbol(name: &str) -> String {
    format!("image_{name}")
}

struct FnResolver<'a> {
    ctx: &'a ModuleCtx<'a>,
    f: &'a DecodedFn,
    block_addrs: &'a BTreeSet<u64>,
    shape: &'a RetShape,
    plan: &'a FnPlan,
}

impl Resolver for FnResolver<'_> {
    fn pc_rel_addr(&mut self, ir: &mut IrBuilder, target: u64) -> Result<Val, LiftError> {
        let value = self.ctx.addresses.data(target)?;
        Ok(ir.emit_val(format_args!("ptrtoint ptr {value} to i64")))
    }

    fn emit_jump(&mut self, env: &mut LiftEnv, target: u64) -> Result<(), LiftError> {
        if self.block_addrs.contains(&target) {
            env.ir.br(Label(target));
            Ok(())
        } else {
            self.emit_call(env, target, true)
        }
    }

    fn emit_cond_jump(
        &mut self,
        env: &mut LiftEnv,
        taken: Val,
        target: u64,
        fall: Label,
    ) -> Result<(), LiftError> {
        if !self.block_addrs.contains(&target) {
            return Err(LiftError::new(
                env.addr,
                format!("conditional branch to outside target {target:#x}"),
            ));
        }
        env.ir.br_cond(taken, Label(target), fall);
        Ok(())
    }

    fn emit_call(&mut self, env: &mut LiftEnv, target: u64, tail: bool) -> Result<(), LiftError> {
        if let Some(retain) = self.ctx.retains.get(&target) {
            cpu::emit_retain(&mut env.ir, retain);
        } else if tail && self.plan.async_abi.is_some() && self.is_async(target) {
            return self.emit_async_jump(env, target);
        } else if let Some((name, layout)) = self.ctx.native_layouts.get(&target) {
            let args = layout.uses_stack().then(|| self.stack_args(&mut env.ir, tail));
            cpu::emit_native_call(&mut env.ir, name, layout, args);
        } else if let Some(name) = self.ctx.shared.get(&target) {
            self.emit_unknown_call(env, &Callee::Import(name), tail);
        } else if let Some(name) = self.ctx.untyped.get(&target) {
            let function = self.ctx.addresses.symbol(name)?;
            if let Some(&args) = self.plan.direct_calls.get(&env.addr) {
                let results = self.ctx.swift_results.get(&target);
                let results = results.copied().unwrap_or(self.ctx.convention.results);
                swift_calls::emit_call(&mut env.ir, &function, args, results);
                if tail {
                    self.emit_ret(env);
                }
                return Ok(());
            }
            let function = env.ir.emit_val(format_args!("ptrtoint ptr {function} to i64"));
            self.emit_unknown_call(env, &Callee::Pointer(function), tail);
        } else if let Some(callee) = self.ctx.plan.funcs.get(&target) {
            if let Some(abi) = &callee.async_abi {
                if tail {
                    let reason = "jump to an async function from another kind of function";
                    return Err(LiftError::new(env.addr, reason));
                }
                self.emit_async_call(env, &format!("@{}", direct_symbol(target)), &abi.args, false);
            } else {
                self.emit_direct_call(&mut env.ir, target, callee, tail);
            }
        } else {
            return Err(LiftError::new(env.addr, format!("call to unknown target {target:#x}")));
        }
        if tail {
            self.emit_ret(env);
        } else if self.ctx.plan.noreturn.contains(&target) {
            env.ir.trap();
            env.terminated = true;
        }
        Ok(())
    }

    fn emit_indirect(
        &mut self,
        env: &mut LiftEnv,
        target: Val,
        tail: bool,
    ) -> Result<(), LiftError> {
        if tail && let Some(targets) = self.f.jump_tables.get(&env.addr) {
            return self.emit_jump_table(env, target, targets);
        }
        if tail && let Some(abi) = &self.plan.async_abi {
            let target = env.ir.int_to_ptr(target);
            self.emit_async_call(env, &target.to_string(), &abi.exits[&env.addr].args, true);
            self.emit_ret(env);
            return Ok(());
        }
        self.emit_unknown_call(env, &Callee::Pointer(target), tail);
        if tail {
            self.emit_ret(env);
        }
        Ok(())
    }

    fn emit_ret(&mut self, env: &mut LiftEnv) {
        self.shape.emit_ret(&mut env.ir);
    }
}

impl FnResolver<'_> {
    fn emit_unknown_call(&self, env: &mut LiftEnv, callee: &Callee<'_>, tail: bool) {
        let stack = self.stack_args(&mut env.ir, tail);
        let slots = self.plan.call_slots.get(&env.addr);
        let args = self.plan.pointer_calls.get(&env.addr).copied().unwrap_or_default();
        pointer_calls::emit_call(&mut env.ir, callee, stack, slots, args, self.ctx.convention);
    }

    fn is_async(&self, target: u64) -> bool {
        self.ctx.untyped.contains_key(&target)
            || self.ctx.plan.funcs.get(&target).is_some_and(|callee| callee.async_abi.is_some())
    }

    /// The memory of this function is gone when the next one runs, so all arguments are values.
    fn emit_async_jump(&mut self, env: &mut LiftEnv, target: u64) -> Result<(), LiftError> {
        let own = self.plan.async_abi.as_ref();
        let exit = own.and_then(|abi| abi.exits.get(&env.addr));
        let exit = exit.ok_or_else(|| LiftError::new(env.addr, "unknown stack pointer at exit"))?;
        let callee = self.ctx.plan.funcs.get(&target).and_then(|plan| plan.async_abi.as_ref());
        let (symbol, args) = match (callee, self.ctx.untyped.get(&target)) {
            (Some(callee), _) => (format!("@{}", direct_symbol(target)), &callee.args),
            (None, Some(name)) => (external_symbol(name), &exit.args),
            (None, None) => return Err(LiftError::new(env.addr, "jump to unknown function")),
        };
        self.emit_async_call(env, &symbol, args, true);
        self.emit_ret(env);
        Ok(())
    }

    fn emit_async_call(&self, env: &mut LiftEnv, target: &str, args: &AsyncArgs, is_jump: bool) {
        let exits = self.plan.async_abi.as_ref().map(|abi| &abi.exits);
        let sp = exits.filter(|_| is_jump).and_then(|exits| exits.get(&env.addr)).map(|e| e.sp);
        let address = |ir: &mut IrBuilder, offset: u32| match sp {
            Some(sp) if sp + i64::from(offset) >= 0 && self.plan.caller_arg_bytes > 0 => {
                let offset = (sp + i64::from(offset)).cast_unsigned();
                ir.ptr_offset(format_args!("%{CALLER_ARGS}"), offset)
            }
            _ => {
                let sp = ir.load_slot(PhysReg::SP);
                let sp = ir.int_to_ptr(sp);
                ir.ptr_offset(sp, offset)
            }
        };
        async_functions::emit_call(
            &mut env.ir,
            target,
            args,
            self.plan.used_regs,
            is_jump,
            address,
        );
    }

    fn stack_args(&self, ir: &mut IrBuilder, tail: bool) -> Val {
        if tail && self.plan.caller_arg_bytes > 0 {
            ir.emit_val(format_args!("ptrtoint ptr %{CALLER_ARGS} to i64"))
        } else if self.plan.used_regs.contains(PhysReg::SP) {
            ir.load_slot(PhysReg::SP)
        } else {
            Val::Int(0)
        }
    }

    fn emit_jump_table(
        &self,
        env: &mut LiftEnv,
        target: Val,
        targets: &[u64],
    ) -> Result<(), LiftError> {
        let base = self.ctx.addresses.data(self.f.start)?;
        let base = env.ir.emit_val(format_args!("ptrtoint ptr {base} to i64"));
        let offset = env.ir.binop(BinOp::Sub, IrType::I64, target, base);
        let cases: Vec<String> = targets
            .iter()
            .map(|&to| {
                let offset = to.wrapping_sub(self.f.start).cast_signed();
                format!("i64 {offset}, label %{}", Label(to))
            })
            .collect();
        let bad = format!("bad_{:x}", env.addr);
        env.ir.emit_void(format_args!("switch i64 {offset}, label %{bad} [ {} ]", cases.join(" ")));
        env.ir.label(bad);
        env.ir.trap();
        Ok(())
    }

    fn emit_direct_call(&self, ir: &mut IrBuilder, target: u64, callee: &FnPlan, tail: bool) {
        let mut args = Vec::new();
        for reg in callee.live_in.iter() {
            let is_used = self.plan.used_regs.contains(reg);
            let val = if is_used { ir.load_slot(reg) } else { Val::Zero };
            args.push(format!("{} {val}", reg_type(reg)));
        }
        if callee.caller_arg_bytes > 0 {
            let stack = self.stack_args(ir, tail);
            let stack = ir.int_to_ptr(stack);
            args.push(format!("ptr {stack}"));
        }
        for (reg, val) in RetShape::new(callee.live_out).emit_call(ir, target, &args) {
            if self.plan.used_regs.contains(reg) {
                ir.store_slot(reg, val);
            }
        }
    }
}
