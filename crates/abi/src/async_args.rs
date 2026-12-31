//! Arguments that a function does not use, or only leaves in place for the next one, cannot be
//! seen in it. Its callers and the functions that it calls can tell.
use crate::function::DecodedFn;
use crate::liveness::FnPlan;
use crate::stack_args::StackSlots;
use arm64::{PhysReg, RegSet};
use macho::SwiftArgs;
use std::collections::BTreeMap;

/// On `x86_64` these are on the stack, and the called function removes them from there. A caller
/// that passes more arguments than the function expects would break the stack.
pub(crate) const STACK_ON_X86_64: RegSet = RegSet::gp(6..=7);
/// Longer chains of functions than this do not exist.
const MAX_ROUNDS: usize = 100;
const ARGS_IN_REGS: usize = 8;
const LAST_REG: PhysReg = PhysReg::Gp(7);
const REGS_ON_X86_64: usize = 6;
const WORD_BYTES: u32 = 8;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AsyncArgs {
    pub regs: RegSet,
    pub slots: StackSlots,
}

impl AsyncArgs {
    pub(crate) fn from_sizes(sizes: &[u32]) -> Self {
        let (in_regs, on_stack) = sizes.split_at(sizes.len().min(ARGS_IN_REGS));
        let regs = (0..in_regs.len() as u8).fold(RegSet::EMPTY, |mut regs, n| {
            regs.insert(PhysReg::Gp(n));
            regs
        });
        Self { regs, slots: StackSlots::from_sizes(on_stack) }
    }

    /// Chooses the arguments from the name of a function that agree with its code. There are none
    /// if several do, and x86_64 passes them differently.
    pub(crate) fn from_name(args: &SwiftArgs, plan: Option<&FnPlan>) -> Option<Self> {
        let agrees =
            |sizes: &&Vec<u32>| plan.is_none_or(|plan| Self::from_sizes(sizes).explain(plan));
        let mut possible = args.sizes.iter().filter(agrees);
        let first = possible.next()?;
        let is_same = |other: &Vec<u32>| {
            let all_in_regs = first.len().max(other.len()) < REGS_ON_X86_64 + 2;
            all_in_regs || first.get(REGS_ON_X86_64..) == other.get(REGS_ON_X86_64..)
        };
        possible.all(is_same).then(|| Self::from_sizes(first))
    }

    /// Returns false if there could be more arguments than those that were found.
    pub(crate) fn is_complete(&self, plan: &FnPlan, most: Option<usize>) -> bool {
        let slots = self.slots.iter().count();
        let found = if self.regs.contains(LAST_REG) { ARGS_IN_REGS + slots } else { 0 };
        let has_last_word = self
            .slots
            .iter()
            .last()
            .is_none_or(|(start, bytes)| start + bytes + WORD_BYTES > plan.caller_arg_bytes);
        let is_full = found >= ARGS_IN_REGS && has_last_word;
        is_full || most.is_some_and(|most| most < ARGS_IN_REGS || most <= found)
    }

    /// Returns false if the function uses other arguments than these.
    pub(crate) fn explain(&self, plan: &FnPlan) -> bool {
        let bytes = self.slots.aligned_bytes();
        match &plan.async_abi {
            // The function removes its arguments from the stack, so the exact size is known.
            Some(abi) => abi.args.on_stack().is_subset(self.regs) && plan.caller_arg_bytes == bytes,
            None => plan.caller_arg_bytes <= bytes,
        }
    }

    /// Replaces the arguments that can be on the stack.
    pub(crate) fn set(&mut self, known: &Self) -> bool {
        let old = self.clone();
        self.regs = (self.regs - STACK_ON_X86_64) | known.on_stack();
        self.slots = known.slots.clone();
        *self != old
    }

    fn on_stack(&self) -> RegSet {
        self.regs & STACK_ON_X86_64
    }

    /// Both have the same arguments, but the last ones are missing in `other`.
    fn extends(&self, other: &Self) -> bool {
        let uses_stack = !other.slots.is_empty() || !other.on_stack().is_empty();
        uses_stack
            && self.has_more(other)
            && self.slots.aligned_bytes() == other.slots.aligned_bytes()
    }

    fn has_more(&self, other: &Self) -> bool {
        other.on_stack().is_subset(self.regs) && self.slots.starts_with(&other.slots)
    }

    /// Returns true if this changed anything.
    fn add(&mut self, other: &Self) -> bool {
        let old = self.clone();
        self.regs |= other.on_stack();
        if other.slots.starts_with(&self.slots) {
            self.slots = other.slots.clone();
        }
        *self != old
    }
}

/// A jump to another async function.
#[derive(Debug, Clone)]
pub struct AsyncExit {
    /// Relative to the stack pointer at the start of the function.
    pub sp: i64,
    pub args: AsyncArgs,
    pub target: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct AsyncAbi {
    pub args: AsyncArgs,
    pub exits: BTreeMap<u64, AsyncExit>,
}

pub(crate) fn add_hidden_args(
    funcs: &BTreeMap<u64, DecodedFn>,
    plans: &mut BTreeMap<u64, FnPlan>,
    known: &BTreeMap<u64, AsyncArgs>,
) {
    let mut args: BTreeMap<u64, AsyncArgs> = plans
        .iter()
        .filter_map(|(&start, plan)| Some((start, plan.async_abi.as_ref()?.args.clone())))
        .collect();
    for (start, known) in known {
        if let Some(args) = args.get_mut(start) {
            args.set(known);
        }
    }
    for _ in 0..MAX_ROUNDS {
        let mut changed = false;
        for (&start, plan) in &mut *plans {
            if let Some(abi) = &mut plan.async_abi {
                for exit in abi.exits.values_mut() {
                    changed |= compare(start, exit, &funcs[&start], &mut args, known);
                }
            }
        }
        if !changed {
            break;
        }
    }
    for (start, args) in args {
        if let Some(plan) = plans.get_mut(&start)
            && let Some(abi) = &mut plan.async_abi
        {
            plan.caller_arg_bytes = plan.caller_arg_bytes.max(args.slots.aligned_bytes());
            abi.args = args;
        }
    }
}

fn compare(
    start: u64,
    exit: &mut AsyncExit,
    f: &DecodedFn,
    args: &mut BTreeMap<u64, AsyncArgs>,
    known: &BTreeMap<u64, AsyncArgs>,
) -> bool {
    let mut changed = false;
    let targets =
        exit.target.map_or_else(|| f.async_callees.iter().copied().collect(), |t| vec![t]);
    for target in targets {
        if let Some(known) = known.get(&target) {
            if exit.target.is_some() {
                changed |= exit.args.set(known);
            }
            continue;
        }
        let Some(callee) = args.get_mut(&target) else {
            continue;
        };
        // The arguments of this function are still where they were.
        let leaves_args = exit.sp == 0 && exit.args.slots.is_empty() && !callee.slots.is_empty();
        if exit.args.extends(callee) {
            changed |= callee.add(&exit.args);
        } else if exit.target.is_some()
            || (leaves_args && STACK_ON_X86_64.is_subset(exit.args.regs))
        {
            changed |= exit.args.add(callee);
        }
    }
    if exit.target.is_some_and(|target| known.contains_key(&target)) {
        return changed;
    }
    let Some(own) = args.get_mut(&start) else {
        return changed;
    };
    if !known.contains_key(&start) {
        changed |= own.slots.add_moved(&exit.args.slots, exit.sp);
    }
    let bytes = i64::from(own.slots.aligned_bytes()) - exit.sp;
    if let Ok(bytes) = u32::try_from(bytes) {
        let slots = core::mem::take(&mut exit.args.slots);
        let old = slots.clone();
        let mut passed = StackSlots::default();
        passed.add_moved(&own.slots, -exit.sp);
        let slots = slots.fit(bytes);
        let is_same = passed.starts_with(&slots) && passed.aligned_bytes() == slots.aligned_bytes();
        exit.args.slots = if is_same { passed } else { slots };
        changed |= exit.args.slots != old;
    }
    changed
}
