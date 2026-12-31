use arm64::{PhysReg, SpReg};
use ir::LiftTrace;

const FIRST: u8 = 19;
const COUNT: usize = 10;

/// Stack pointers in callee-saved registers, which are restored where the scope of an array of
/// variable length ends.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct SavedStack([Option<i64>; COUNT]);

impl SavedStack {
    pub fn get(&self, reg: SpReg) -> Option<i64> {
        *self.0.get(slot(reg)?)?
    }

    pub fn step(mut self, sp: Option<i64>, trace: &LiftTrace) -> Self {
        for (reg, saved) in (FIRST..).zip(&mut self.0) {
            if trace.writes.contains(PhysReg::from(SpReg::from_bits(reg.into()))) {
                *saved = None;
            }
        }
        if let Some(copy) = trace.address_copy.filter(|copy| copy.from.is_sp())
            && let Some(saved) = slot(copy.to).and_then(|slot| self.0.get_mut(slot))
        {
            *saved = sp.map(|sp| sp.saturating_add(copy.offset));
        }
        self
    }

    pub fn merge(mut self, other: &Self) -> Self {
        for (saved, other) in self.0.iter_mut().zip(&other.0) {
            *saved = saved.filter(|_| *saved == *other);
        }
        self
    }
}

fn slot(reg: SpReg) -> Option<usize> {
    reg.index().checked_sub(FIRST).map(usize::from)
}
