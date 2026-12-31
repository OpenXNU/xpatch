//! The memory of a function for its registers and stack.
use crate::func::param_name;
use crate::{async_functions, pointer_calls, swift_calls};
use abi::{Convention, FnPlan, STACK_ALIGN};
use arm64::{PhysReg, SpReg};
use ir::{Flag, IrBuilder, Val};
use strum::IntoEnumIterator;

pub(crate) fn emit_slots(ir: &mut IrBuilder, plan: &FnPlan, convention: Convention) {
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
    for reg in plan.links.iter() {
        let link = if reg == PhysReg::from(SpReg::FP) {
            ir.emit_val(format_args!("call ptr @llvm.frameaddress.p0(i32 1)"))
        } else {
            ir.emit_val(format_args!("call ptr @llvm.returnaddress(i32 0)"))
        };
        let link = ir.ptr_to_int(link);
        ir.store_slot(reg, link);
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
