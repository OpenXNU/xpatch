use crate::function::{DecodedFn, Message, SymbolAddress, falls_through, thread_var_effects};
use crate::jump_table::Table;
use crate::known_values::{Known, SELECTOR, State, evaluate, get, limit, merge, step};
use arm64::Cond;
use isa::add_sub::AddSub;
use isa::branch::Branch;
use isa::{BranchKind, Effects, Insn};
use macho::{Fixup, Image, Send};
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

const NOTHING: Insn = Insn::Branch(Branch::Nop);

pub fn find_code_refs(image: &Image, funcs: &mut BTreeMap<u64, DecodedFn>) {
    let mut changed: Vec<_> = funcs.values_mut().filter(|f| has_to_be_searched(f)).collect();
    let clear_refs = |f: &mut &mut DecodedFn| {
        f.jump_tables.clear();
        f.symbol_addresses.clear();
        f.thread_vars.clear();
        f.messages.clear();
        let of_function = f.effects();
        let in_function = referenced_addresses(image, f, &of_function);
        let records = &image.swift.async_records;
        f.async_callees =
            in_function.iter().filter_map(|addr| records.get(addr).copied()).collect();
        f.built_addresses = Some(in_function);
        of_function
    };
    let effects: Vec<_> = changed.par_iter_mut().map(clear_refs).collect();
    let changed: BTreeMap<u64, Vec<Effects>> =
        changed.iter().map(|f| f.start).zip(effects).collect();
    let addresses = funcs.values().filter_map(|f| f.built_addresses.as_ref()).flatten();
    let addresses = addresses.copied().collect();
    let pointers = image.fixups.iter().filter_map(|fixup| match *fixup {
        Fixup::Rebase { vmaddr, target } if image.in_text(target) => Some((vmaddr, target)),
        _ => None,
    });
    let pointers = pointers.collect();
    funcs.par_iter_mut().for_each(|(start, f)| {
        if let Some(effects) = changed.get(start) {
            let index = f.index();
            CodeRefs { image, addresses: &addresses, pointers: &pointers, index }.run(f, effects);
        }
    });
}

/// The end of a jump table also depends on the addresses in other functions.
fn has_to_be_searched(f: &DecodedFn) -> bool {
    let jumps = |(_, insn): &(u64, Insn)| matches!(insn, Insn::Branch(Branch::JumpReg { .. }));
    f.built_addresses.is_none() || f.insns.iter().any(jumps)
}

/// Every address that is built with `adr`, or `adrp` and `add`. A jump table ends before the
/// next one of them.
fn referenced_addresses(image: &Image, f: &DecodedFn, effects: &[Effects]) -> Vec<u64> {
    let mut state = State::default();
    let mut out = Vec::new();
    for (&(_, insn), &effects) in f.insns.iter().zip(effects) {
        if let Some((_, Known::Address(addr))) = evaluate(image, insn, &state) {
            out.push(addr);
        }
        state = if falls_through(effects.branch) {
            step(image, insn, effects, state)
        } else {
            State::default()
        };
    }
    out
}

struct CodeRefs<'a> {
    image: &'a Image,
    addresses: &'a BTreeSet<u64>,
    /// Places of pointers to code, and their targets.
    pointers: &'a BTreeMap<u64, u64>,
    index: BTreeMap<u64, usize>,
}

impl CodeRefs<'_> {
    fn run(&self, f: &mut DecodedFn, effects: &[Effects]) {
        let mut states: Vec<Option<State>> = vec![None; f.insns.len()];
        if let Some(first) = states.first_mut() {
            *first = Some(State::default());
        }
        let mut work = VecDeque::from([0]);
        while let Some(i) = work.pop_front() {
            let Some(state) = states.get(i).copied().flatten() else {
                continue;
            };
            let (addr, insn) = f.insns[i];
            let mut now = effects[i];
            f.jump_tables.remove(&addr);
            if now.branch == BranchKind::JumpIndirect
                && let Some(targets) = self.table_targets(insn, &state)
            {
                f.jump_tables.insert(addr, targets);
            }
            f.thread_vars.remove(&addr);
            if let Some(var) = called_thread_var(insn, &state) {
                f.thread_vars.insert(addr, var);
                now = thread_var_effects(insn);
            }
            if self.checks_stack(insn, &state) {
                now = isa::probe(addr, NOTHING);
            }
            f.messages.remove(&addr);
            if let Some(message) = self.sent_message(insn, &state) {
                f.messages.insert(addr, message);
            }
            let branch = now.branch;
            let next = step(self.image, insn, now, state);
            let (mut jump, mut fall) = (next, next);
            if let (Some((rn, max)), Insn::Branch(Branch::Cond { cond, .. })) =
                (state.compared, insn)
            {
                match cond {
                    Cond::Hi => limit(&mut fall, rn, max),
                    Cond::Ls => limit(&mut jump, rn, max),
                    _ => {}
                }
            }
            let targets = f.jump_targets(addr, branch);
            let mut after: Vec<(usize, State)> = targets
                .iter()
                .filter_map(|target| Some((*self.index.get(target)?, jump)))
                .collect();
            after.extend(f.next(i, branch).map(|j| (j, fall)));
            for (j, next) in after {
                if merge(&mut states[j], next) {
                    work.push_back(j);
                }
            }
        }
        for (i, state) in states.iter().enumerate() {
            let (addr, insn) = f.insns[i];
            // Assembly code can have sends that nothing leads to.
            let state = &state.unwrap_or_else(|| {
                let state = State::default();
                if let Some(message) = self.sent_message(insn, &state) {
                    f.messages.insert(addr, message);
                }
                state
            });
            if let Some(pointer) = self.symbol_address(insn, state) {
                f.symbol_addresses.insert(addr, pointer);
            }
            if self.checks_stack(insn, state) {
                f.insns[i].1 = NOTHING;
                f.built_addresses = None;
            }
        }
    }

    /// The function keeps all registers, and LLVM adds the calls that x86_64 needs.
    fn checks_stack(&self, insn: Insn, state: &State) -> bool {
        match insn {
            Insn::Branch(Branch::Call { target }) => self.image.stack_checks.contains(&target),
            Insn::Branch(Branch::CallReg { rn }) => {
                get(state, rn.into()) == Some(Known::StackCheck)
            }
            _ => false,
        }
    }

    fn symbol_address(&self, insn: Insn, state: &State) -> Option<SymbolAddress> {
        if !matches!(insn, Insn::AddSub(_))
            || matches!(insn, Insn::AddSub(AddSub::PcRel { page: true, .. }))
        {
            return None;
        }
        let target = match evaluate(self.image, insn, state)? {
            (_, Known::Address(target)) => target,
            (rd, Known::Selector(target)) => {
                return Some(SymbolAddress { rd, target, is_loaded: true });
            }
            _ => return None,
        };
        let rd = evaluate(self.image, insn, state)?.0;
        let known = self.image.is_function(target)
            || self.image.stubs.contains_key(&target)
            || self.image.shared_types.contains_key(&target)
            || target == self.image.start;
        known.then_some(SymbolAddress { rd, target, is_loaded: false })
    }

    fn sent_message(&self, insn: Insn, state: &State) -> Option<Message> {
        let send = match insn {
            Insn::Branch(Branch::Call { target } | Branch::Uncond { target }) => {
                Send::from_symbol(self.image.stubs.get(&target)?)?
            }
            Insn::Branch(Branch::CallReg { rn } | Branch::JumpReg { rn }) => {
                match get(state, rn.into())? {
                    Known::Send(send) => send,
                    _ => return None,
                }
            }
            _ => return None,
        };
        let selector = match get(state, SELECTOR.into()) {
            Some(Known::Selector(addr)) => Some(addr),
            _ => None,
        };
        Some(Message { send, selector })
    }

    fn table_targets(&self, insn: Insn, state: &State) -> Option<Vec<u64>> {
        let Insn::Branch(Branch::JumpReg { rn }) = insn else {
            return None;
        };
        let next = |table: Table| {
            let next = self.addresses.range(table.addr + 1..).next();
            next.copied().unwrap_or(u64::MAX)
        };
        let in_function = |target| self.index.contains_key(&target);
        match get(state, rn.into())? {
            Known::TableTarget { base, table, shift } => {
                table.targets(self.image, base, shift, next(table), in_function)
            }
            Known::TableEntry(table) => table.pointers(self.pointers, in_function),
            _ => None,
        }
    }
}

fn called_thread_var(insn: Insn, state: &State) -> Option<u64> {
    let Insn::Branch(Branch::CallReg { rn } | Branch::JumpReg { rn }) = insn else {
        return None;
    };
    match get(state, rn.into())? {
        Known::ThreadVarGetter(var) => Some(var),
        _ => None,
    }
}
