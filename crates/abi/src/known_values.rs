use crate::function::as_move;
use crate::jump_table::Table;
use crate::liveness::CLOBBERED;
use arm64::{AddrMode, Cond, PhysReg, Reg, RegSet, Shift, SpReg, Width};
use isa::add_sub::AddSub;
use isa::branch::Branch;
use isa::cond::{CondOp, CsKind};
use isa::load_store::{LoadStore, MemSize};
use isa::logic::{BitOp, Logic};
use isa::{BranchKind, Effects, Insn};
use macho::{Image, ObjC, Send};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Known {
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
    StackCheck,
}

pub(crate) const SELECTOR: Reg = Reg::X1;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct State {
    pub regs: [Option<Known>; Reg::COUNT],
    /// The last instruction, except for jumps, was a `cmp` of the register with the number.
    pub compared: Option<(SpReg, u64)>,
}

pub(crate) fn step(image: &Image, insn: Insn, effects: Effects, mut state: State) -> State {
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

pub(crate) fn merge(old: &mut Option<State>, new: State) -> bool {
    let Some(old) = old else {
        *old = Some(new);
        return true;
    };
    let mut changed = old.compared.is_some() && old.compared != new.compared;
    if changed {
        old.compared = None;
    }
    for (old, new) in old.regs.iter_mut().zip(new.regs) {
        let both = common(*old, new);
        if *old != both {
            *old = both;
            changed = true;
        }
    }
    changed
}

/// The ways to a jump can check the same table with different numbers, or not at all.
fn common(old: Option<Known>, new: Option<Known>) -> Option<Known> {
    let larger = |a: Table, b: Table| {
        let last = a.last.zip(b.last).map(|(a, b)| a.max(b));
        let (a, b) = (Table { last, ..a }, Table { last, ..b });
        (a == b).then_some(a)
    };
    match (old?, new?) {
        (Known::AtMost(a), Known::AtMost(b)) => Some(Known::AtMost(a.max(b))),
        (Known::TableEntry(a), Known::TableEntry(b)) => larger(a, b).map(Known::TableEntry),
        (
            Known::TableTarget { base, table: a, shift },
            Known::TableTarget { base: other_base, table: b, shift: other_shift },
        ) if (base, shift) == (other_base, other_shift) => {
            larger(a, b).map(|table| Known::TableTarget { base, table, shift })
        }
        (old, new) => (old == new).then_some(old),
    }
}

/// The lower 32 bits of the register are not larger than `max`.
pub(crate) fn limit(state: &mut State, rn: SpReg, max: u64) {
    let max = match get(state, rn.into()) {
        None => max,
        Some(Known::AtMost(known)) => max.min(known),
        _ => return,
    };
    set(state, Reg::from_bits(rn.index().into()), Some(Known::AtMost(max)));
}

pub(crate) fn get(state: &State, reg: RegSet) -> Option<Known> {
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

pub(crate) fn address(state: &State, reg: impl Into<RegSet>) -> Option<u64> {
    match get(state, reg.into())? {
        Known::Address(addr) => Some(addr),
        _ => None,
    }
}

pub(crate) fn evaluate(image: &Image, insn: Insn, state: &State) -> Option<(Reg, Known)> {
    let (rd, value) = compute(image, insn, state)?;
    let slot = match value {
        Known::Address(addr) => selector_slot(&image.objc, insn, addr),
        _ => None,
    };
    Some((rd, slot.map_or(value, Known::Selector)))
}

fn selector_slot(objc: &ObjC, insn: Insn, addr: u64) -> Option<u64> {
    match insn {
        // The page of a selector can start with another one.
        Insn::AddSub(AddSub::PcRel { page: true, .. }) => None,
        Insn::AddSub(_) => objc.direct_selectors.get(&addr).copied(),
        _ => None,
    }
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
            mode: AddrMode::RegOffset { rm, shift, .. },
        } => table_entry(state, rn, rm, shift, size.bytes(), signed).map(|value| (rt, value)),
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
    } else if image.stack_checks.contains(&addr) {
        return Some(Known::StackCheck);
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
    shift: u8,
    bytes: u32,
    signed: Option<Width>,
) -> Option<Known> {
    let addr = address(state, rn)?;
    let last = match get(state, rm.into()) {
        Some(Known::AtMost(max)) => Some((max << shift) / u64::from(bytes)),
        _ => None,
    };
    let whole = signed != Some(Width::W32);
    let table = Table { addr, entry_bytes: bytes, signed: signed.is_some(), last };
    whole.then_some(Known::TableEntry(table))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_not_the_selector_at_its_start() {
        let (addr, slot) = (0x1_f588_b000, 0x1_e020_3e70);
        let objc = ObjC { direct_selectors: [(addr, slot)].into(), ..ObjC::default() };
        let address = |page| Insn::AddSub(AddSub::PcRel { page, rd: SELECTOR, target: addr });
        assert_eq!(selector_slot(&objc, address(true), addr), None);
        assert_eq!(selector_slot(&objc, address(false), addr), Some(slot));
    }
}
