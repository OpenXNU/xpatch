use crate::frame_index::find_indexed_accesses;
use crate::function::{DecodedFn, falls_through};
use crate::liveness::{CALLEE_SAVED, EntryAbi};
use crate::plan_error::PlanError;
use crate::saved_stack::SavedStack;
use crate::stack_args::{OutgoingSlots, StackSlots, incoming_slots};
use arm64::{PhysReg, SpReg};
use ir::{ByteRange, LiftTrace};
use isa::{BranchKind, Effects};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub const STACK_ALIGN: u64 = 16;
const MAX_FRAME_BYTES: u64 = 1 << 20;

#[derive(Debug, Clone)]
pub(crate) struct FrameInfo {
    pub frame_size: u32,
    pub caller_arg_bytes: u32,
    pub private: bool,
    pub dynamic: bool,
    pub base_accesses: BTreeSet<u64>,
    pub indexed_accesses: BTreeSet<u64>,
    pub arg_addresses: BTreeMap<u64, i64>,
    pub arg_slots: StackSlots,
    pub call_slots: BTreeMap<u64, StackSlots>,
    /// Stack pointers where an async function jumps to the next one.
    pub exits: BTreeMap<u64, i64>,
}

pub(crate) fn analyze_frame(
    f: &DecodedFn,
    effects: &[Effects],
    entry: Option<EntryAbi>,
    noreturn: &BTreeSet<u64>,
    is_async: bool,
) -> Result<FrameInfo, PlanError> {
    if f.insns.is_empty() {
        return Err(PlanError::new(f.start, "empty function"));
    }
    let mut walk = FrameWalk { is_async, ..FrameWalk::new(f, effects, entry, noreturn) };
    walk.run()?;
    walk.finish()
}

/// Tells if a function has arguments on the stack.
#[must_use]
pub fn uses_caller_stack(f: &DecodedFn) -> bool {
    if f.insns.is_empty() {
        return false;
    }
    let effects = f.effects();
    // Without other information, a call at the end has to be one that never returns.
    let noreturn = effects.last().and_then(|last| match last.branch {
        BranchKind::Call(target) => Some(target),
        _ => None,
    });
    let noreturn = noreturn.into_iter().collect();
    let mut walk = FrameWalk::new(f, &effects, None, &noreturn);
    // If it stops early, that is often because of an address that is probably an argument.
    walk.run().is_err() || walk.highest > 0 || !walk.unclear.is_empty()
}

/// The functions that this one continues in without freeing its stack frame.
#[must_use]
pub fn continues_in(f: &DecodedFn) -> Vec<u64> {
    if f.insns.is_empty() {
        return Vec::new();
    }
    let effects = f.effects();
    let noreturn = BTreeSet::new();
    // Async functions can do this, so their exits are recorded.
    let mut walk = FrameWalk { is_async: true, ..FrameWalk::new(f, &effects, None, &noreturn) };
    if walk.run().is_err() {
        return Vec::new();
    }
    let exits = walk.exits.iter().filter(|&(_, &sp)| sp < 0);
    let branches = exits.filter_map(|(addr, _)| Some(effects[*walk.index.get(addr)?].branch));
    let targets = branches.filter_map(|branch| match branch {
        BranchKind::Jump(target) => Some(target),
        _ => None,
    });
    targets.collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Pointers {
    /// `None` after a change by an unknown amount.
    pub sp: Option<i64>,
    /// `None` while x29 still belongs to the caller.
    pub fp: Option<i64>,
    pub saved: SavedStack,
}

struct FrameWalk<'a> {
    f: &'a DecodedFn,
    effects: &'a [Effects],
    entry: Option<EntryAbi>,
    noreturn: &'a BTreeSet<u64>,
    index: BTreeMap<u64, usize>,
    pointers: Vec<Option<Pointers>>,
    work: VecDeque<usize>,
    lowest: i64,
    highest: i64,
    escapes: bool,
    dynamic: bool,
    base_accesses: BTreeSet<u64>,
    arg_addresses: BTreeMap<u64, i64>,
    starts: BTreeSet<u64>,
    /// Where the address of the end of the frame is taken, which is also the first argument.
    unclear: BTreeSet<u64>,
    points_to_frame: bool,
    /// Callee-saved registers are at the top of the frame, so no variable ends there.
    saves_at_top: bool,
    is_async: bool,
    exits: BTreeMap<u64, i64>,
}

impl<'a> FrameWalk<'a> {
    fn new(
        f: &'a DecodedFn,
        effects: &'a [Effects],
        entry: Option<EntryAbi>,
        noreturn: &'a BTreeSet<u64>,
    ) -> Self {
        let mut pointers = vec![None; f.insns.len()];
        pointers[0] = Some(Pointers { sp: Some(0), fp: None, saved: SavedStack::default() });
        Self {
            f,
            effects,
            entry,
            noreturn,
            index: f.index(),
            pointers,
            work: VecDeque::from([0]),
            lowest: 0,
            highest: 0,
            escapes: false,
            dynamic: false,
            base_accesses: BTreeSet::new(),
            arg_addresses: BTreeMap::new(),
            starts: BTreeSet::new(),
            unclear: BTreeSet::new(),
            points_to_frame: false,
            saves_at_top: false,
            is_async: false,
            exits: BTreeMap::new(),
        }
    }

    fn run(&mut self) -> Result<(), PlanError> {
        while let Some(i) = self.work.pop_front() {
            let Some(now) = self.pointers[i] else {
                continue;
            };
            let (addr, _) = self.f.insns[i];
            let effects = self.effects[i];
            self.arg_addresses.remove(&addr);
            let next = Pointers {
                sp: self.step_sp(addr, now, &effects.trace)?,
                fp: self.step_fp(addr, now, &effects.trace)?,
                saved: now.saved.step(now.sp, &effects.trace),
            };
            self.push_successors(i, addr, next, effects.branch)?;
        }
        Ok(())
    }

    fn step_sp(
        &mut self,
        addr: u64,
        now: Pointers,
        trace: &LiftTrace,
    ) -> Result<Option<i64>, PlanError> {
        self.escapes |= trace.sp.escapes;
        if let (Some(sp), Some(range)) = (now.sp, trace.sp.access) {
            self.note_access(addr, sp, range);
            let saves = !(trace.sp.spilled & CALLEE_SAVED).is_empty();
            self.saves_at_top |= saves && sp.saturating_add(range.end) == 0;
        }
        if !trace.writes.contains(PhysReg::SP) {
            return Ok(now.sp);
        }
        let next = match (trace.sp.delta, trace.address_copy) {
            (Some(delta), _) => now.sp.map(|sp| sp.saturating_add(delta)),
            (None, Some(copy)) if copy.from == SpReg::FP => {
                now.fp.map(|fp| fp.saturating_add(copy.offset))
            }
            (None, Some(copy)) => now.saved.get(copy.from).map(|sp| sp.saturating_add(copy.offset)),
            _ => None,
        };
        match next {
            Some(next) if next > 0 && !self.is_async => {
                return Err(PlanError::new(addr, "stack pointer moved above entry sp"));
            }
            Some(next) => self.lowest = self.lowest.min(next),
            None => self.dynamic = true,
        }
        Ok(next)
    }

    fn step_fp(
        &mut self,
        addr: u64,
        now: Pointers,
        trace: &LiftTrace,
    ) -> Result<Option<i64>, PlanError> {
        self.base_accesses.remove(&addr);
        if let Some(copy) = trace.address_copy {
            let from =
                if copy.from.is_sp() { now.sp } else { now.fp.filter(|_| copy.from == SpReg::FP) };
            if let Some(from) = from {
                let target = from.saturating_add(copy.offset);
                if copy.to == SpReg::FP {
                    return Ok(Some(target));
                }
                if !copy.to.is_sp() {
                    self.take_address(addr, target);
                }
                return Ok(now.fp);
            }
        }
        if now.fp.is_none() && trace.base_access.is_some_and(|access| access.base == SpReg::FP) {
            return Err(PlanError::new(addr, "x29 is not used as a frame pointer"));
        }
        if let Some(fp) = now.fp
            && trace.reads.contains(SpReg::FP.into())
        {
            match trace.base_access {
                Some(access) if access.base == SpReg::FP && !access.leaks_base => {
                    self.note_access(addr, fp, access.range);
                    self.base_accesses.insert(addr);
                }
                _ => self.escapes = true,
            }
        }
        Ok(now.fp.filter(|_| !trace.writes.contains(SpReg::FP.into())))
    }

    fn note_access(&mut self, addr: u64, pointer: i64, range: ByteRange) {
        let start = pointer.saturating_add(range.start);
        if start >= 0 {
            self.arg_addresses.insert(addr, start);
        }
        self.lowest = self.lowest.min(start);
        self.highest = self.highest.max(pointer.saturating_add(range.end));
    }

    /// The stack arguments start where the frame ends, so an address there can mean both.
    fn take_address(&mut self, addr: u64, target: i64) {
        let optional_args = self.entry.and_then(|e| e.optional_args).map(i64::from);
        let has_args = self.entry.is_none_or(|e| e.stack_bytes > 0 || e.optional_args.is_some());
        if optional_args == Some(target) {
            self.starts.insert(addr);
        }
        // A variadic function does this once, for `va_start`.
        let is_start = self.starts.len() == 1 && self.starts.contains(&addr);
        if target < 0 || (target == 0 && !has_args) {
            self.escapes = true;
            self.points_to_frame |= target < 0;
        } else if target > 0 || self.saves_at_top || is_start {
            self.arg_addresses.insert(addr, target);
            self.highest = self.highest.max(target + 1);
        } else {
            self.unclear.insert(addr);
        }
    }

    /// Only a variable whose address is used as well could end there.
    fn decide_unclear(&mut self) -> Result<(), PlanError> {
        if let Some(&addr) = self.unclear.first() {
            if self.points_to_frame {
                return Err(PlanError::new(addr, "cannot tell the frame from the stack arguments"));
            }
            self.arg_addresses.extend(self.unclear.iter().map(|&addr| (addr, 0)));
            self.highest = self.highest.max(1);
        }
        Ok(())
    }

    fn push_successors(
        &mut self,
        i: usize,
        addr: u64,
        next: Pointers,
        branch: BranchKind,
    ) -> Result<(), PlanError> {
        let targets = self.f.jump_targets(addr, branch);
        let mut leaves = matches!(branch, BranchKind::Ret)
            || (branch == BranchKind::JumpIndirect && targets.is_empty());
        for target in targets {
            match self.index.get(&target).copied() {
                Some(j) => self.visit(j, next),
                None if matches!(branch, BranchKind::CondJump(_)) => {
                    let reason = format!("conditional branch outside function {target:#x}");
                    return Err(PlanError::new(addr, reason));
                }
                None => leaves = true,
            }
        }
        match next.sp {
            // Async functions remove their stack arguments and add those of the next function.
            Some(sp) if leaves && self.is_async => {
                self.exits.insert(addr, sp);
                self.highest = self.highest.max(sp);
            }
            None if leaves && self.is_async && branch != BranchKind::Ret => {
                return Err(PlanError::new(addr, "unknown stack pointer at exit"));
            }
            Some(sp) if leaves && sp != 0 => {
                let start = self.f.start;
                let reason =
                    format!("unbalanced stack pointer at exit ({sp}) of function {start:#x}");
                return Err(PlanError::new(addr, reason));
            }
            _ => {}
        }
        if matches!(branch, BranchKind::Call(target) if self.noreturn.contains(&target)) {
            return Ok(());
        }
        if falls_through(branch) {
            let Some(after) = self.f.next(i, branch) else {
                return Err(PlanError::new(
                    addr,
                    "function ends with a call; declare the called function as _Noreturn if it never returns",
                ));
            };
            self.visit(after, next);
        }
        Ok(())
    }

    fn visit(&mut self, i: usize, new: Pointers) {
        let Some(old) = self.pointers[i] else {
            self.pointers[i] = Some(new);
            self.work.push_back(i);
            return;
        };
        // Arrays of known size in a scope that ends together with the function.
        self.dynamic |= old.sp != new.sp;
        self.escapes |= old.fp != new.fp;
        let merged = Pointers {
            sp: old.sp.filter(|_| old.sp == new.sp),
            fp: old.fp.filter(|_| old.fp == new.fp),
            saved: old.saved.merge(&new.saved),
        };
        if merged != old {
            self.pointers[i] = Some(merged);
            self.work.push_back(i);
        }
    }

    fn finish(mut self) -> Result<FrameInfo, PlanError> {
        self.decide_unclear()?;
        let frame = self.lowest.unsigned_abs().next_multiple_of(STACK_ALIGN);
        let args = self.highest.unsigned_abs().next_multiple_of(STACK_ALIGN);
        if frame + args > MAX_FRAME_BYTES {
            let reason = format!("stack frame too large ({} bytes)", frame + args);
            return Err(PlanError::new(self.f.start, reason));
        }
        let indexed_accesses = if self.dynamic {
            BTreeSet::new()
        } else {
            find_indexed_accesses(self.f, self.effects, &self.pointers, frame as u32)
        };
        let outgoing = OutgoingSlots::new(self.f, self.effects, &self.pointers);
        let calls = self.effects.iter().enumerate().filter(|(_, e)| {
            matches!(e.branch, BranchKind::Call(_) | BranchKind::CallIndirect { .. })
        });
        let call_slots = calls
            .map(|(i, _)| (self.f.insns[i].0, outgoing.at(i)))
            .filter(|(_, slots)| slots.is_packed());
        let mut call_slots: BTreeMap<_, _> = call_slots.collect();
        let mut arg_slots = incoming_slots(self.f, self.effects, &self.pointers);
        if self.is_async {
            arg_slots = arg_slots.fit(args as u32);
            for (addr, sp) in &self.exits {
                let slots = self.f.insns.binary_search_by_key(addr, |&(addr, _)| addr);
                let slots = slots.map(|i| outgoing.at(i)).unwrap_or_default();
                let bytes = u32::try_from(args as i64 - sp).unwrap_or_default();
                call_slots.insert(*addr, slots.fit(bytes));
            }
        }
        Ok(FrameInfo {
            arg_slots,
            call_slots,
            exits: self.exits,
            indexed_accesses,
            frame_size: frame as u32,
            caller_arg_bytes: args as u32,
            private: frame > 0 && !self.escapes && !self.dynamic,
            dynamic: self.dynamic,
            base_accesses: self.base_accesses,
            arg_addresses: self.arg_addresses,
        })
    }
}
