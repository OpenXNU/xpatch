//! Finds everything outside of a library that its code uses directly.
use super::file::Cache;
use crate::parse::{MachoError, Section};
use crate::symbols::in_lazy_sections;
use std::collections::{BTreeMap, BTreeSet};

pub(super) const INSN_BYTES: u64 = 4;
const PACIBSP: [u8; 4] = 0xd503_237f_u32.to_le_bytes();
const RET: u32 = 0xd65f_03c0;
const RET_MASK: u32 = 0xfeff_f000;
const TRAP: u32 = 0xd420_0000;
const TRAP_MASK: u32 = 0xffe0_001f;
const MAX_HELPER_BYTES: u64 = 16 * INSN_BYTES;
const PAGE_BYTES: u64 = 4096;
pub(super) const REGISTERS: usize = 32;
/// The register for the selector of a message.
const SELECTOR: usize = 1;
/// The longest ones load a pointer and jump to it.
const STUB_INSNS: u64 = 4;
const MAX_STUB_DEPTH: u32 = 4;

/// The part of an instruction that matters for addresses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    Page { to: usize, addr: u64 },
    Add { to: usize, from: usize, offset: u64 },
    Load { to: usize, from: usize, offset: u64 },
    Jump { target: u64, returns: bool },
    JumpToRegister(usize),
    CallRegister,
    Changes(usize),
    Other,
}

fn sign_extend(value: u32, bits: u32) -> i64 {
    let shift = u32::BITS - bits;
    i64::from((value << shift).cast_signed() >> shift)
}

pub(super) fn register(insn: u32, shift: u32) -> usize {
    (insn >> shift) as usize % REGISTERS
}

pub(super) fn step(insn: u32, addr: u64) -> Step {
    let (to, from) = (register(insn, 0), register(insn, 5));
    let imm12 = u64::from(insn >> 10 & 0xfff);
    if insn & 0x9f00_0000 == 0x9000_0000 {
        let pages = sign_extend((insn >> 5 & 0x7_ffff) << 2 | insn >> 29 & 3, 21);
        let page = addr & !(PAGE_BYTES - 1);
        Step::Page { to, addr: page.wrapping_add_signed(pages * PAGE_BYTES as i64) }
    } else if insn & 0xffc0_0000 == 0x9100_0000 {
        Step::Add { to, from, offset: imm12 }
    } else if insn & 0xffc0_0000 == 0xf940_0000 {
        Step::Load { to, from, offset: imm12 * 8 }
    } else if insn & 0x7c00_0000 == 0x1400_0000 {
        let distance = sign_extend(insn & 0x3ff_ffff, 26) * INSN_BYTES as i64;
        Step::Jump { target: addr.wrapping_add_signed(distance), returns: insn >> 31 != 0 }
    } else if insn & 0xfebf_f000 == 0xd61f_0000 {
        Step::JumpToRegister(from)
    } else if insn & 0xfebf_f000 == 0xd63f_0000 {
        Step::CallRegister
    } else if insn & 0x1c00_0000 == 0x1000_0000
        || insn & 0x0e00_0000 == 0x0a00_0000
        || insn & 0x0e40_0000 == 0x0840_0000
    {
        Step::Changes(to)
    } else {
        Step::Other
    }
}

/// Whether the next instruction is not reached from this one.
fn ends_code(insn: u32, addr: u64) -> bool {
    insn == 0
        || insn & RET_MASK == RET & RET_MASK
        || insn & TRAP_MASK == TRAP
        || matches!(step(insn, addr), Step::Jump { returns: false, .. } | Step::JumpToRegister(_))
}

/// What a jump out of the library leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Goal {
    Function(u64),
    /// Code that the library needs a copy of: it sets the selector and sends a message, or it is the
    /// stub of an optional function that does not exist.
    Copy,
}

impl Goal {
    pub fn target(self) -> Option<u64> {
        match self {
            Self::Function(target) => Some(target),
            Self::Copy => None,
        }
    }
}

#[derive(Default)]
pub(super) struct Outside {
    pub jumps: BTreeMap<u64, Goal>,
    pub addresses: BTreeSet<u64>,
    pub called: BTreeSet<u64>,
    /// Targets in other sections to which a function jumps instead of calling them.
    jumped: BTreeSet<u64>,
    /// Functions for lazily loaded libraries return the page of a pointer. The key is their end.
    pub pages: BTreeMap<u64, (usize, u64)>,
}

/// The targets of all calls and jumps, and whether they are calls.
pub(crate) fn jumps(
    code: impl IntoIterator<Item = (u64, u32)>,
) -> impl Iterator<Item = (u64, bool)> {
    code.into_iter().filter_map(|(addr, insn)| match step(insn, addr) {
        Step::Jump { target, returns } => Some((target, returns)),
        _ => None,
    })
}

pub(crate) fn words(bytes: &[u8], start: u64) -> impl Iterator<Item = (u64, u32)> {
    let words = bytes.as_chunks().0.iter().map(|&word| u32::from_le_bytes(word));
    (start..).step_by(INSN_BYTES as usize).zip(words)
}

impl Cache {
    pub(super) fn goal(
        &self,
        mut at: u64,
        functions: &impl Fn(u64) -> bool,
    ) -> Result<Option<Goal>, MachoError> {
        for _ in 0..MAX_STUB_DEPTH {
            if functions(at) {
                return Ok(Some(Goal::Function(at)));
            }
            match self.follow(at)? {
                Some(Goal::Function(target)) => at = target,
                Some(Goal::Copy) => return Ok(Some(Goal::Copy)),
                None => match self.resolve(at)? {
                    Some(target) => at = target,
                    None => break,
                },
            }
        }
        Ok(None)
    }

    fn follow(&self, stub: u64) -> Result<Option<Goal>, MachoError> {
        let mut registers = [None; REGISTERS];
        for (addr, insn) in words(&self.read(stub, STUB_INSNS * INSN_BYTES)?, stub) {
            match step(insn, addr) {
                Step::Page { to, addr } => registers[to] = Some(addr),
                Step::Add { to, from, offset } => {
                    registers[to] = registers[from].map(|base| base + offset);
                }
                Step::Load { to, from, offset } => {
                    let slot = registers[from].map(|base| base + offset);
                    registers[to] = match slot.filter(|slot| !self.has_variants(*slot)) {
                        Some(slot) => self.pointer(slot)?,
                        None => None,
                    };
                }
                Step::Jump { returns: false, .. } if registers[SELECTOR].is_some() => {
                    return Ok(Some(Goal::Copy));
                }
                Step::Jump { target, returns: false } => return Ok(Some(Goal::Function(target))),
                Step::JumpToRegister(from) => {
                    return Ok(Some(registers[from].map_or(Goal::Copy, Goal::Function)));
                }
                _ => return Ok(None),
            }
        }
        Ok(None)
    }

    /// `is_own` tells which addresses belong to the library, and `is_own_code` which of them are not
    /// stubs. `functions` also accepts imported functions.
    pub(super) fn find_outside(
        &self,
        code: &[u8],
        start: u64,
        is_own: &impl Fn(u64) -> bool,
        is_own_code: &impl Fn(u64) -> bool,
        functions: &impl Fn(u64) -> bool,
        out: &mut Outside,
    ) -> Result<(), MachoError> {
        let mut registers = [None; REGISTERS];
        let section = start..start + code.len() as u64;
        for (addr, insn) in words(code, start) {
            match step(insn, addr) {
                Step::Page { to, addr } => registers[to] = Some(addr),
                Step::Add { to, from, offset } | Step::Load { to, from, offset } => {
                    let used = registers[from].map(|base: u64| base + offset);
                    out.addresses.extend(used.filter(|&used| !is_own(used)));
                    let is_load = matches!(step(insn, addr), Step::Load { .. });
                    registers[to] = used.filter(|_| !is_load);
                }
                Step::Jump { target, .. } if !is_own_code(target) && self.is_code(target) => {
                    // Data between the functions can look like a jump.
                    if !out.jumps.contains_key(&target)
                        && let Some(goal) = self.goal(target, functions)?
                    {
                        out.jumps.insert(target, goal);
                    }
                }
                Step::Jump { target, returns: true } => {
                    out.called.insert(target);
                    if let Some((&end, &(to, page))) = out.pages.range(target..).next()
                        && end - target < MAX_HELPER_BYTES
                    {
                        registers[to] = Some(page);
                    }
                }
                Step::Jump { target, .. } if !section.contains(&target) => {
                    out.jumped.insert(target);
                }
                Step::Changes(to) => registers[to] = None,
                _ => {}
            }
        }
        Ok(())
    }
}

impl Outside {
    /// The functions that load libraries are not listed. Data can look like a call of them.
    pub(super) fn lazy_functions(&self, cache: &Cache, sections: &[Section]) -> Vec<u64> {
        let starts_function = |&addr: &u64| {
            let before = addr - INSN_BYTES;
            let Ok(bytes) = cache.read(before, INSN_BYTES) else {
                return false;
            };
            sections.iter().any(|section| section.addr == addr)
                || words(&bytes, before).all(|(addr, insn)| ends_code(insn, addr))
        };
        let used = &self.called | &self.jumped;
        in_lazy_sections(sections, &used).filter(starts_function).collect()
    }

    /// Assembly code can call functions that the library does not list, and data can point to them.
    pub(super) fn local_functions(
        &self,
        cache: &Cache,
        sections: &[Section],
    ) -> impl Iterator<Item = u64> {
        let sections = sections.iter().filter(|section| section.has_functions());
        let called = sections.flat_map(|s| self.called.range(s.addr..s.addr + s.size)).copied();
        called.filter(|&addr| cache.read(addr, INSN_BYTES).is_ok_and(|word| word == PACIBSP))
    }

    pub(super) fn find_pages(&mut self, code: &[u8], start: u64) {
        let next = words(code, start).skip(1);
        self.pages.extend(words(code, start).zip(next).filter_map(
            |((addr, insn), (end, next))| match step(insn, addr) {
                Step::Page { to, addr } if next == RET => Some((end, (to, addr))),
                _ => None,
            },
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instructions_with_addresses_are_understood() {
        let addr = 0x2d80_18200;
        assert_eq!(step(0, addr), Step::Other);
        assert_eq!(step(0x9000_0008, addr), Step::Page { to: 8, addr: addr & !0xfff });
        assert_eq!(step(0xf000_0008, addr), Step::Page { to: 8, addr: (addr & !0xfff) + 0x3000 });
        assert_eq!(step(0x912d_a231, addr), Step::Add { to: 17, from: 17, offset: 0xb68 });
        assert_eq!(step(0xf940_0230, addr), Step::Load { to: 16, from: 17, offset: 0 });
        assert_eq!(step(0xd71f_0a11, addr), Step::JumpToRegister(16));
        assert_eq!(step(0xd61f_0200, addr), Step::JumpToRegister(16));
        assert_eq!(step(0xd73f_0a11, addr), Step::CallRegister);
        assert_eq!(
            step(0x97ff_ffff, addr),
            Step::Jump { target: addr - INSN_BYTES, returns: true }
        );
        assert_eq!(step(0xaa01_03e8, addr), Step::Changes(8));
        assert_eq!(step(0xf900_0230, addr), Step::Other);
        let (ret, retab, brk) = (RET, 0xd65f_0fff, 0xd438_8e20);
        assert!([ret, retab, brk].iter().all(|&insn| ends_code(insn, addr)));
        assert!(!ends_code(0x3670_0048, addr));
    }
}
