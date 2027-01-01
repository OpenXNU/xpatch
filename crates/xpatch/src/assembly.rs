//! Labels in assembly code can look like the start of a function.
use crate::decode::{decode, decode_function};
use anyhow::Result;
use isa::BranchKind;
use macho::{Fixup, Image};
use std::cell::OnceCell;
use std::collections::BTreeSet;
use std::ops::Range;

/// A function that leaves its stack frame to the code after it belongs together with it.
pub fn join_functions(image: &mut Image) -> Result<()> {
    let exports: BTreeSet<u64> = image.exports.values().copied().collect();
    let starts = image.functions.clone();
    let references = OnceCell::new();
    for &start in &starts {
        while image.is_function(start)
            && let Some(end) = end_of_frame(image, start)?
        {
            let first = image.functions.partition_point(|&function| function <= start);
            let last = image.functions.partition_point(|&function| function <= end);
            if first >= last {
                break;
            }
            let labels = image.functions[first]..image.functions[last - 1] + 1;
            let after = image.functions.get(last).copied().unwrap_or(u64::MAX);
            if references.get().is_none() {
                let _ = references.set(References::new(image, &starts)?);
            }
            let used = references.get().is_some_and(|r| r.reach(&labels, &(start..after)));
            if exports.range(labels.clone()).next().is_some() || used {
                break;
            }
            image.functions.drain(first..last);
        }
    }
    Ok(())
}

/// Uses of the places where functions start.
struct References {
    /// The target and the address of the branch.
    branches: BTreeSet<(u64, u64)>,
    /// The targets of calls. Only functions are called, also by the function before them.
    calls: BTreeSet<u64>,
    pointers: BTreeSet<u64>,
}

impl References {
    fn new(image: &Image, starts: &[u64]) -> Result<Self> {
        let (mut branches, mut calls) = (BTreeSet::new(), BTreeSet::new());
        for &start in starts {
            for (addr, insn) in decode(image, start)? {
                let Ok(insn) = insn else { continue };
                match isa::probe(addr, insn).branch {
                    BranchKind::Jump(target) | BranchKind::CondJump(target)
                        if starts.binary_search(&target).is_ok() =>
                    {
                        branches.insert((target, addr));
                    }
                    BranchKind::Call(target) => {
                        calls.insert(target);
                    }
                    _ => {}
                }
            }
        }
        let pointers = image.fixups.iter().filter_map(|fixup| match *fixup {
            Fixup::Rebase { target, .. } => Some(target),
            _ => None,
        });
        let swift = image.swift.references.values().map(|reference| reference.target);
        let objc = image.objc.relative_pointers.values().copied();
        Ok(Self { branches, calls, pointers: pointers.chain(swift).chain(objc).collect() })
    }

    /// Other code uses labels only if they are functions. Clang moves the ends of several
    /// functions to one place, which looks similar.
    fn reach(&self, labels: &Range<u64>, function: &Range<u64>) -> bool {
        let mut branches = self.branches.range((labels.start, 0)..(labels.end, 0));
        branches.any(|(_, from)| !function.contains(from))
            || self.calls.range(labels.clone()).next().is_some()
            || self.pointers.range(labels.clone()).next().is_some()
    }
}

/// The last address that the function jumps or runs to, if it does not free its stack frame.
fn end_of_frame(image: &Image, start: u64) -> Result<Option<u64>> {
    if !may_keep_frame(image, start)? || image.swift.async_functions.contains(&start) {
        return Ok(None);
    }
    let targets = abi::continues_in(&decode_function(image, start)?);
    let section = image.section_at(start).map_or(start..start, |s| start..s.addr + s.size);
    Ok(targets.into_iter().filter(|target| section.contains(target)).max())
}

/// Most functions free their frame at least once.
fn may_keep_frame(image: &Image, start: u64) -> Result<bool> {
    let code = decode(image, start)?;
    let insns = code.iter().filter_map(|(addr, insn)| Some((*addr, *insn.as_ref().ok()?)));
    let changes = insns.filter_map(|(addr, insn)| isa::probe(addr, insn).trace.sp.delta);
    Ok(changes.sum::<i64>() < 0)
}
