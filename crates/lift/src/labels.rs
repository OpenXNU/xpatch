use abi::DecodedFn;
use arm64::INSN_BYTES;
use isa::Insn;
use isa::branch::Branch;
use macho::ExceptionTable;
use std::collections::BTreeSet;

/// The instructions that start a block, because something other than the one before them continues
/// there.
pub fn find_labels(f: &DecodedFn, exceptions: Option<&ExceptionTable>) -> BTreeSet<u64> {
    let mut labels = BTreeSet::new();
    let mut previous = None;
    for &(addr, insn) in &f.insns {
        if previous.is_none_or(|previous| previous + INSN_BYTES != addr) {
            labels.insert(addr);
            labels.extend(previous.map(|previous| previous + INSN_BYTES));
        }
        previous = Some(addr);
        match insn {
            Insn::Branch(Branch::Uncond { target }) => _ = labels.insert(target),
            Insn::Branch(
                Branch::Cond { target, .. }
                | Branch::CompareZero { target, .. }
                | Branch::TestBit { target, .. },
            ) => labels.extend([target, addr + INSN_BYTES]),
            _ => {}
        }
        if let Some(chain) = f.select_chains.get(&addr) {
            labels.insert(addr + INSN_BYTES);
            labels.extend(chain.cases.iter().map(|&(_, target)| target));
        }
    }
    labels.extend(f.jump_tables.values().flatten());
    let sites = exceptions.into_iter().flat_map(|table| &table.call_sites);
    labels.extend(sites.filter_map(|site| site.landing_pad));
    labels
}
