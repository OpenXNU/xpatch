//! Calls to Swift functions in other libraries whose arguments and results are all in registers.
use crate::function::DecodedFn;
use crate::liveness::{Outside, SWIFT_ERROR};
use crate::stack_args::StackSlots;
use arm64::{PhysReg, RegSet};
use isa::Insn;
use isa::branch::Branch;
use std::collections::{BTreeMap, BTreeSet};

const RESULT_POINTER: PhysReg = PhysReg::Gp(8);

/// The registers that can hold arguments of calls to unknown functions, by the address of the call.
#[derive(Debug, Clone, Default)]
pub(crate) struct Calls {
    pub direct: BTreeMap<u64, RegSet>,
    /// Those of the direct calls that do not change the error.
    pub keeps_error: BTreeSet<u64>,
    /// Calls through pointers, and to functions about which nothing is known.
    pub pointers: BTreeMap<u64, RegSet>,
}

/// Removes everything from `possible_args` that a known function does not use.
pub(crate) fn find_calls(
    f: &DecodedFn,
    outside: &Outside<'_>,
    call_slots: &BTreeMap<u64, StackSlots>,
    possible_args: &mut [RegSet],
) -> Calls {
    let mut calls = Calls::default();
    for (&(addr, insn), possible) in f.insns.iter().zip(possible_args) {
        let target = match insn {
            Insn::Branch(Branch::Call { target } | Branch::Uncond { target }) => target,
            Insn::Branch(Branch::CallReg { .. } | Branch::JumpReg { .. }) => {
                calls.pointers.insert(addr, *possible);
                continue;
            }
            _ => continue,
        };
        if outside.untyped.contains_key(&target) {
            find_known(addr, target, outside, call_slots, possible, &mut calls);
        }
    }
    calls
}

fn find_known(
    addr: u64,
    target: u64,
    outside: &Outside<'_>,
    call_slots: &BTreeMap<u64, StackSlots>,
    possible: &mut RegSet,
    calls: &mut Calls,
) {
    if let Some(&most) = outside.swift.stub_args.get(&target) {
        let results = outside.swift.results.get(&target);
        // The result is either in memory or in registers.
        let has_direct_result = results.is_some_and(|&regs| !(regs - SWIFT_ERROR).is_empty());
        let result_pointer = RegSet::from(RESULT_POINTER);
        *possible = *possible & (if has_direct_result { most - result_pointer } else { most });
        let has_unknown_result = results.is_none() && possible.contains(RESULT_POINTER);
        let uses_stack = call_slots.get(&addr).is_some_and(|slots| !slots.is_empty());
        if !uses_stack && !has_unknown_result {
            calls.direct.insert(addr, *possible);
            if results.is_some_and(|&regs| (regs & SWIFT_ERROR).is_empty()) {
                calls.keeps_error.insert(addr);
            }
            return;
        }
    }
    calls.pointers.insert(addr, *possible);
}
