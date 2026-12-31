use crate::data::pointed_functions;
use abi::{DecodedFn, Outside, ProgramPlan};
use ir::LiftError;
use macho::Image;
use std::collections::{BTreeMap, BTreeSet};

pub struct ModulePlan {
    pub program: ProgramPlan,
    pub function_pointers: BTreeSet<u64>,
    pub pointed: BTreeSet<u64>,
    pub unknown_selectors: BTreeSet<String>,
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
            decoded.values_mut().for_each(abi::split_select_chains);
            let program = abi::plan_program(decoded, outside, &pointed).map_err(plan_error)?;
            return Ok(ModulePlan { program, function_pointers, pointed, unknown_selectors });
        }
        let (_, pointed) = find_pointers(image, decoded);
        abi::inline_functions(decoded, &outlined).map_err(plan_error)?;
        decoded.retain(|start, _| !outlined.contains(start) || pointed.contains(start));
    }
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
