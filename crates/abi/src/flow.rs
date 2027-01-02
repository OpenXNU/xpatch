use crate::function::DecodedFn;
use crate::liveness::{FnInfo, Outside, SWIFT_ERROR};
use arm64::RegSet;
use isa::{BranchKind, Effects};
use std::collections::BTreeSet;
use std::mem;

/// The code of a function as `solve` needs it. The last step comes first, because the registers are
/// followed backwards.
pub(crate) struct Flow {
    pub steps: Vec<Step>,
}

/// An instruction, or several that run one after the other.
pub(crate) struct Step {
    pub input: Input,
    pub output: Output,
    /// The steps that can run after this one.
    pub next: Vec<usize>,
    pub landing_pad: Option<usize>,
}

/// How a step uses registers.
pub(crate) enum Input {
    Registers { reads: RegSet, writes: RegSet },
    Call(Callee),
    PointerCall { args: RegSet, clobbered: RegSet },
}

/// Where registers are used after a step.
pub(crate) enum Output {
    NextSteps,
    Caller,
    Jump(Callee),
    PointerJump { args: RegSet, keeps_error: bool },
}

#[derive(Clone, Copy)]
pub(crate) enum Callee {
    Native {
        args: RegSet,
        clobbered: RegSet,
    },
    /// The index of a function of the library.
    Own(usize),
    Unknown,
}

/// What is the same for all functions.
pub(crate) struct Library<'a> {
    pub starts: &'a [u64],
    pub outside: &'a Outside<'a>,
    pub noreturn: &'a BTreeSet<u64>,
}

impl Library<'_> {
    fn callee(&self, target: u64) -> Callee {
        if let Some(native) = self.outside.natives.get(&target) {
            return Callee::Native { args: native.arg_regs, clobbered: native.clobbered };
        }
        self.starts.binary_search(&target).map_or(Callee::Unknown, Callee::Own)
    }
}

impl Flow {
    pub fn new(f: &DecodedFn, info: &mut FnInfo, library: &Library<'_>) -> Self {
        let effects = mem::take(&mut info.effects);
        let count = f.insns.len();
        let mut steps: Vec<Step> =
            (0..count).map(|i| FlowBuilder { f, info, library }.step(i, effects[i])).collect();
        let mut is_target = vec![false; count];
        for (i, step) in steps.iter().enumerate() {
            let jumps = step.next.iter().filter(|&&next| next != i + 1);
            for &target in jumps.chain(&step.landing_pad) {
                is_target[target] = true;
            }
        }
        let (mut merged, mut position) = (Vec::<Step>::new(), vec![0; count]);
        while let Some(step) = steps.pop() {
            let i = steps.len();
            let after = merged.last_mut().filter(|_| !is_target[i + 1] && step.next == [i + 1]);
            if !after.is_some_and(|after| after.add_before(&step)) {
                merged.push(step);
            }
            position[i] = merged.len() - 1;
        }
        for step in &mut merged {
            step.next.iter_mut().chain(&mut step.landing_pad).for_each(|i| *i = position[*i]);
        }
        Self { steps: merged }
    }
}

impl Step {
    /// Returns false if the two cannot be one step.
    fn add_before(&mut self, before: &Self) -> bool {
        let (Input::Registers { reads, writes }, None) = (&mut self.input, self.landing_pad) else {
            return false;
        };
        let (
            Input::Registers { reads: first_reads, writes: first_writes },
            Output::NextSteps,
            None,
        ) = (&before.input, &before.output, before.landing_pad)
        else {
            return false;
        };
        *reads = *first_reads | (*reads - *first_writes);
        *writes |= *first_writes;
        true
    }
}

struct FlowBuilder<'a> {
    f: &'a DecodedFn,
    info: &'a FnInfo,
    library: &'a Library<'a>,
}

impl FlowBuilder<'_> {
    fn position(&self, addr: u64) -> Option<usize> {
        self.f.insns.binary_search_by_key(&addr, |&(addr, _)| addr).ok()
    }

    /// The steps are still instructions here.
    fn step(&self, i: usize, effects: Effects) -> Step {
        let addr = self.f.insns[i].0;
        let pad = self.f.landing_pads.get(&addr);
        let landing_pad = pad.and_then(|pad| self.position(pad.target));
        let mut next: Vec<usize> = self.f.next(i, effects.branch).into_iter().collect();
        let output = match effects.branch {
            BranchKind::Trap | BranchKind::CallIndirect { returns: false } => {
                next.clear();
                Output::NextSteps
            }
            BranchKind::Call(target) if self.library.noreturn.contains(&target) => {
                next.clear();
                Output::NextSteps
            }
            BranchKind::Fallthrough | BranchKind::Call(_) | BranchKind::CallIndirect { .. } => {
                Output::NextSteps
            }
            BranchKind::CondJump(target) => {
                next.extend(self.position(target));
                Output::NextSteps
            }
            BranchKind::Ret => Output::Caller,
            BranchKind::Jump(target) => match self.position(target) {
                Some(target) => {
                    next = vec![target];
                    Output::NextSteps
                }
                None => Output::Jump(self.library.callee(target)),
            },
            BranchKind::JumpIndirect => match self.f.jump_tables.get(&addr) {
                Some(targets) => {
                    next = targets.iter().filter_map(|&target| self.position(target)).collect();
                    Output::NextSteps
                }
                None => Output::PointerJump {
                    args: self.info.possible_args[i],
                    keeps_error: self.info.calls.keeps_error.contains(&addr),
                },
            },
        };
        Step { input: self.input(i, effects), output, next, landing_pad }
    }

    fn input(&self, i: usize, effects: Effects) -> Input {
        let clobbered = self.library.outside.convention.clobbered;
        match effects.branch {
            BranchKind::Call(target) => Input::Call(self.library.callee(target)),
            BranchKind::CallIndirect { .. } => {
                let keeps_error = self.info.calls.keeps_error.contains(&self.f.insns[i].0);
                let args = self.info.possible_args[i] | effects.trace.reads;
                let clobbered = if keeps_error { clobbered - SWIFT_ERROR } else { clobbered };
                Input::PointerCall { args, clobbered }
            }
            _ => {
                let saved_for_caller = effects.trace.sp.spilled & self.info.restored;
                let reads = effects.trace.reads - saved_for_caller - RegSet::SP;
                Input::Registers { reads, writes: effects.trace.writes | RegSet::SP }
            }
        }
    }
}
