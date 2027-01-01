use crate::exits::{Surroundings, leave_by_jumps};
use crate::liveness::CALLEE_SAVED;
use crate::prologue::use_stack_pointer;
use crate::saved_vectors::mark_saved_vectors;
use crate::signatures::remove_signatures;
use arm64::{INSN_BYTES, Reg, RegSet, Shift, SpReg, Width};
use ir::LiftTrace;
use isa::branch::Branch;
use isa::float::{FloatOp, FpPrecision};
use isa::logic::{BitOp, Logic};
use isa::{BranchKind, Effects, Insn};
use macho::{ExceptionTable, Send};
use std::collections::{BTreeMap, BTreeSet};

/// Added instructions get addresses that no library uses.
pub(crate) const COPY_START: u64 = 1 << 48;
const ASYNC_FRAME: u64 = 1 << 60;

pub struct DecodedFn {
    pub start: u64,
    pub insns: Vec<(u64, Insn)>,
    pub jump_tables: BTreeMap<u64, Vec<u64>>,
    pub symbol_addresses: BTreeMap<u64, SymbolAddress>,
    pub has_exception_table: bool,
    /// The function marks its frame as the frame of an async function.
    pub has_async_frame: bool,
    pub landing_pads: BTreeMap<u64, LandingPad>,
    pub thread_vars: BTreeMap<u64, u64>,
    pub messages: BTreeMap<u64, Message>,
    /// Async functions that this function could call through a pointer.
    pub async_callees: BTreeSet<u64>,
    pub select_chains: BTreeMap<u64, SelectChain>,
    /// The addresses that the code builds. Not known if it changed since they were searched.
    pub(crate) built_addresses: Option<Vec<u64>>,
}

/// After this instruction, some values of a register continue with their own copy of the code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectChain {
    pub reg: Reg,
    pub width: Width,
    pub cases: Vec<(u64, u64)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LandingPad {
    pub target: u64,
    pub site: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Message {
    pub send: Send,
    pub selector: Option<u64>,
}

/// The instruction finishes the address of a function, or of data that has its own symbol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SymbolAddress {
    pub rd: Reg,
    pub target: u64,
    /// The register gets the pointer that is stored at `target`.
    pub is_loaded: bool,
}

impl DecodedFn {
    #[must_use]
    pub fn new(
        start: u64,
        mut insns: Vec<(u64, Insn)>,
        exceptions: Option<&ExceptionTable>,
        around: Surroundings,
    ) -> Self {
        leave_by_jumps(&mut insns, around);
        remove_signatures(&mut insns);
        use_stack_pointer(&mut insns);
        remove_markers(&mut insns);
        remove_cleared_halves(&mut insns);
        remove_saved_return_addresses(&mut insns);
        let has_async_frame = remove_async_marks(&mut insns);
        let mut landing_pads = BTreeMap::new();
        let sites = exceptions.iter().flat_map(|table| &table.call_sites).enumerate();
        for (i, site) in sites {
            if let Some(target) = site.landing_pad {
                let landing_pad = LandingPad { target, site: i };
                let calls = insns.iter().filter(|(addr, insn)| {
                    site.range.contains(addr)
                        && matches!(
                            insn,
                            Insn::Branch(Branch::Call { .. } | Branch::CallReg { .. })
                        )
                });
                landing_pads.extend(calls.map(|&(addr, _)| (addr, landing_pad)));
            }
        }
        Self {
            insns,
            has_async_frame,
            has_exception_table: exceptions.is_some(),
            landing_pads,
            ..Self::trap(start)
        }
    }

    /// A function that only crashes.
    #[must_use]
    pub fn trap(start: u64) -> Self {
        Self {
            start,
            insns: vec![(start, Insn::Branch(Branch::Trap))],
            has_async_frame: false,
            has_exception_table: false,
            landing_pads: BTreeMap::new(),
            jump_tables: BTreeMap::new(),
            symbol_addresses: BTreeMap::new(),
            thread_vars: BTreeMap::new(),
            messages: BTreeMap::new(),
            async_callees: BTreeSet::new(),
            select_chains: BTreeMap::new(),
            built_addresses: None,
        }
    }

    #[must_use]
    pub fn effects(&self) -> Vec<Effects> {
        let effects = |&(addr, insn): &(u64, Insn)| {
            if self.thread_vars.contains_key(&addr) {
                thread_var_effects(insn)
            } else {
                isa::probe(addr, insn)
            }
        };
        let mut effects: Vec<Effects> = self.insns.iter().map(effects).collect();
        mark_saved_vectors(&mut effects);
        effects
    }

    /// The registers that are read before the first branch and hold values of the caller.
    #[must_use]
    pub fn inputs(&self) -> RegSet {
        let mut inputs = RegSet::EMPTY;
        let mut written = RegSet::EMPTY;
        for effects in self.effects() {
            inputs |= effects.trace.reads - written - effects.trace.sp.spilled;
            written |= effects.trace.writes;
            if effects.branch != BranchKind::Fallthrough {
                break;
            }
        }
        inputs
    }

    pub(crate) fn free_address(&self) -> u64 {
        self.insns.last().map_or(0, |&(addr, _)| addr + INSN_BYTES).max(COPY_START)
    }

    pub(crate) fn index(&self) -> BTreeMap<u64, usize> {
        self.insns.iter().enumerate().map(|(i, &(addr, _))| (addr, i)).collect()
    }

    /// The instruction that runs after this one without a jump. Copied code does not follow the
    /// end of the function.
    pub(crate) fn next(&self, i: usize, branch: BranchKind) -> Option<usize> {
        let &(next, _) = self.insns.get(i + 1)?;
        (falls_through(branch) && next == self.insns[i].0 + INSN_BYTES).then_some(i + 1)
    }

    pub(crate) fn jump_targets(&self, addr: u64, branch: BranchKind) -> Vec<u64> {
        match branch {
            BranchKind::Jump(target) | BranchKind::CondJump(target) => vec![target],
            BranchKind::JumpIndirect => self.jump_tables.get(&addr).cloned().unwrap_or_default(),
            _ => {
                let landing_pad = self.landing_pads.get(&addr).map(|pad| pad.target);
                let cases = self.select_chains.get(&addr).into_iter().flat_map(|c| &c.cases);
                landing_pad.into_iter().chain(cases.map(|&(_, target)| target)).collect()
            }
        }
    }
}

/// Unlike other calls, this one only changes x0.
pub(crate) fn thread_var_effects(insn: Insn) -> Effects {
    let trace = LiftTrace { writes: RegSet::gp(0..=0), ..LiftTrace::default() };
    let is_tail = matches!(insn, Insn::Branch(Branch::JumpReg { .. }));
    Effects { trace, branch: if is_tail { BranchKind::Ret } else { BranchKind::Fallthrough } }
}

pub(crate) fn falls_through(branch: BranchKind) -> bool {
    match branch {
        BranchKind::Fallthrough
        | BranchKind::CondJump(_)
        | BranchKind::Call(_)
        | BranchKind::CallIndirect { returns: true } => true,
        BranchKind::CallIndirect { returns: false }
        | BranchKind::Jump(_)
        | BranchKind::JumpIndirect
        | BranchKind::Ret
        | BranchKind::Trap => false,
    }
}

pub(crate) fn as_move(insn: Insn) -> Option<(Reg, Reg)> {
    match insn {
        Insn::Logic(Logic::ShiftedReg {
            width: Width::X64,
            op: BitOp::Orr,
            invert_rm: false,
            rd,
            rn: Reg::XZR,
            rm,
            shift: Shift::Lsl(0),
            ..
        }) if !rm.is_zero() => Some((rd, rm)),
        _ => None,
    }
}

/// `mov x29, x29` after a call tells the Objective-C runtime that the caller keeps the result.
fn remove_markers(insns: &mut [(u64, Insn)]) {
    for (_, insn) in insns {
        if as_move(*insn).is_some_and(|(to, from)| to == from) {
            *insn = Insn::Branch(Branch::Nop);
        }
    }
}

/// Cryptographic code clears the upper halves of all registers. Functions only have to keep the
/// lower ones of `v8` to `v15`, so nobody can tell the difference.
fn remove_cleared_halves(insns: &mut [(u64, Insn)]) {
    for (_, insn) in insns {
        if let Insn::Float(FloatOp::FmovReg { prec: FpPrecision::Double, vd, vn }) = *insn
            && vd == vn
            && CALLEE_SAVED.contains(vd.into())
        {
            *insn = Insn::Branch(Branch::Nop);
        }
    }
}

/// Async functions set a bit in the saved x29 for debuggers.
fn remove_async_marks(insns: &mut [(u64, Insn)]) -> bool {
    let mut found = false;
    for (_, insn) in insns {
        if let Insn::Logic(Logic::Imm { width: Width::X64, op, rd: SpReg::FP, rn, imm, .. }) = *insn
            && rn.index() == SpReg::FP.index()
            && ((op == BitOp::Orr && imm == ASYNC_FRAME)
                || (op == BitOp::And && imm == !ASYNC_FRAME))
        {
            *insn = Insn::Branch(Branch::Nop);
            found = true;
        }
    }
    found
}

/// Around a call to code that was moved out of the function, clang can save x30 in another
/// register instead of on the stack. Nothing uses x30 in the translated code.
fn remove_saved_return_addresses(insns: &mut [(u64, Insn)]) {
    for i in 2..insns.len() {
        let [(_, before), (_, call), (_, after)] = &mut insns[i - 2..=i] else {
            continue;
        };
        if matches!(call, Insn::Branch(Branch::Call { .. }))
            && let (Some((saved, Reg::LR)), Some((Reg::LR, restored))) =
                (as_move(*before), as_move(*after))
            && saved == restored
        {
            *before = Insn::Branch(Branch::Nop);
            *after = Insn::Branch(Branch::Nop);
        }
    }
}
