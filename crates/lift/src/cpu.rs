use crate::ret_shape::{RetShape, reg_type};
use abi::FnPlan;
use arm64::PhysReg;
use ir::{IrBuilder, IrType, Val};
use macho::Retain;
use patch::{
    Arm64Layout, CPU_ALIGN, CPU_BYTES, STACK_LAYOUT, X86_64_LAYOUT, cpu_offset, native_symbol,
};
use std::fmt::{Display, Write as _};

const STACK_WORD_BYTES: u64 = 8;

pub fn emit_cpu_entry(ir: &mut IrBuilder, start: u64, name: &str, plan: &FnPlan) {
    ir.raw_line(&format!("define void @{name}(ptr %cpu) #0 {{"));
    ir.label("entry");
    let mut args = Vec::new();
    for reg in plan.live_in.iter() {
        let val = load_reg(ir, "%cpu", reg);
        args.push(format!("{} {val}", reg_type(reg)));
    }
    if plan.caller_arg_bytes > 0 {
        let sp = load_reg(ir, "%cpu", PhysReg::SP);
        let sp = ir.int_to_ptr(sp);
        let sp = if plan.arg_slots.is_packed() { emit_packed_args(ir, plan, sp) } else { sp };
        args.push(format!("ptr {sp}"));
    }
    for (reg, val) in RetShape::new(plan.live_out).emit_call(ir, start, &args) {
        store_reg(ir, "%cpu", reg, val);
    }
    ir.emit_void(format_args!("ret void"));
    ir.raw_line("}\n");
}

/// Native callers use eight bytes for each argument.
fn emit_packed_args(ir: &mut IrBuilder, plan: &FnPlan, sp: Val) -> Val {
    let bytes = plan.caller_arg_bytes;
    let packed = ir.emit_val(format_args!("alloca [{bytes} x i8], align {}", abi::STACK_ALIGN));
    let layout = load_reg(ir, "%cpu", STACK_LAYOUT);
    let is_native = ir.emit_val(format_args!("icmp eq i64 {layout}, {X86_64_LAYOUT}"));
    ir.emit_void(format_args!("br i1 {is_native}, label %native, label %call"));
    ir.label("native");
    for (i, (offset, _)) in (0_u64..).zip(plan.arg_slots.iter()) {
        let from = ir.ptr_offset(sp, i * STACK_WORD_BYTES);
        let value = ir.load(IrType::I64, from);
        // The next argument overwrites what is too much.
        let to = ir.ptr_offset(packed, offset);
        ir.emit_void(format_args!("store i64 {value}, ptr {to}, align 1"));
    }
    ir.emit_void(format_args!("br label %call"));
    ir.label("call");
    ir.emit_val(format_args!("phi ptr [ {sp}, %entry ], [ {packed}, %native ]"))
}

pub fn emit_retain(ir: &mut IrBuilder, retain: &Retain) {
    let register = PhysReg::Gp(retain.register.unwrap_or_default());
    let object = ir.load_slot(register);
    let object = ir.int_to_ptr(object);
    let function = retain.function;
    if retain.returns_object {
        let object = ir.call(format_args!("ptr @{function}(ptr {object})"));
        let object = ir.ptr_to_int(object);
        ir.store_slot(PhysReg::Gp(0), object);
    } else {
        ir.call_void(format_args!("void @{function}(ptr {object})"));
    }
}

pub fn emit_cpu(ir: &mut IrBuilder, name: &str) {
    ir.raw_line(&format!("  {name} = alloca [{CPU_BYTES} x i8], align {CPU_ALIGN}"));
}

/// Emits a function that calls a bridge with values. Each inlined copy has its own `cpu` struct,
/// so LLVM can remove it together with the bridge.
pub fn emit_native_bridge(ir: &mut IrBuilder, name: &str, layout: &Arm64Layout) {
    let native = native_symbol(name);
    ir.raw_line(&format!("declare void @{native}(ptr)"));
    let shape = RetShape::new(layout.ret_regs);
    let params = layout.arg_regs.iter().map(|reg| format!("{} %p_{reg}, ", reg_type(reg)));
    let (ty, params) = (shape.llvm_type(), params.collect::<String>());
    let symbol = bridge_symbol(name);
    ir.raw_line(&format!("define internal {ty} @{symbol}({params}i64 %sp) alwaysinline #0 {{"));
    emit_cpu(ir, "%cpu");
    for reg in layout.arg_regs.iter() {
        store_reg(ir, "%cpu", reg, format_args!("%p_{reg}"));
    }
    store_reg(ir, "%cpu", PhysReg::SP, "%sp");
    ir.emit_void(format_args!("call void @{native}(ptr %cpu)"));
    for reg in layout.ret_regs.iter() {
        let value = load_reg(ir, "%cpu", reg);
        ir.alloca_slot(reg, value);
    }
    shape.emit_ret(ir);
    ir.raw_line("}\n");
}

fn bridge_symbol(name: &str) -> String {
    format!("__xpatch_bridge_{name}")
}

pub fn emit_native_call(ir: &mut IrBuilder, name: &str, layout: &Arm64Layout, stack: Option<Val>) {
    let mut args = String::new();
    for reg in layout.arg_regs.iter() {
        let value = ir.load_slot(reg);
        let _ = write!(args, "{} {value}, ", reg_type(reg));
    }
    let shape = RetShape::new(layout.ret_regs);
    let stack = stack.unwrap_or(Val::Int(0));
    let call = format!("{} @{}({args}i64 {stack})", shape.llvm_type(), bridge_symbol(name));
    for (reg, value) in shape.emit_results(ir, &call) {
        ir.store_slot(reg, value);
    }
}

pub fn load_reg(ir: &mut IrBuilder, cpu: &str, reg: PhysReg) -> Val {
    let ptr = ir.ptr_offset(cpu, cpu_offset(reg));
    ir.load(reg_type(reg), ptr)
}

pub fn store_reg(ir: &mut IrBuilder, cpu: &str, reg: PhysReg, val: impl Display) {
    let ptr = ir.ptr_offset(cpu, cpu_offset(reg));
    ir.store(reg_type(reg), val, ptr);
}
