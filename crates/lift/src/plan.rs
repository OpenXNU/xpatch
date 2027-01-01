use crate::data::pointed_functions;
use abi::{DecodedFn, Outside, ProgramPlan};
use ir::LiftError;
use macho::Image;
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

pub struct ModulePlan {
    pub program: ProgramPlan,
    pub function_pointers: BTreeSet<u64>,
    pub pointed: BTreeSet<u64>,
    pub unknown_selectors: BTreeSet<String>,
    /// Functions that were replaced with a trap, and why.
    pub trapped: Vec<String>,
}

/// Finds out how each function uses registers and the stack. Code that clang moved to a function
/// of its own is put back first, because it does not follow any calling convention.
pub fn plan_module(
    image: &Image,
    decoded: &mut BTreeMap<u64, DecodedFn>,
    outside: &Outside<'_>,
    untyped_exports: &BTreeSet<u64>,
) -> Result<ModulePlan, LiftError> {
    let is_entry = |start| {
        outside.entries.contains_key(&start)
            || untyped_exports.contains(&start)
            || outside.swift.async_functions.contains(&start)
    };
    let mut done = BTreeSet::new();
    loop {
        abi::find_code_refs(image, decoded);
        let mut outlined = abi::find_outlined(decoded, outside.convention, is_entry);
        outlined.retain(|start| done.insert(*start));
        if outlined.is_empty() {
            let unknown_selectors = abi::resolve_messages(image, decoded);
            abi::find_code_refs(image, decoded);
            let (function_pointers, mut pointed) = find_pointers(image, decoded);
            pointed.extend(untyped_exports);
            decoded.par_iter_mut().for_each(|(_, f)| abi::split_select_chains(f));
            let (program, trapped) = plan_or_trap(decoded, outside, &pointed);
            return Ok(ModulePlan {
                program,
                function_pointers,
                pointed,
                unknown_selectors,
                trapped,
            });
        }
        let (_, pointed) = find_pointers(image, decoded);
        abi::inline_functions(decoded, &outlined).map_err(plan_error)?;
        decoded.retain(|start, _| !outlined.contains(start) || pointed.contains(start));
    }
}

/// A function that cannot be understood becomes a trap.
fn plan_or_trap(
    decoded: &mut BTreeMap<u64, DecodedFn>,
    outside: &Outside<'_>,
    pointed: &BTreeSet<u64>,
) -> (ProgramPlan, Vec<String>) {
    let mut trapped = Vec::new();
    loop {
        let planned = abi::plan_program(decoded, outside, pointed).and_then(check_registers);
        let errors = match planned {
            Ok(program) => return (program, trapped),
            Err(errors) => errors,
        };
        for (start, error) in errors {
            decoded.insert(start, DecodedFn::trap(start));
            trapped.push(format!("function {start:#x}, {error}"));
        }
    }
}

fn check_registers(program: ProgramPlan) -> Result<ProgramPlan, BTreeMap<u64, abi::PlanError>> {
    let wrong = program.funcs.iter().filter(|(_, plan)| !plan.unexpected_regs.is_empty());
    let errors: BTreeMap<_, _> = wrong
        .map(|(&start, plan)| {
            let reason = format!(
                "function passes values in registers that C functions do not use for that: {}",
                plan.unexpected_regs
            );
            (start, abi::PlanError::new(start, reason))
        })
        .collect();
    if errors.is_empty() { Ok(program) } else { Err(errors) }
}

fn find_pointers(
    image: &Image,
    decoded: &BTreeMap<u64, DecodedFn>,
) -> (BTreeSet<u64>, BTreeSet<u64>) {
    let in_code: BTreeSet<u64> = decoded
        .values()
        .flat_map(|f| f.symbol_addresses.values())
        .filter(|p| !p.is_loaded)
        .map(|p| p.target)
        .collect();
    let mut pointed: BTreeSet<u64> = pointed_functions(image).collect();
    pointed.extend(in_code.iter().filter(|&&addr| image.is_function(addr)));
    (in_code, pointed)
}

fn plan_error(e: abi::PlanError) -> LiftError {
    LiftError::new(e.addr, e.reason)
}
