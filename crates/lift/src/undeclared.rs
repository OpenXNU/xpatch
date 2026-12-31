use crate::data::pointed_functions;
use crate::func::ModuleCtx;
use abi::{DecodedFn, FnPlan};
use arm64::{PhysReg, RegSet};
use macho::Image;
use patch::Entry;
use std::collections::{BTreeMap, BTreeSet};

const RESULT_POINTER: PhysReg = PhysReg::Gp(8);

#[derive(Debug, Clone)]
pub struct Undeclared {
    pub start: u64,
    pub problem: Option<&'static str>,
    /// Nothing in the file takes its address, so only calls from other files matter.
    pub is_only_exported: bool,
}

pub fn find_undeclared(
    image: &Image,
    ctx: &ModuleCtx<'_>,
    decoded: &BTreeMap<u64, DecodedFn>,
    in_code: &BTreeSet<u64>,
    entries: &[Entry],
) -> Vec<Undeclared> {
    let used: BTreeSet<u64> = pointed_functions(image).chain(in_code.iter().copied()).collect();
    let functions = ctx.addresses.functions.iter().zip(entries);
    functions
        .filter(|(start, entry)| entry.c_symbol.is_none() && !image.initializers.contains(start))
        .map(|(&start, _)| {
            let problem = find_problem(&decoded[&start], &ctx.plan.funcs[&start]);
            // Swift passes structs in the same way on both architectures.
            let problem = problem.filter(|_| !image.has_swift());
            Undeclared { start, problem, is_only_exported: !used.contains(&start) }
        })
        .collect()
}

fn find_problem(f: &DecodedFn, plan: &FnPlan) -> Option<&'static str> {
    let reads = f.effects().iter().fold(RegSet::EMPTY, |all, e| all | e.trace.reads);
    // The others are only there because a caller could expect them as results.
    let args = plan.live_in & reads;
    let vectors = args.iter().filter(|reg| matches!(reg, PhysReg::Vec(_))).count();
    if args.contains(RESULT_POINTER) {
        Some("returns a struct")
    } else if plan.caller_arg_bytes > 0 {
        Some("has arguments on the stack")
    } else if vectors > 1 {
        Some("has several floating-point arguments, or a struct of them")
    } else {
        None
    }
}
