use crate::async_args::{AsyncAbi, AsyncArgs, AsyncExit, STACK_ON_X86_64, add_hidden_args};
use crate::async_functions::find_async_functions;
use crate::call_slots::set_stack_slots;
use crate::direct_calls::{Calls, find_calls};
use crate::frame::{self, PlanError};
use crate::function::DecodedFn;
use crate::indirect::possible_args;
use crate::noreturn::find_noreturn;
use crate::register_use::find_users;
use crate::registers::summarize_registers;
use crate::solve::iterate_liveness;
use crate::stack_args::StackSlots;
use arm64::RegSet;
use isa::branch::Branch;
use isa::{BranchKind, Effects, Insn};
use macho::SwiftArgs;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const CALLEE_SAVED: RegSet = RegSet::gp(19..=30).union(RegSet::vec(8..=15));
/// Everything a call may overwrite. x18 belongs to the platform.
pub(crate) const CLOBBERED: RegSet =
    RegSet::gp(0..=18).union(RegSet::vec(0..=7)).union(RegSet::vec(16..=31));
/// x0-x7 are arguments and x8 points to a large result.
const MAX_DIRECT_IN: RegSet = RegSet::gp(0..=8).union(RegSet::vec(0..=7));
/// It can look like a result, because it may hold an argument of the next unknown call.
const RESULT_POINTER: RegSet = RegSet::gp(8..=8);
const ONLY_ARGS: RegSet = RegSet::vec(4..=7);
const MAX_DIRECT_OUT: RegSet = RegSet::gp(0..=7).union(RegSet::vec(0..=3));

/// Swift passes `self` in x20, the error in x21 and the context of an async function in x22.
const SWIFT_SPECIAL: RegSet = RegSet::gp(20..=22);
pub(crate) const SWIFT_ERROR: RegSet = RegSet::gp(21..=21);

/// Registers of calls to functions whose types are not known.
/// Functions of libc++ with this in their name only throw an exception.
const THROW: &str = "__throw_";

#[derive(Debug, Clone, Copy)]
pub struct Convention {
    pub args: RegSet,
    pub results: RegSet,
    pub clobbered: RegSet,
    /// Registers that hold arguments although other functions have to save them. The code that
    /// saves them is translated like all other code.
    pub(crate) special: RegSet,
    /// Small arguments can follow each other on the stack, without a declaration that says so.
    pub has_packed_stack: bool,
}

impl Convention {
    pub const C: Self = Self {
        args: MAX_DIRECT_IN,
        results: RegSet::gp(0..=1).union(RegSet::vec(0..=3)),
        clobbered: CLOBBERED,
        special: RegSet::EMPTY,
        has_packed_stack: false,
    };
    pub const SWIFT: Self = Self {
        args: MAX_DIRECT_IN.union(SWIFT_SPECIAL),
        results: RegSet::gp(0..=3).union(RegSet::vec(0..=3)).union(SWIFT_ERROR),
        clobbered: CLOBBERED.union(SWIFT_ERROR),
        special: SWIFT_SPECIAL,
        has_packed_stack: true,
    };
}

/// What the plan needs to know about code outside of the library.
#[derive(Clone, Copy)]
pub struct Outside<'a> {
    pub entries: &'a BTreeMap<u64, EntryAbi>,
    pub natives: &'a BTreeMap<u64, NativeCallRegs>,
    /// Functions that are called like an unknown pointer.
    pub untyped: &'a BTreeMap<u64, String>,
    pub convention: Convention,
    pub swift: &'a SwiftFunctions,
}

/// What names and metadata tell about Swift functions and the stubs of other libraries.
#[derive(Debug, Clone, Default)]
pub struct SwiftFunctions {
    pub async_functions: BTreeSet<u64>,
    pub async_stubs: BTreeSet<u64>,
    pub args: BTreeMap<u64, SwiftArgs>,
    pub results: BTreeMap<u64, RegSet>,
    /// The registers that can hold arguments of functions in other libraries.
    pub stub_args: BTreeMap<u64, RegSet>,
}

#[derive(Debug, Clone, Copy)]
pub struct EntryAbi {
    pub ret_regs: RegSet,
    pub stack_bytes: u32,
    pub optional_args: Option<u32>,
}

#[derive(Debug, Clone, Copy)]
pub struct NativeCallRegs {
    pub arg_regs: RegSet,
    pub ret_regs: RegSet,
    pub clobbered: RegSet,
    pub stack_bytes: u32,
    pub noreturn: bool,
}

#[derive(Debug, Clone)]
pub struct FnPlan {
    pub live_in: RegSet,
    pub live_out: RegSet,
    pub used_regs: RegSet,
    /// Arguments or results in registers that the calling convention does not use for them.
    /// The ones that a call may overwrite are fine: calls inside the library can use them, and
    /// compilers sometimes copy a value that was never set.
    pub unexpected_regs: RegSet,
    pub frame_size: u32,
    pub caller_arg_bytes: u32,
    pub private_frame: bool,
    pub dynamic_stack: bool,
    /// The registers with the frame pointer and return address of the caller, if they are read.
    pub links: RegSet,
    pub base_accesses: BTreeSet<u64>,
    pub indexed_accesses: BTreeSet<u64>,
    pub arg_addresses: BTreeMap<u64, i64>,
    pub arg_slots: StackSlots,
    pub call_slots: BTreeMap<u64, StackSlots>,
    pub async_abi: Option<AsyncAbi>,
    /// The arguments of calls to other Swift libraries that do not need the `cpu` struct.
    pub direct_calls: BTreeMap<u64, RegSet>,
    /// The registers that can hold arguments of the calls through pointers.
    pub pointer_calls: BTreeMap<u64, RegSet>,
}

#[derive(Debug, Clone)]
pub struct ProgramPlan {
    pub funcs: BTreeMap<u64, FnPlan>,
    pub noreturn: BTreeSet<u64>,
    /// Async functions that could have more arguments than those that were found.
    pub unknown_args: Vec<u64>,
}

pub(crate) struct FnInfo {
    pub effects: Vec<Effects>,
    pub possible_args: Vec<RegSet>,
    pub used: RegSet,
    pub restored: RegSet,
    pub undefined: RegSet,
    pub no_results: RegSet,
    pub live_in: RegSet,
    pub live_out: RegSet,
    pub frame_size: u32,
    pub caller_arg_bytes: u32,
    pub private_frame: bool,
    pub dynamic_stack: bool,
    /// The registers with the frame pointer and return address of the caller, if they are read.
    pub links: RegSet,
    pub base_accesses: BTreeSet<u64>,
    pub indexed_accesses: BTreeSet<u64>,
    pub arg_addresses: BTreeMap<u64, i64>,
    pub arg_slots: StackSlots,
    pub call_slots: BTreeMap<u64, StackSlots>,
    pub async_exits: Option<BTreeMap<u64, i64>>,
    pub calls: Calls,
}

impl FnInfo {
    fn async_abi(&self, f: &DecodedFn, on_stack: RegSet) -> Option<AsyncAbi> {
        let exits = self.async_exits.as_ref()?.iter().map(|(&addr, &sp)| {
            let i = f.insns.binary_search_by_key(&addr, |&(addr, _)| addr);
            let regs = i.map_or(RegSet::EMPTY, |i| self.possible_args[i]);
            let slots = self.call_slots.get(&addr).cloned().unwrap_or_default();
            let target = i.ok().and_then(|i| match f.insns[i].1 {
                Insn::Branch(Branch::Uncond { target }) => Some(target),
                _ => None,
            });
            (addr, AsyncExit { sp, args: AsyncArgs { regs, slots }, target })
        });
        let regs = (self.live_in - STACK_ON_X86_64) | on_stack;
        let args = AsyncArgs { regs, slots: self.arg_slots.clone() };
        Some(AsyncAbi { args, exits: exits.collect() })
    }

    fn into_plan(self, convention: Convention) -> FnPlan {
        let live_in = self.live_in - RegSet::SP;
        let live_out = self.live_out - RegSet::SP;
        let mut used_regs = self.used | live_in | live_out;
        if self.frame_size > 0 || self.caller_arg_bytes > 0 || self.dynamic_stack {
            used_regs |= RegSet::SP;
        }
        let unexpected = (live_in - convention.args)
            | (live_out - MAX_DIRECT_OUT - convention.results - RESULT_POINTER);
        FnPlan {
            live_in,
            live_out,
            used_regs,
            unexpected_regs: unexpected - convention.clobbered,
            frame_size: self.frame_size,
            caller_arg_bytes: self.caller_arg_bytes,
            private_frame: self.private_frame,
            dynamic_stack: self.dynamic_stack,
            links: self.links,
            base_accesses: self.base_accesses,
            indexed_accesses: self.indexed_accesses,
            arg_addresses: self.arg_addresses,
            arg_slots: self.arg_slots,
            call_slots: self.call_slots,
            async_abi: None,
            direct_calls: self.calls.direct,
            pointer_calls: self.calls.pointers,
        }
    }
}

pub fn plan_program(
    funcs: &BTreeMap<u64, DecodedFn>,
    outside: &Outside<'_>,
    pointed: &BTreeSet<u64>,
) -> Result<ProgramPlan, PlanError> {
    let Outside { natives: native_targets, untyped, convention, .. } = *outside;
    let effects = find_effects(funcs, untyped);
    let natives = native_targets.iter().filter(|(_, n)| n.noreturn).map(|(&addr, _)| addr);
    let noreturn = find_noreturn(funcs, &effects, natives.collect());
    let async_functions = find_async_functions(
        funcs,
        &effects,
        &outside.swift.async_functions,
        &outside.swift.async_stubs,
    );
    let users = if async_functions.is_empty() {
        BTreeMap::new()
    } else {
        find_users(funcs, &effects, STACK_ON_X86_64)
    };
    let mut info = collect_fn_info(funcs, effects, outside, &noreturn, &async_functions)?;
    for start in pointed.difference(&async_functions) {
        if let Some(fi) = info.get_mut(start) {
            fi.live_out |= outside.swift.results.get(start).copied().unwrap_or(convention.results);
            fi.no_results |= ONLY_ARGS;
        }
    }
    propagate_caller_arg_bytes(funcs, &mut info);
    iterate_liveness(funcs, outside, &noreturn, &mut info);

    let mut out: BTreeMap<u64, FnPlan> = info
        .into_iter()
        .map(|(start, fi)| {
            let on_stack = users.get(&start).copied().unwrap_or_default();
            let async_abi = fi.async_abi(&funcs[&start], on_stack);
            (start, FnPlan { async_abi, ..fi.into_plan(convention) })
        })
        .collect();
    let known = outside.swift.args.iter();
    let known =
        known.filter_map(|(at, args)| Some((*at, AsyncArgs::from_name(args, out.get(at))?)));
    let (at_least, known): (BTreeMap<_, _>, BTreeMap<_, _>) =
        known.partition(|(at, _)| outside.swift.args[at].can_have_more);
    for (start, args) in &at_least {
        if let Some(abi) = out.get_mut(start).and_then(|plan| plan.async_abi.as_mut()) {
            abi.args.set(args);
        }
    }
    add_hidden_args(funcs, &mut out, &known);
    set_stack_slots(funcs, &mut out, untyped, &known);
    let unknown_args = find_unknown_args(outside, &out, &known);
    Ok(ProgramPlan { funcs: out, noreturn, unknown_args })
}

fn find_unknown_args(
    outside: &Outside<'_>,
    plans: &BTreeMap<u64, FnPlan>,
    known: &BTreeMap<u64, AsyncArgs>,
) -> Vec<u64> {
    let unknown_args = outside.swift.args.iter().filter(|(start, args)| {
        let is_known = known.contains_key(start) || args.can_have_more;
        let plan = plans.get(start).filter(|_| !is_known);
        let abi = plan.and_then(|plan| Some((plan, plan.async_abi.as_ref()?)));
        abi.is_some_and(|(plan, abi)| !abi.args.is_complete(plan, args.most))
    });
    unknown_args.map(|(&start, _)| start).collect()
}

/// Nothing is known about the arguments and results of these calls.
fn find_effects(
    funcs: &BTreeMap<u64, DecodedFn>,
    untyped: &BTreeMap<u64, String>,
) -> BTreeMap<u64, Vec<Effects>> {
    let mut all: BTreeMap<u64, Vec<Effects>> =
        funcs.iter().map(|(&start, f)| (start, f.effects())).collect();
    let is_untyped = |target: &u64| untyped.contains_key(target);
    let mut noreturn: BTreeSet<u64> =
        untyped.iter().filter(|(_, name)| name.contains(THROW)).map(|(&addr, _)| addr).collect();
    // The compiler only ends a function with a call if it does not return.
    for (f, effects) in funcs.values().zip(all.values()) {
        noreturn.extend(effects.iter().enumerate().filter_map(|(i, e)| match e.branch {
            BranchKind::Call(target) if f.next(i, e.branch).is_none() => Some(target),
            _ => None,
        }));
    }
    for (f, effects) in funcs.values().zip(all.values_mut()) {
        for (i, e) in effects.iter_mut().enumerate() {
            let is_last = f.next(i, e.branch).is_none();
            e.branch = match e.branch {
                BranchKind::Call(target) if is_untyped(&target) => {
                    BranchKind::CallIndirect { returns: !noreturn.contains(&target) }
                }
                BranchKind::CallIndirect { .. } => BranchKind::CallIndirect { returns: !is_last },
                BranchKind::Jump(target) if is_untyped(&target) => BranchKind::JumpIndirect,
                branch => branch,
            };
        }
    }
    all
}

fn collect_fn_info(
    funcs: &BTreeMap<u64, DecodedFn>,
    mut all_effects: BTreeMap<u64, Vec<Effects>>,
    outside: &Outside<'_>,
    noreturn: &BTreeSet<u64>,
    async_functions: &BTreeSet<u64>,
) -> Result<BTreeMap<u64, FnInfo>, PlanError> {
    let Outside { entries: entry_abis, natives: native_targets, convention, .. } = *outside;
    let mut map = BTreeMap::new();
    for (&start, f) in funcs {
        let effects = all_effects.remove(&start).unwrap_or_default();
        let entry = entry_abis.get(&start).copied();
        let is_async = async_functions.contains(&start);
        let at_start = if is_async { convention.args - STACK_ON_X86_64 } else { convention.args };
        let frame = frame::analyze_frame(f, &effects, entry, noreturn, is_async)?;
        let regs = summarize_registers(f, &effects, outside, noreturn);
        let mut caller_arg_bytes = frame.caller_arg_bytes.max(entry.map_or(0, |e| e.stack_bytes));
        for &e in &effects {
            if let BranchKind::Jump(t) = e.branch
                && let Some(nat) = native_targets.get(&t)
            {
                caller_arg_bytes = caller_arg_bytes.max(nat.stack_bytes);
            }
        }

        let mut possible_args = possible_args(f, &effects, convention, at_start);
        let calls = find_calls(f, outside, &frame.call_slots, &mut possible_args);
        map.insert(
            start,
            FnInfo {
                possible_args,
                calls,
                effects,
                used: regs.used,
                restored: regs.restored,
                undefined: regs.undefined,
                no_results: regs.preserved | entry.map_or(RegSet::EMPTY, |_| ONLY_ARGS),
                live_in: RegSet::EMPTY,
                live_out: entry.map_or(RegSet::EMPTY, |e| e.ret_regs),
                frame_size: frame.frame_size,
                caller_arg_bytes,
                private_frame: frame.private,
                dynamic_stack: frame.dynamic,
                links: RegSet::EMPTY,
                base_accesses: frame.base_accesses,
                indexed_accesses: frame.indexed_accesses,
                arg_addresses: frame.arg_addresses,
                arg_slots: frame.arg_slots,
                call_slots: frame.call_slots,
                async_exits: is_async.then_some(frame.exits),
            },
        );
    }
    Ok(map)
}

fn propagate_caller_arg_bytes(funcs: &BTreeMap<u64, DecodedFn>, info: &mut BTreeMap<u64, FnInfo>) {
    // Longer chains of jumps contain a cycle.
    for _ in 0..=funcs.len() {
        let mut changed = false;
        for (&start, f) in funcs {
            let need = needed_arg_bytes(start, f, info);
            if let Some(fi) = info.get_mut(&start).filter(|fi| need > fi.caller_arg_bytes) {
                fi.caller_arg_bytes = need;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
}

fn needed_arg_bytes(start: u64, f: &DecodedFn, info: &BTreeMap<u64, FnInfo>) -> u32 {
    let own = &info[&start];
    let jumps = f.insns.iter().zip(&own.effects).filter_map(|(&(addr, _), e)| match e.branch {
        BranchKind::Jump(target) if target != start => Some((addr, info.get(&target)?)),
        _ => None,
    });
    let needed = jumps.map(|(addr, callee)| {
        // An async function has removed its own arguments before it jumps, or uses their place.
        let sp = own.async_exits.as_ref().and_then(|exits| exits.get(&addr));
        let bytes = i64::from(callee.caller_arg_bytes) + sp.copied().unwrap_or(0);
        u32::try_from(bytes).unwrap_or(0)
    });
    needed.fold(own.caller_arg_bytes, u32::max)
}
