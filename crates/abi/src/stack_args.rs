use crate::frame::{Pointers, STACK_ALIGN};
use crate::function::DecodedFn;
use crate::liveness::FnInfo;
use arm64::{PhysReg, Reg, SpReg};
use ir::ByteRange;
use isa::load_store::LoadStore;
use isa::{BranchKind, Effects, Insn};
use std::collections::BTreeMap;

const WORD_BYTES: u32 = 8;

/// Where each argument on the stack starts. Small arguments follow each other directly on arm64,
/// but use eight bytes each on `x86_64`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StackSlots(Vec<u32>);

impl StackSlots {
    /// Arguments that are not used cannot be seen, so a word is one argument unless several
    /// parts of it are used separately.
    fn new(accesses: &BTreeMap<u32, u32>) -> Self {
        let Some((&last, _)) = accesses.last_key_value() else {
            return Self::default();
        };
        let mut slots = Vec::new();
        for word in (0..=last).step_by(WORD_BYTES as usize) {
            let parts = accesses.range(word..word + WORD_BYTES);
            let mut end = word;
            let is_packed = parts.clone().next().is_some_and(|(&start, _)| start == word)
                && parts.clone().all(|(&start, bytes)| {
                    let follows = start >= end;
                    end = start + bytes;
                    follows
                });
            if is_packed {
                slots.extend(parts.map(|(&start, _)| start));
            } else {
                slots.push(word);
            }
        }
        Self(slots)
    }

    /// The size of the stack arguments is known for async functions, but not how much of the
    /// last bytes is only there to align it.
    pub(crate) fn fit(mut self, bytes: u32) -> Self {
        self.0.retain(|&slot| slot < bytes);
        let mut end = self.0.last().map_or(0, |last| last / WORD_BYTES * WORD_BYTES + WORD_BYTES);
        while end + STACK_ALIGN as u32 <= bytes {
            self.0.push(end);
            end += WORD_BYTES;
        }
        self
    }

    /// The layout of arguments that do not fit in registers. The sizes are in bytes.
    pub(crate) fn from_sizes(sizes: &[u32]) -> Self {
        let mut end = 0_u32;
        let slots = sizes.iter().map(|&bytes| {
            let start = end.next_multiple_of(bytes.max(1));
            end = start + bytes;
            start
        });
        Self(slots.collect())
    }

    pub(crate) fn truncate(&mut self, bytes: u32) {
        self.0.retain(|&slot| slot < bytes);
    }

    pub(crate) fn starts_with(&self, other: &Self) -> bool {
        self.0.starts_with(&other.0)
    }

    /// Adds the slots of `other` after the own ones. It starts at `offset` in the same memory.
    pub(crate) fn add_moved(&mut self, other: &Self, offset: i64) -> bool {
        let end = self.0.last().map_or(0, |last| last / WORD_BYTES * WORD_BYTES + WORD_BYTES);
        let moved = other.0.iter().filter_map(|&slot| u32::try_from(i64::from(slot) + offset).ok());
        let old = self.0.len();
        self.0.extend(moved.filter(|&slot| slot >= end));
        self.0.len() != old
    }

    pub(crate) fn add_starts(&mut self, other: &Self) {
        self.0.extend(&other.0);
        self.0.sort_unstable();
        self.0.dedup();
    }

    pub(crate) fn aligned_bytes(&self) -> u32 {
        self.0.last().map_or(0, |last| last + 1).next_multiple_of(STACK_ALIGN as u32)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    #[must_use]
    pub fn is_packed(&self) -> bool {
        self.0.iter().any(|slot| slot % WORD_BYTES != 0)
    }

    /// The start and size of each argument. Unused bytes after it can be included.
    pub fn iter(&self) -> impl Iterator<Item = (u32, u32)> {
        self.0.iter().enumerate().map(|(i, &start)| {
            let end = start / WORD_BYTES * WORD_BYTES + WORD_BYTES;
            let next = self.0.get(i + 1).copied().unwrap_or(end).min(end);
            // The size is a power of two, and only padding is left out.
            (start, 1 << (next - start).ilog2())
        })
    }

    /// One bit for each byte of the first words, which is set where an argument starts.
    #[must_use]
    pub fn mask(&self) -> u64 {
        self.0.iter().filter_map(|&slot| 1_u64.checked_shl(slot)).fold(0, |all, bit| all | bit)
    }
}

/// Offsets are relative to the stack pointer at the start of the function.
struct Access {
    start: i64,
    bytes: u32,
    count: u32,
}

impl Access {
    fn new(insn: Insn, base: i64, range: ByteRange) -> Self {
        let bytes = match insn {
            Insn::LoadStore(LoadStore::Pair { width, .. }) => width.bits() / u8::BITS,
            Insn::LoadStore(LoadStore::VecPair { size, .. }) => size.bytes(),
            _ => (range.end - range.start).unsigned_abs() as u32,
        };
        let count = (range.end - range.start).unsigned_abs() as u32 / bytes.max(1);
        Self { start: base.saturating_add(range.start), bytes, count }
    }

    fn add_to(&self, accesses: &mut BTreeMap<u32, u32>, base: i64) {
        for i in 0..self.count * self.bytes.div_ceil(WORD_BYTES) {
            let bytes = self.bytes.min(WORD_BYTES);
            let start = self.start + i64::from(i * bytes) - base;
            if let Ok(start) = u32::try_from(start) {
                accesses.retain(|&old, &mut old_bytes| {
                    old + old_bytes <= start || old >= start + bytes || old == start
                });
                let known = accesses.entry(start).or_insert(bytes);
                *known = bytes.max(*known);
            }
        }
    }
}

fn access(insn: Insn, effects: &Effects, now: Pointers) -> Option<Access> {
    let trace = &effects.trace;
    if let (Some(sp), Some(range)) = (now.sp, trace.sp.access) {
        return Some(Access::new(insn, sp, range));
    }
    let access = trace.base_access.filter(|access| access.base == SpReg::FP)?;
    Some(Access::new(insn, now.fp?, access.range))
}

pub(crate) fn incoming_slots(
    f: &DecodedFn,
    effects: &[Effects],
    pointers: &[Option<Pointers>],
) -> StackSlots {
    let mut accesses = BTreeMap::new();
    for ((&(_, insn), effects), now) in f.insns.iter().zip(effects).zip(pointers) {
        if let Some(access) = now.and_then(|now| access(insn, effects, now)) {
            access.add_to(&mut accesses, 0);
        }
    }
    StackSlots::new(&accesses)
}

/// Finds the arguments that are stored right before each call.
pub(crate) struct OutgoingSlots<'a> {
    f: &'a DecodedFn,
    effects: &'a [Effects],
    pointers: &'a [Option<Pointers>],
    before: Vec<Vec<usize>>,
}

impl<'a> OutgoingSlots<'a> {
    pub fn new(f: &'a DecodedFn, effects: &'a [Effects], pointers: &'a [Option<Pointers>]) -> Self {
        let index = f.index();
        let mut before = vec![Vec::new(); f.insns.len()];
        for (i, (&(addr, _), e)) in f.insns.iter().zip(effects).enumerate() {
            let targets = f.jump_targets(addr, e.branch);
            let next = f.next(i, e.branch);
            for j in targets.iter().filter_map(|target| index.get(target).copied()).chain(next) {
                before.get_mut(j).into_iter().for_each(|before: &mut Vec<usize>| before.push(i));
            }
        }
        Self { f, effects, pointers, before }
    }

    pub fn at(&self, call: usize) -> StackSlots {
        let Some(base) = self.pointers[call].and_then(|now| now.sp) else {
            return StackSlots::default();
        };
        let mut accesses = BTreeMap::new();
        let mut copies: [Option<i64>; Reg::COUNT] = [None; Reg::COUNT];
        for i in self.path_to(call) {
            let (insn, effects) = (self.f.insns[i].1, &self.effects[i]);
            let Some(now) = self.pointers[i] else {
                continue;
            };
            let copied = effects.trace.base_access.and_then(|access| {
                let base = copies.get(usize::from(access.base.index())).copied().flatten()?;
                Some(Access::new(insn, base, access.range))
            });
            if let Some(access) = access(insn, effects, now).or(copied).filter(|_| is_store(insn)) {
                access.add_to(&mut accesses, base);
            }
            copy_address(&mut copies, effects, now);
        }
        StackSlots::new(&accesses)
    }

    /// The instructions since the last call, as long as there is only one way to get there.
    fn path_to(&self, call: usize) -> Vec<usize> {
        let mut path = Vec::new();
        let mut i = call;
        while let [before] = self.before[i][..]
            && !matches!(
                self.effects[before].branch,
                BranchKind::Call(_) | BranchKind::CallIndirect { .. }
            )
            && path.len() < self.f.insns.len()
        {
            path.push(before);
            i = before;
        }
        path.reverse();
        path
    }
}

fn copy_address(copies: &mut [Option<i64>; Reg::COUNT], effects: &Effects, now: Pointers) {
    let copy = effects.trace.address_copy.and_then(|copy| {
        let from = if copy.from.is_sp() { now.sp } else { now.fp };
        let is_known = copy.from.is_sp() || copy.from == SpReg::FP;
        Some((copy.to, from.filter(|_| is_known)?.saturating_add(copy.offset)))
    });
    for (n, value) in copies.iter_mut().enumerate() {
        if effects.trace.writes.contains(PhysReg::Gp(n as u8)) {
            *value = copy.filter(|(to, _)| usize::from(to.index()) == n).map(|(_, at)| at);
        }
    }
}

fn is_store(insn: Insn) -> bool {
    matches!(
        insn,
        Insn::LoadStore(
            LoadStore::Gp { load: false, .. }
                | LoadStore::Pair { load: false, .. }
                | LoadStore::Vec { load: false, .. }
                | LoadStore::VecPair { load: false, .. }
        )
    )
}

pub(crate) fn propagate_caller_arg_bytes(
    funcs: &BTreeMap<u64, DecodedFn>,
    info: &mut BTreeMap<u64, FnInfo>,
) {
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
