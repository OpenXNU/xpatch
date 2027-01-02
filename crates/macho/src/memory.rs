use crate::{Image, MachoError, Section, Segment};
use std::ops::Range;

/// Where segments or sections are, sorted by their addresses. A library from a cache has a section
/// for each stub that it uses, so there can be many.
#[derive(Debug, Clone)]
pub(crate) struct Places(Vec<(Range<u64>, usize)>);

impl Places {
    /// Takes the address and the size of each one.
    pub fn new(all: impl Iterator<Item = (u64, u64)>) -> Self {
        let places = all.enumerate().filter(|&(_, (_, size))| size > 0);
        let mut places: Vec<_> =
            places.map(|(i, (addr, size))| (addr..addr.saturating_add(size), i)).collect();
        places.sort_by_key(|(range, _)| range.start);
        Self(places)
    }

    fn find(&self, addr: u64) -> Option<usize> {
        let next = self.0.partition_point(|(range, _)| range.start <= addr);
        let (range, index) = self.0.get(next.checked_sub(1)?)?;
        range.contains(&addr).then_some(*index)
    }
}

impl Image {
    #[must_use]
    pub fn is_function(&self, addr: u64) -> bool {
        self.functions.binary_search(&addr).is_ok()
    }

    #[must_use]
    pub fn in_text(&self, addr: u64) -> bool {
        self.section_at(addr).is_some_and(Section::has_functions)
    }

    #[must_use]
    pub fn segment_at(&self, addr: u64) -> Option<&Segment> {
        self.segment_places.find(addr).map(|i| &self.segments[i])
    }

    #[must_use]
    pub fn section_at(&self, addr: u64) -> Option<&Section> {
        self.section_places.find(addr).map(|i| &self.sections[i])
    }

    pub fn read_vm(&self, addr: u64, len: usize) -> Result<&[u8], MachoError> {
        let bytes = self.segment_at(addr).and_then(|segment| {
            let start = usize::try_from(addr - segment.vmaddr).ok()?;
            segment.content.get(start..start.checked_add(len)?)
        });
        bytes.ok_or_else(|| {
            MachoError::invalid(format!("address {addr:#x} (+{len}) outside segments"))
        })
    }
}
