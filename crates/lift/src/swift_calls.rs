//! Calls to Swift functions in other libraries. Swift uses the same order of registers on both
//! architectures, so the arguments are passed on without knowing their types.
use crate::ret_shape::{CONVENTION, RetShape, reg_type};
use abi::Convention;
use arm64::{PhysReg, RegSet};
use ir::IrBuilder;
use std::collections::BTreeMap;

const RESULT_POINTER: PhysReg = PhysReg::Gp(8);
const SELF: PhysReg = PhysReg::Gp(20);
const ERROR: PhysReg = PhysReg::Gp(21);
const ERROR_SLOT: &str = "%swift_error";

/// LLVM only allows an error in memory that is allocated at the start of a function.
pub fn emit_error_slot(ir: &mut IrBuilder) {
    ir.raw_line(&format!("  {ERROR_SLOT} = alloca swifterror ptr"));
}

/// What the calls of a module can return, apart from errors.
pub fn results(
    known: &BTreeMap<u64, RegSet>,
    convention: Convention,
) -> impl Iterator<Item = RegSet> {
    known.values().copied().chain([convention.results]).map(|results| results - RegSet::from(ERROR))
}

pub fn emit_call(ir: &mut IrBuilder, function: &str, args: RegSet, results: RegSet) {
    let mut values = Vec::new();
    for reg in args.iter().filter(|&reg| reg != ERROR || results.contains(ERROR)) {
        let value = ir.load_slot(reg);
        let value = match reg {
            RESULT_POINTER => format!("ptr sret(i8) {}", ir.int_to_ptr(value)),
            SELF => format!("ptr swiftself {}", ir.int_to_ptr(value)),
            ERROR => {
                let error = ir.int_to_ptr(value);
                ir.emit_void(format_args!("store ptr {error}, ptr {ERROR_SLOT}"));
                format!("ptr swifterror {ERROR_SLOT}")
            }
            _ => format!("{} {value}", reg_type(reg)),
        };
        // LLVM wants the result pointer first.
        values.insert(if reg == RESULT_POINTER { 0 } else { values.len() }, value);
    }
    let direct = RetShape::new(results - RegSet::from(ERROR));
    let ty = direct.llvm_type();
    let call = format!("{CONVENTION} {ty} {function}({})", values.join(", "));
    for (reg, value) in direct.emit_results(ir, &call) {
        ir.store_slot(reg, value);
    }
    if results.contains(ERROR) {
        let error = ir.emit_val(format_args!("load ptr, ptr {ERROR_SLOT}"));
        let error = ir.ptr_to_int(error);
        ir.store_slot(ERROR, error);
    }
}
