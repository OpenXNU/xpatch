//! Finds the registers that hold arguments and results, by following them through all functions.
use crate::flow::{Callee, Flow, Input, Library, Output};
use crate::function::DecodedFn;
use crate::liveness::{FnInfo, Outside, SWIFT_ERROR};
use arm64::RegSet;
use isa::Insn;
use isa::branch::Branch;
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

/// The frame pointer and return address of the caller.
const LINKS: RegSet = RegSet::gp(29..=30);

/// What is known about a function so far.
struct Registers {
    live_in: RegSet,
    live_out: RegSet,
    no_results: RegSet,
    undefined: RegSet,
    links: RegSet,
}

/// The functions whose registers have to be found again, because something changed that they use.
struct Waiting {
    functions: Vec<bool>,
    /// The functions that call or jump to each one.
    users: Vec<Vec<usize>>,
}

impl Waiting {
    fn all(funcs: &BTreeMap<u64, DecodedFn>, starts: &[u64]) -> Self {
        let mut users = vec![Vec::new(); starts.len()];
        for (user, f) in funcs.values().enumerate() {
            for (_, insn) in &f.insns {
                if let Insn::Branch(Branch::Call { target } | Branch::Uncond { target }) = insn
                    && let Ok(target) = starts.binary_search(target)
                {
                    users[target].push(user);
                }
            }
        }
        users.iter_mut().for_each(Vec::dedup);
        Self { functions: vec![true; starts.len()], users }
    }

    fn changed(&mut self, function: usize) {
        self.functions[function] = true;
        for &user in &self.users[function] {
            self.functions[user] = true;
        }
    }
}

pub(crate) fn iterate_liveness(
    funcs: &BTreeMap<u64, DecodedFn>,
    outside: &Outside<'_>,
    noreturn: &BTreeSet<u64>,
    info: &mut BTreeMap<u64, FnInfo>,
) {
    let starts: Vec<u64> = funcs.keys().copied().collect();
    let library = Library { starts: &starts, outside, noreturn };
    let flows: Vec<Flow> =
        info.par_iter_mut().map(|(start, own)| Flow::new(&funcs[start], own, &library)).collect();
    let registers = info.values().map(|own| Registers {
        live_in: own.live_in,
        live_out: own.live_out,
        no_results: own.no_results,
        undefined: own.undefined,
        links: own.links,
    });
    let mut solver = Solver {
        registers: registers.collect(),
        waiting: Waiting::all(funcs, &starts),
        clobbered: outside.convention.clobbered,
    };
    while solver.waiting.functions.contains(&true) {
        for (function, flow) in flows.iter().enumerate() {
            if !solver.waiting.functions[function] {
                continue;
            }
            solver.waiting.functions[function] = false;
            let live_in = solver.solve(function, flow);
            if solver.registers[function].live_in != live_in {
                solver.registers[function].live_in = live_in;
                solver.waiting.changed(function);
            }
        }
    }
    for (own, found) in info.values_mut().zip(solver.registers) {
        own.live_in = found.live_in;
        own.live_out = found.live_out;
        own.links = found.links;
    }
}

struct Solver {
    registers: Vec<Registers>,
    waiting: Waiting,
    clobbered: RegSet,
}

impl Solver {
    /// Returns the registers that the function needs from its caller.
    fn solve(&mut self, function: usize, flow: &Flow) -> RegSet {
        let count = flow.steps.len();
        let mut before = vec![RegSet::EMPTY; count];
        let mut after = vec![RegSet::EMPTY; count];
        let mut is_changed = true;
        while is_changed {
            is_changed = false;
            for (i, step) in flow.steps.iter().enumerate() {
                let out = match step.output {
                    Output::NextSteps => {
                        step.next.iter().fold(RegSet::EMPTY, |all, &next| all | before[next])
                    }
                    Output::Caller => self.registers[function].live_out,
                    Output::Jump(callee) => self.jump(function, callee),
                    Output::PointerJump { args, keeps_error: false } => args,
                    Output::PointerJump { args, keeps_error: true } => {
                        args | (self.registers[function].live_out & SWIFT_ERROR)
                    }
                };
                let mut needed = match step.input {
                    Input::Registers { reads, writes } => reads | (out - writes),
                    Input::Call(callee) => self.call(callee, out),
                    Input::PointerCall { args, clobbered } => args | (out - clobbered),
                };
                if let Some(landing_pad) = step.landing_pad {
                    needed |= before[landing_pad] - self.clobbered;
                }
                is_changed |= out != after[i] || needed != before[i];
                after[i] = out;
                before[i] = needed;
            }
        }
        let needed = before.last().copied().unwrap_or(RegSet::EMPTY);
        let own = &mut self.registers[function];
        own.links |= needed & LINKS;
        needed - own.undefined - LINKS
    }

    fn jump(&mut self, function: usize, callee: Callee) -> RegSet {
        let results = self.registers[function].live_out;
        match callee {
            Callee::Native { args, clobbered } => args | (results - clobbered),
            Callee::Own(callee) => self.call_own(callee, results, results),
            Callee::Unknown => RegSet::ALL,
        }
    }

    fn call(&mut self, callee: Callee, used_after: RegSet) -> RegSet {
        match callee {
            Callee::Native { args, clobbered } => args | (used_after - clobbered),
            Callee::Own(callee) => self.call_own(callee, used_after & self.clobbered, used_after),
            Callee::Unknown => RegSet::ALL,
        }
    }

    fn call_own(&mut self, callee: usize, results: RegSet, used_after: RegSet) -> RegSet {
        let wanted = results - self.registers[callee].no_results;
        if !wanted.is_subset(self.registers[callee].live_out) {
            self.registers[callee].live_out |= wanted;
            self.waiting.changed(callee);
        }
        self.registers[callee].live_in | (used_after - self.registers[callee].live_out)
    }
}
