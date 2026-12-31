use crate::function::{
    DecodedFn, Message, SymbolAddress, as_move, falls_through, thread_var_effects,
};
use crate::jump_table::Table;
use crate::liveness::CLOBBERED;
use arm64::{AddrMode, Cond, PhysReg, Reg, RegSet, Shift, SpReg, Width};
use isa::add_sub::AddSub;
use isa::branch::Branch;
use isa::cond::{CondOp, CsKind};
use isa::load_store::{LoadStore, MemSize};
use isa::logic::{BitOp, Logic};
use isa::{BranchKind, Effects, Insn};
use macho::{Image, Send};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Known {
    Address(u64),
    /// The lower 32 bits are not larger than this.
    AtMost(u64),
    TableEntry(Table),
    /// `base + (entry << shift)`
    TableTarget {
        base: u64,
        table: Table,
        shift: u8,
    },
    ThreadVar(u64),
    ThreadVarGetter(u64),
    Selector(u64),
    Send(Send),
}

const SELECTOR: Reg = Reg::X1;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct State {
    regs: [Option<Known>; Reg::COUNT],
    /// The last instruction, except for jumps, was a `cmp` of the register with the number.
    compared: Option<(SpReg, u64)>,
}

pub fn find_code_refs(image: &Image, funcs: &mut BTreeMap<u64, DecodedFn>) {
    let mut effects = Vec::new();
    let mut addresses = BTreeSet::new();
    for f in funcs.values_mut() {
        f.jump_tables.clear();
        f.symbol_addresses.clear();
        f.thread_vars.clear();
        f.messages.clear();
        let of_function = f.effects();
        let in_function = referenced_addresses(image, f, &of_function);
        let records = &image.swift.async_records;
        f.async_callees =
            in_function.iter().filter_map(|addr| records.get(addr).copied()).collect();
        addresses.extend(in_function);
        effects.push(of_function);
    }
    for (f, effects) in funcs.values_mut().zip(effects) {
        CodeRefs { image, addresses: &addresses, index: f.index() }.run(f, &effects);
    }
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
            f.messages.remove(&addr);
            if let Some(message) = self.sent_message(insn, &state) {
                f.messages.insert(addr, message);
            }
            let branch = now.branch;
            let next = step(self.image, insn, now, state);
            let mut fall = next;
            if let (Some((rn, max)), Insn::Branch(Branch::Cond { cond: Cond::Hi, .. })) =
                (state.compared, insn)
            {
                set(&mut fall, Reg::from_bits(rn.index().into()), Some(Known::AtMost(max)));
            }
            let targets = f.jump_targets(addr, branch);
            let mut after: Vec<(usize, State)> = targets
                .iter()
                .filter_map(|target| Some((*self.index.get(target)?, next)))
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
            if let Some(state) = state
                && let Some(pointer) = self.symbol_address(insn, state)
            {
                f.symbol_addresses.insert(addr, pointer);
            }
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
        let Some(Known::TableTarget { base, table, shift }) = get(state, rn.into()) else {
            return None;
        };
        let next = self.addresses.range(table.addr + 1..).next().copied().unwrap_or(u64::MAX);
        table.targets(self.image, base, shift, next, |target| self.index.contains_key(&target))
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

fn step(image: &Image, insn: Insn, effects: Effects, mut state: State) -> State {
    let value = evaluate(image, insn, &state);
    let mut changed = effects.trace.writes;
    if matches!(effects.branch, BranchKind::Call(_) | BranchKind::CallIndirect { .. }) {
        changed |= CLOBBERED | RegSet::from(Reg::LR);
    }
    for reg in changed.iter() {
        if let PhysReg::Gp(n) = reg
            && let Some(slot) = state.regs.get_mut(usize::from(n))
        {
            *slot = None;
        }
    }
    if let Some((rd, value)) = value {
        set(&mut state, rd, Some(value));
    }
    state.compared = match insn {
        Insn::AddSub(AddSub::Imm { sub: true, set_flags: true, rd, rn, imm, .. })
            if rd.is_sp() && !rn.is_sp() =>
        {
            Some((rn, imm))
        }
        Insn::Branch(Branch::Uncond { .. } | Branch::Nop) => state.compared,
        _ => None,
    };
    state
}

fn merge(old: &mut Option<State>, new: State) -> bool {
    let Some(old) = old else {
        *old = Some(new);
        return true;
    };
    let mut changed = old.compared.is_some() && old.compared != new.compared;
    if changed {
        old.compared = None;
    }
    for (old, new) in old.regs.iter_mut().zip(new.regs) {
        if old.is_some() && *old != new {
            *old = None;
            changed = true;
        }
    }
    changed
}

fn get(state: &State, reg: RegSet) -> Option<Known> {
    state
        .regs
        .iter()
        .enumerate()
        .find(|&(n, _)| reg.contains(PhysReg::Gp(n as u8)))?
        .1
        .as_ref()
        .copied()
}

fn set(state: &mut State, rd: Reg, value: Option<Known>) {
    if let Some(slot) = state.regs.get_mut(usize::from(rd.index())) {
        *slot = value;
    }
}

fn address(state: &State, reg: impl Into<RegSet>) -> Option<u64> {
    match get(state, reg.into())? {
        Known::Address(addr) => Some(addr),
        _ => None,
    }
}

fn evaluate(image: &Image, insn: Insn, state: &State) -> Option<(Reg, Known)> {
    let (rd, value) = compute(image, insn, state)?;
    let slot = match value {
        Known::Address(addr) if matches!(insn, Insn::AddSub(_)) => {
            image.objc.direct_selectors.get(&addr)
        }
        _ => None,
    };
    Some((rd, slot.map_or(value, |&slot| Known::Selector(slot))))
}

fn compute(image: &Image, insn: Insn, state: &State) -> Option<(Reg, Known)> {
    match insn {
        Insn::AddSub(AddSub::PcRel { rd, target, .. }) => Some((rd, Known::Address(target))),
        Insn::AddSub(AddSub::Imm { width: Width::X64, sub, set_flags: false, rd, rn, imm })
            if !rd.is_sp() =>
        {
            let base = address(state, rn)?;
            let addr = if sub { base.wrapping_sub(imm) } else { base.wrapping_add(imm) };
            Some((Reg::from_bits(rd.index().into()), Known::Address(addr)))
        }
        Insn::AddSub(AddSub::ShiftedReg {
            width: Width::X64,
            sub: false,
            set_flags: false,
            rd,
            rn,
            rm,
            shift: Shift::Lsl(shift),
        }) => {
            let (base, entry, shift) = match (get(state, rn.into())?, get(state, rm.into())?) {
                (Known::Address(base), Known::TableEntry(table)) => (base, table, shift),
                (Known::TableEntry(table), Known::Address(base)) if shift == 0 => (base, table, 0),
                _ => return None,
            };
            Some((rd, Known::TableTarget { base, table: entry, shift }))
        }
        Insn::LoadStore(load) => evaluate_load(image, load, state),
        Insn::Cond(select) => evaluate_select(select, state),
        Insn::Logic(Logic::ShiftedReg {
            width: Width::W32,
            op: BitOp::Orr,
            invert_rm: false,
            rd,
            rn: Reg::XZR,
            rm,
            shift: Shift::Lsl(0),
            ..
        }) => {
            let value = get(state, rm.into())?;
            matches!(value, Known::AtMost(_)).then_some((rd, value))
        }
        _ => {
            let (rd, rm) = as_move(insn)?;
            Some((rd, get(state, rm.into())?))
        }
    }
}

/// `cmp x16, #max; csel x16, x16, xzr, ls`, which arm64e code uses for the index of a table.
fn evaluate_select(insn: CondOp, state: &State) -> Option<(Reg, Known)> {
    let CondOp::Select { kind: CsKind::Sel, rd, rn, rm: Reg::XZR, cond: Cond::Ls, .. } = insn
    else {
        return None;
    };
    let (compared, max) = state.compared?;
    (compared.index() == rn.index()).then_some((rd, Known::AtMost(max)))
}

fn evaluate_load(image: &Image, insn: LoadStore, state: &State) -> Option<(Reg, Known)> {
    match insn {
        LoadStore::Gp {
            load: true,
            size,
            signed,
            rt,
            rn,
            mode: AddrMode::RegOffset { rm, .. },
        } => table_entry(state, rn, rm, size.bytes(), signed).map(|value| (rt, value)),
        LoadStore::Gp {
            load: true,
            size: MemSize::X64,
            rt,
            rn,
            mode: AddrMode::UnsignedOffset(offset),
            ..
        } => {
            let value = match get(state, rn.into())? {
                Known::ThreadVar(var) if offset == 0 => Known::ThreadVarGetter(var),
                Known::Address(base) => load_pointer(image, base.wrapping_add_signed(offset))?,
                _ => return None,
            };
            Some((rt, value))
        }
        LoadStore::Literal { size: MemSize::X64, rt, target, .. } => {
            load_pointer(image, target).map(|value| (rt, value))
        }
        _ => None,
    }
}

fn load_pointer(image: &Image, addr: u64) -> Option<Known> {
    if image.objc.selectors.contains_key(&addr) {
        return Some(Known::Selector(addr));
    } else if let Some(&send) = image.objc.send_pointers.get(&addr) {
        return Some(Known::Send(send));
    }
    let thread_vars = &image.thread_vars;
    if let Some(&var) = thread_vars.pointers.get(&addr) {
        Some(Known::ThreadVar(var))
    } else {
        thread_vars.vars.contains_key(&addr).then_some(Known::ThreadVarGetter(addr))
    }
}

fn table_entry(
    state: &State,
    rn: SpReg,
    rm: Reg,
    bytes: u32,
    signed: Option<Width>,
) -> Option<Known> {
    let addr = address(state, rn)?;
    let last = match get(state, rm.into()) {
        Some(Known::AtMost(max)) => Some(max),
        _ => None,
    };
    let whole = signed != Some(Width::W32);
    let table = Table { addr, entry_bytes: bytes, signed: signed.is_some(), last };
    whole.then_some(Known::TableEntry(table))
}
