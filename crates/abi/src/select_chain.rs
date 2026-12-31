//! Clang turns a small `switch` into a chain of `csel`, which is fast on arm64. x86-64 is faster
//! with a jump, so every value that the chain compares with gets a copy of the code.
use crate::function::{DecodedFn, SelectChain};
use arm64::{INSN_BYTES, Reg, RegSet, SpReg, Width};
use isa::add_sub::AddSub;
use isa::branch::Branch;
use isa::cond::CondOp;
use isa::logic::Logic;
use isa::{BranchKind, Insn};
use std::collections::BTreeSet;

const MIN_VALUES: usize = 4;
const MAX_VALUES: usize = 16;
/// With fewer selects, x86-64 is about as fast without a jump.
const MIN_SELECTS_PER_VALUE: usize = 2;
const MAX_INSNS: usize = 64;

struct Chain {
    reg: Reg,
    width: Width,
    values: BTreeSet<u64>,
    /// Without the first comparison.
    insns: usize,
}

pub fn split_select_chains(f: &mut DecodedFn) {
    let mut i = 0;
    let end = f.insns.len();
    while i < end {
        let Some(chain) = find_chain(f, i) else {
            i += 1;
            continue;
        };
        let first = i + 1;
        let code: Vec<Insn> =
            f.insns[first..first + chain.insns].iter().map(|&(_, insn)| insn).collect();
        let back = f.insns[first].0 + INSN_BYTES * chain.insns as u64;
        let mut cases = Vec::new();
        for value in chain.values {
            let mut free = f.free_address();
            cases.push((value, free));
            let jump = Insn::Branch(Branch::Uncond { target: back });
            for &insn in code.iter().chain([&jump]) {
                f.insns.push((free, insn));
                free += INSN_BYTES;
            }
        }
        let addr = f.insns[i].0;
        f.select_chains.insert(addr, SelectChain { reg: chain.reg, width: chain.width, cases });
        i = first + code.len();
    }
}

fn find_chain(f: &DecodedFn, start: usize) -> Option<Chain> {
    let (reg, width, value) = comparison(f.insns[start].1)?;
    let mut chain = Chain { reg, width, values: BTreeSet::from([value]), insns: 0 };
    let (mut selects, mut selects_in_chain, mut decides) = (0, 0, true);
    let code = f.insns[start + 1..].iter().take(MAX_INSNS).enumerate();
    for (i, &(addr, insn)) in code {
        let effects = isa::probe(addr, insn);
        let is_simple = matches!(insn, Insn::AddSub(_) | Insn::Logic(_) | Insn::Cond(_))
            && !matches!(insn, Insn::AddSub(AddSub::PcRel { .. }))
            && effects.branch == BranchKind::Fallthrough
            && !effects.trace.reads.contains(SpReg::SP.into())
            && !effects.trace.writes.contains(SpReg::SP.into())
            && !f.symbol_addresses.contains_key(&addr);
        if !is_simple || !(effects.trace.writes & RegSet::from(reg)).is_empty() {
            break;
        }
        if let Some((other, other_width, value)) = comparison(insn) {
            decides = other == reg && other_width == width;
            if decides {
                chain.values.insert(value);
            }
        } else if sets_flags(insn) {
            decides = false;
        } else if decides && matches!(insn, Insn::Cond(CondOp::Select { .. })) {
            selects += 1;
            chain.insns = i + 1;
            selects_in_chain = selects;
        }
    }
    let values = chain.values.len();
    let is_worth_it = (MIN_VALUES..=MAX_VALUES).contains(&values)
        && selects_in_chain >= values * MIN_SELECTS_PER_VALUE;
    let has_next = f.insns.get(start + 1 + chain.insns).is_some();
    (is_worth_it && has_next).then_some(chain)
}

fn comparison(insn: Insn) -> Option<(Reg, Width, u64)> {
    match insn {
        Insn::AddSub(AddSub::Imm { width, sub: true, set_flags: true, rd, rn, imm })
            if rd.index() == Reg::XZR.index() && !rn.is_sp() =>
        {
            Some((Reg::from_bits(rn.index().into()), width, imm))
        }
        _ => None,
    }
}

fn sets_flags(insn: Insn) -> bool {
    match insn {
        Insn::AddSub(
            AddSub::Imm { set_flags, .. }
            | AddSub::ShiftedReg { set_flags, .. }
            | AddSub::ExtendedReg { set_flags, .. }
            | AddSub::Carry { set_flags, .. },
        )
        | Insn::Logic(Logic::Imm { set_flags, .. } | Logic::ShiftedReg { set_flags, .. }) => {
            set_flags
        }
        Insn::Cond(CondOp::Select { .. }) => false,
        Insn::Cond(_) => true,
        _ => false,
    }
}
