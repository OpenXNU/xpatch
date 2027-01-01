//! Calls through pointers. All functions that a pointer can reach have a second entry with the same
//! signature, so calls between translated functions keep their arguments in registers. Other
//! pointers go through the `cpu` struct.
use crate::addresses::external_symbol;
use crate::cpu;
use crate::ret_shape::{RetShape, reg_type};
use abi::{Convention, FnPlan, StackSlots};
use arm64::{PhysReg, RegSet};
use ir::{IrBuilder, IrType, Val};
use patch::{CALL_POINTER, ENTRY_BYTES, ENTRY_TABLE, STACK_LAYOUT, shared_symbol};

/// It returns results like `swiftcc`, and can jump to other functions.
const CONVENTION: &str = "swifttailcc";
const DISPATCHER: &str = "__xpatch_pointer";
const THROUGH_MEMORY: &str = "__xpatch_pointer_native";
const TABLE: &str = "__xpatch_direct_entries";
const SELF: PhysReg = PhysReg::Gp(20);
const ERROR: PhysReg = PhysReg::Gp(21);
/// The error is passed in memory, because LLVM does not allow `swifterror` in jumps.
const ERROR_PLACE: &str = "%error_place";

pub fn emit_error_place(ir: &mut IrBuilder, convention: Convention) {
    if convention.args.contains(ERROR) {
        ir.raw_line(&format!("  {ERROR_PLACE} = alloca i64"));
    }
}

pub fn results(convention: Convention) -> RetShape {
    RetShape::new(convention.results - RegSet::from(ERROR))
}

fn signature(convention: Convention) -> String {
    let params = convention.args.iter().map(|reg| match reg {
        SELF => "ptr swiftself %self, ".to_owned(),
        ERROR => format!("ptr {ERROR_PLACE}, "),
        _ => format!("{} %p_{reg}, ", reg_type(reg)),
    });
    format!("({}i64 %sp, i64 %layout, i64 %target)", params.collect::<String>())
}

fn define(ir: &mut IrBuilder, name: &str, convention: Convention) {
    let (ty, params) = (results(convention).llvm_type(), signature(convention));
    ir.raw_line(&format!("define internal {CONVENTION} {ty} @{name}{params} #0 {{"));
}

/// Gives the arguments that are not integers the name that the others have.
fn emit_params(ir: &mut IrBuilder, convention: Convention) {
    if convention.args.contains(SELF) {
        ir.raw_line(&format!("  %p_{SELF} = ptrtoint ptr %self to i64"));
    }
    if convention.args.contains(ERROR) {
        ir.raw_line(&format!("  %p_{ERROR} = load i64, ptr {ERROR_PLACE}"));
    }
}

fn emit_results(ir: &mut IrBuilder, convention: Convention, values: &[(PhysReg, Val)]) {
    let find = |reg| values.iter().find(|&&(other, _)| other == reg).map(|&(_, value)| value);
    if let Some(error) = find(ERROR) {
        ir.store(IrType::I64, error, ERROR_PLACE);
    }
    for reg in (convention.results - RegSet::from(ERROR)).iter() {
        ir.alloca_slot(reg, find(reg).unwrap_or(Val::Poison));
    }
    results(convention).emit_ret(ir);
    ir.raw_line("}\n");
}

fn entry_symbol(start: u64) -> String {
    format!("p_{start:x}")
}

/// The second entry of a translated function.
pub fn emit_entry(ir: &mut IrBuilder, start: u64, plan: &FnPlan, convention: Convention) {
    define(ir, &entry_symbol(start), convention);
    emit_params(ir, convention);
    let known = convention.args;
    let mut args: Vec<String> = Vec::new();
    for reg in plan.live_in.iter() {
        let value = if known.contains(reg) { format!("%p_{reg}") } else { Val::Zero.to_string() };
        args.push(format!("{} {value}", reg_type(reg)));
    }
    if plan.caller_arg_bytes > 0 {
        ir.raw_line("  %stack = inttoptr i64 %sp to ptr");
        args.push("ptr %stack".to_owned());
    }
    let values = RetShape::new(plan.live_out).emit_call(ir, start, &args);
    emit_results(ir, convention, &values);
}

/// The second entry of a function that a patch replaces, or of an imported one.
pub fn emit_native_entry(ir: &mut IrBuilder, start: u64, native: &str, convention: Convention) {
    emit_through_memory(ir, &entry_symbol(start), convention, &format!("void @{native}(ptr %cpu)"));
}

fn emit_through_memory(ir: &mut IrBuilder, name: &str, convention: Convention, call: &str) {
    define(ir, name, convention);
    emit_params(ir, convention);
    cpu::emit_cpu(ir, "%cpu");
    for reg in convention.args.iter() {
        cpu::store_reg(ir, "%cpu", reg, format_args!("%p_{reg}"));
    }
    cpu::store_reg(ir, "%cpu", PhysReg::SP, "%sp");
    cpu::store_reg(ir, "%cpu", STACK_LAYOUT, "%layout");
    ir.emit_void(format_args!("call {call}"));
    let load = |reg| (reg, cpu::load_reg(ir, "%cpu", reg));
    let values: Vec<_> = convention.results.iter().map(load).collect();
    emit_results(ir, convention, &values);
}

/// Emits the function that all calls through pointers use.
pub fn emit_dispatcher(ir: &mut IrBuilder, functions: &[u64], convention: Convention) {
    let entries: Vec<String> =
        functions.iter().map(|&start| format!("ptr @{}", entry_symbol(start))).collect();
    let count = entries.len();
    let entries = entries.join(", ");
    ir.raw_line(&format!("@{TABLE} = internal constant [{count} x ptr] [{entries}]"));
    let call = format!("void @{CALL_POINTER}(ptr %cpu, i64 %target)");
    emit_through_memory(ir, THROUGH_MEMORY, convention, &call);

    let ty = results(convention).llvm_type();
    let params = signature(convention);
    define(ir, DISPATCHER, convention);
    ir.raw_line(&format!(
        "  %offset = sub i64 %target, ptrtoint (ptr @{ENTRY_TABLE} to i64)
  %index = udiv i64 %offset, {ENTRY_BYTES}
  %is_translated = icmp ult i64 %index, {count}
  br i1 %is_translated, label %translated, label %native
translated:
  %place = getelementptr ptr, ptr @{TABLE}, i64 %index
  %function = load ptr, ptr %place
  %result = musttail call {CONVENTION} {ty} %function{params}
  ret {ty} %result
native:
  %other = musttail call {CONVENTION} {ty} @{THROUGH_MEMORY}{params}
  ret {ty} %other
}}
"
    ));
}

pub enum Callee<'a> {
    Pointer(Val),
    /// A function of another translated file.
    Import(&'a str),
}

fn import_symbol(name: &str) -> String {
    format!("@\"i_{name}\"")
}

/// Calls a function of another translated file with the registers of arm64.
pub fn emit_shared_import(
    ir: &mut IrBuilder,
    name: &str,
    is_optional: bool,
    convention: Convention,
) {
    let shared = external_symbol(&shared_symbol(name));
    let linkage = if is_optional { "extern_weak" } else { "external" };
    ir.raw_line(&format!("declare {linkage} void {shared}(ptr)"));
    let call = format!("void {shared}(ptr %cpu)");
    emit_through_memory(ir, &import_symbol(name)[1..], convention, &call);
}

/// `args` are the registers that can hold arguments.
pub fn emit_call(
    ir: &mut IrBuilder,
    callee: &Callee<'_>,
    stack: Val,
    slots: Option<&StackSlots>,
    args: RegSet,
    convention: Convention,
) {
    let mut values = String::new();
    for reg in convention.args.iter() {
        let value = if args.contains(reg) { ir.load_slot(reg) } else { Val::Poison };
        values += &match reg {
            SELF if value == Val::Poison => "ptr swiftself poison, ".to_owned(),
            SELF => format!("ptr swiftself {}, ", ir.int_to_ptr(value)),
            ERROR => {
                let value = ir.load_slot(ERROR);
                ir.store(IrType::I64, value, ERROR_PLACE);
                format!("ptr {ERROR_PLACE}, ")
            }
            _ => format!("{} {value}, ", reg_type(reg)),
        };
    }
    let layout = slots.map_or(0, StackSlots::mask);
    let shape = results(convention);
    let ty = shape.llvm_type();
    let (function, target) = match callee {
        Callee::Pointer(target) => (format!("@{DISPATCHER}"), *target),
        Callee::Import(name) => (import_symbol(name), Val::Zero),
    };
    let call =
        format!("{CONVENTION} {ty} {function}({values}i64 {stack}, i64 {layout}, i64 {target})");
    for (reg, value) in shape.emit_results(ir, &call) {
        ir.store_slot(reg, value);
    }
    if convention.results.contains(ERROR) {
        let error = ir.load(IrType::I64, ERROR_PLACE);
        ir.store_slot(ERROR, error);
    }
}
