use arm64::{PhysReg, RegSet};
use isa::{BranchKind, Effects};

const VECTORS: RegSet = RegSet::vec(0..=31);

/// Assembly can save registers at the start of a function through a copy of `sp`.
pub(crate) fn mark_saved_vectors(effects: &mut [Effects]) {
    let mut copies = RegSet::EMPTY;
    let mut written = RegSet::EMPTY;
    for Effects { trace, .. } in
        effects.iter_mut().take_while(|e| !matches!(e.branch, BranchKind::Call(_)))
    {
        let vectors = trace.reads & VECTORS;
        let base = trace.reads - VECTORS;
        let is_store = !vectors.is_empty() && (trace.writes & VECTORS).is_empty();
        if is_store && !base.is_empty() && base.is_subset(copies) {
            trace.sp.spilled |= vectors - written;
            continue;
        }
        written |= trace.writes;
        copies = copies - trace.writes;
        if let Some(copy) = trace.address_copy.filter(|copy| copy.from.is_sp() && !copy.to.is_sp())
        {
            copies.insert(PhysReg::from(copy.to));
        }
    }
}
