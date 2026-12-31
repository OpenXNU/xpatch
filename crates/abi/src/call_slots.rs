use crate::async_args::AsyncArgs;
use crate::function::DecodedFn;
use crate::liveness::FnPlan;
use crate::stack_args::StackSlots;
use isa::Insn;
use isa::branch::Branch;
use std::collections::BTreeMap;

/// Compilers can store two constant arguments with one instruction, which then look like one. The
/// name of the function or another call of it can show that there are two.
pub(crate) fn set_stack_slots(
    funcs: &BTreeMap<u64, DecodedFn>,
    plans: &mut BTreeMap<u64, FnPlan>,
    untyped: &BTreeMap<u64, String>,
    known: &BTreeMap<u64, AsyncArgs>,
) {
    let mut shared: BTreeMap<&str, StackSlots> = BTreeMap::new();
    for (start, plan) in &*plans {
        for (addr, name) in calls(&funcs[start], untyped) {
            if let Some(slots) = plan.call_slots.get(&addr) {
                shared.entry(name).or_default().add_starts(slots);
            }
        }
    }
    for (addr, args) in known {
        if let Some(name) = untyped.get(addr) {
            shared.insert(name, args.slots.clone());
        }
        if let Some(plan) = plans.get_mut(addr) {
            plan.arg_slots = args.slots.clone();
            plan.arg_slots.truncate(plan.caller_arg_bytes);
        }
    }
    shared.retain(|_, slots| slots.is_packed());
    for (start, plan) in plans {
        for (addr, name) in calls(&funcs[start], untyped) {
            if let Some(slots) = shared.get(name) {
                plan.call_slots.insert(addr, slots.clone());
            }
        }
    }
}

fn calls<'a>(
    f: &DecodedFn,
    untyped: &'a BTreeMap<u64, String>,
) -> impl Iterator<Item = (u64, &'a str)> {
    f.insns.iter().filter_map(|&(addr, insn)| match insn {
        Insn::Branch(Branch::Call { target }) => Some((addr, untyped.get(&target)?.as_str())),
        _ => None,
    })
}
