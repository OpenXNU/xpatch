//! Older code chooses between variants of a function on its first call: a helper calls a resolver,
//! which looks at the features of the processor, and keeps its result in a pointer.
use super::code::{Goal, INSN_BYTES, REGISTERS, Step, register, step, words};
use super::file::Cache;
use crate::commands::Commands;
use crate::parse::MachoError;
use std::collections::BTreeMap;

const POINTERS: &str = "__la_resolver";
/// The longest helpers save all registers for arguments.
const MAX_INSNS: u64 = 32;
/// `str x0, [x0]`, without the register for the address.
const STORE_RESULT: u32 = 0xf900_0000;
const MOVE: u32 = 0xaa00_03e0;
const MOVE_MASK: u32 = 0xffe0_ffe0;
/// `paciza`, which signs a pointer.
const SIGN: u32 = 0xdac1_23e0;
const SIGN_MASK: u32 = 0xffff_ffe0;
const SELECT: u32 = 0x9a80_0000;
const SELECT_MASK: u32 = 0xffe0_0c00;
const EQUAL: u32 = 0;
const NOT_EQUAL: u32 = 1;

impl Cache {
    /// The pointers of the library to such functions, with the variant for all processors.
    pub(super) fn resolved_pointers(
        &self,
        commands: &Commands<'_>,
    ) -> Result<BTreeMap<u64, u64>, MachoError> {
        let mut out = BTreeMap::new();
        for section in commands.sections.iter().filter(|section| section.sectname == POINTERS) {
            for (slot, helper) in self.pointers(section.addr..section.addr + section.size)? {
                if let Some(function) = self.resolve(helper)? {
                    out.insert(slot, function);
                }
            }
        }
        Ok(out)
    }

    /// The exported functions with a resolver.
    pub(super) fn resolved_exports(
        &self,
        stubs: Vec<(String, u64)>,
        functions: &[u64],
    ) -> Result<BTreeMap<String, u64>, MachoError> {
        let mut out = BTreeMap::new();
        for (name, stub) in stubs {
            let goal = self.goal(stub, &|addr| functions.contains(&addr))?;
            if let Some(function) = goal.and_then(Goal::target) {
                out.insert(name, function);
            }
        }
        Ok(out)
    }

    /// The function that a helper jumps to if the processor has no optional feature.
    pub(super) fn resolve(&self, helper: u64) -> Result<Option<u64>, MachoError> {
        let code: Vec<_> = self.code(helper)?.collect();
        for window in code.windows(4) {
            let &[call, page, offset, (_, store)] = window else {
                continue;
            };
            if let Step::Jump { target, returns: true } = step(call.1, call.0)
                && let Step::Page { to, .. } = step(page.1, page.0)
                && matches!(step(offset.1, offset.0), Step::Add { from, .. } if from == to)
                && store == STORE_RESULT | (to as u32) << 5
            {
                return self.selected(target);
            }
        }
        Ok(None)
    }

    /// A resolver compares some bits of the features with zero and returns one of two functions.
    fn selected(&self, resolver: u64) -> Result<Option<u64>, MachoError> {
        let mut registers = [None; REGISTERS];
        for (addr, insn) in self.code(resolver)? {
            let (to, first, second) = (register(insn, 0), register(insn, 5), register(insn, 16));
            if insn & SELECT_MASK == SELECT {
                return Ok(match insn >> 12 & 0xf {
                    EQUAL => registers[first],
                    NOT_EQUAL => registers[second],
                    _ => None,
                });
            }
            match step(insn, addr) {
                _ if insn & SIGN_MASK == SIGN => {}
                _ if insn & MOVE_MASK == MOVE => registers[to] = registers[second],
                Step::Page { to, addr } => registers[to] = Some(addr),
                Step::Add { to, from, offset } => {
                    registers[to] = registers[from].map(|base| base + offset);
                }
                Step::Load { to, .. } | Step::Changes(to) => registers[to] = None,
                Step::Jump { returns: true, .. } | Step::CallRegister => {
                    registers = [None; REGISTERS];
                }
                Step::Jump { .. } | Step::JumpToRegister(_) => break,
                Step::Other => {}
            }
        }
        Ok(None)
    }

    fn code(&self, start: u64) -> Result<impl Iterator<Item = (u64, u32)>, MachoError> {
        let code = self.read(start, MAX_INSNS * INSN_BYTES)?;
        Ok(words(&code, start).collect::<Vec<_>>().into_iter())
    }
}
