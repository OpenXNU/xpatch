use crate::fixups::Fixup;
use crate::linkage::Linkage;
use crate::parse::{MachoError, Section, Segment};
use core::ops::Range;
use object::macho::{
    S_THREAD_LOCAL_INIT_FUNCTION_POINTERS, S_THREAD_LOCAL_REGULAR,
    S_THREAD_LOCAL_VARIABLE_POINTERS, S_THREAD_LOCAL_VARIABLES, S_THREAD_LOCAL_ZEROFILL,
    SectionType,
};
use std::collections::BTreeMap;

/// Function to get the address, a key for it, and the offset of the initial value.
const DESCRIPTOR_BYTES: u64 = 24;
const OFFSET_IN_DESCRIPTOR: u64 = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThreadVar {
    Local { value: Range<u64>, align: u64 },
    Imported { name: String, library: String },
}

#[derive(Debug, Clone, Default)]
pub struct ThreadVars {
    pub vars: BTreeMap<u64, ThreadVar>,
    pub pointers: BTreeMap<u64, u64>,
}

impl ThreadVars {
    pub(crate) fn read(
        sections: &[Section],
        segments: &[Segment],
        fixups: &[Fixup],
        linkage: &Linkage,
    ) -> Result<Self, MachoError> {
        let of_kind = |kind: SectionType| sections.iter().filter(move |s| s.kind() == kind);
        if of_kind(S_THREAD_LOCAL_INIT_FUNCTION_POINTERS).next().is_some() {
            return Err(MachoError::invalid("initializers for threads are not supported"));
        }
        let mut out = Self::default();
        let values: Vec<&Section> =
            of_kind(S_THREAD_LOCAL_REGULAR).chain(of_kind(S_THREAD_LOCAL_ZEROFILL)).collect();
        let start = values.iter().map(|s| s.addr).min().unwrap_or(0);
        let end = values.iter().map(|s| s.addr + s.size).max().unwrap_or(0);
        let align = values.iter().map(|s| s.align).max().unwrap_or(1);

        let mut found = BTreeMap::new();
        for section in of_kind(S_THREAD_LOCAL_VARIABLES) {
            for i in 0..section.size / DESCRIPTOR_BYTES {
                let descriptor = section.addr + i * DESCRIPTOR_BYTES;
                let offset = read_u64(segments, descriptor + OFFSET_IN_DESCRIPTOR)?;
                found.insert(descriptor, start.saturating_add(offset));
            }
        }
        for (&descriptor, &value) in &found {
            let next = found.values().copied().filter(|&other| other > value).min();
            let range = value..next.unwrap_or(end).max(value);
            let offset = value - start;
            let align = if offset == 0 { align } else { align.min(1 << offset.trailing_zeros()) };
            out.vars.insert(descriptor, ThreadVar::Local { value: range, align });
        }
        for section in of_kind(S_THREAD_LOCAL_VARIABLE_POINTERS) {
            let range = section.addr..section.addr + section.size;
            for fixup in fixups {
                match fixup {
                    Fixup::Rebase { vmaddr, target } if range.contains(vmaddr) => {
                        out.pointers.insert(*vmaddr, *target);
                    }
                    Fixup::Bind { vmaddr, symbol, library, .. } if range.contains(vmaddr) => {
                        let library = linkage.library(*library).ok_or_else(|| {
                            MachoError::invalid(format!(
                                "library of the thread-local variable {symbol} is not known"
                            ))
                        })?;
                        let var = ThreadVar::Imported {
                            name: symbol.clone(),
                            library: library.name.clone(),
                        };
                        out.vars.insert(*vmaddr, var);
                        out.pointers.insert(*vmaddr, *vmaddr);
                    }
                    _ => {}
                }
            }
        }
        Ok(out)
    }

    /// The address is in a descriptor or a pointer to one, which only arm64 code uses.
    #[must_use]
    pub fn is_descriptor(&self, addr: u64) -> bool {
        self.pointers.contains_key(&addr)
            || self.vars.range(..=addr).next_back().is_some_and(|(&descriptor, var)| {
                matches!(var, ThreadVar::Local { .. }) && addr - descriptor < DESCRIPTOR_BYTES
            })
    }
}

fn read_u64(segments: &[Segment], addr: u64) -> Result<u64, MachoError> {
    segments
        .iter()
        .find(|segment| (segment.vmaddr..segment.vmaddr + segment.vmsize).contains(&addr))
        .and_then(|segment| {
            let start = usize::try_from(addr - segment.vmaddr).ok()?;
            segment.content.get(start..)?.first_chunk()
        })
        .map(|&bytes| u64::from_le_bytes(bytes))
        .ok_or_else(|| MachoError::invalid("thread-local variable outside the segments"))
}
