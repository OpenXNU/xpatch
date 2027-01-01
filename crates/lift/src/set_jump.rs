//! Calls to `setjmp`. They cannot go through a bridge: `longjmp` would return to its stack frame,
//! which is gone by then.
use crate::addresses::external_symbol;
use abi::{DecodedFn, ProgramPlan};
use arm64::PhysReg;
use ir::ops::Cast;
use ir::{IrBuilder, IrType, Val};
use isa::Insn;
use isa::branch::Branch;
use patch::Arm64Layout;
use std::collections::BTreeMap;

const NAMES: [&str; 3] = ["setjmp", "_setjmp", "sigsetjmp"];

pub(crate) fn is_set_jump(name: &str) -> bool {
    NAMES.contains(&name)
}

/// Variables on the stack have to keep the values that they get after `setjmp`.
pub(crate) fn keep_frames(
    program: &mut ProgramPlan,
    decoded: &BTreeMap<u64, DecodedFn>,
    natives: &BTreeMap<u64, (String, Arm64Layout)>,
) {
    let calls_it = |f: &DecodedFn| {
        f.insns.iter().any(|(_, insn)| match insn {
            Insn::Branch(Branch::Call { target }) => {
                natives.get(target).is_some_and(|(name, _)| is_set_jump(name))
            }
            _ => false,
        })
    };
    for (start, _) in decoded.iter().filter(|(_, f)| calls_it(f)) {
        if let Some(plan) = program.funcs.get_mut(start) {
            plan.private_frame = false;
        }
    }
}

pub(crate) fn emit_declarations(ir: &mut IrBuilder) {
    for name in NAMES {
        let function = external_symbol(name);
        ir.raw_line(&format!("declare i32 {function}(ptr, i32) returns_twice"));
    }
}

/// The functions without a second argument ignore it.
pub(crate) fn emit_call(ir: &mut IrBuilder, name: &str, layout: &Arm64Layout) {
    let buffer = ir.load_slot(PhysReg::Gp(0));
    let buffer = ir.int_to_ptr(buffer);
    let mask = PhysReg::Gp(1);
    let mask = if layout.arg_regs.contains(mask) { ir.load_slot(mask) } else { Val::Zero };
    let function = external_symbol(name);
    let mask = ir.cast(Cast::Trunc, IrType::I64, mask, IrType::I32);
    // The registers in memory are the ones that `longjmp` returns to.
    ir.store_registers();
    ir.forget_registers();
    let result =
        ir.emit_val(format_args!("call i32 {function}(ptr {buffer}, i32 {mask}) returns_twice"));
    let result = ir.cast(Cast::Zext, IrType::I32, result, IrType::I64);
    ir.store_slot(PhysReg::Gp(0), result);
}
