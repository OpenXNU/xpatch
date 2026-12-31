use super::SEG_TEXT;
use crate::fixups::Fixup;
use crate::parse::{MachoError, Section, Segment};
use std::collections::{BTreeMap, BTreeSet};

const INDIRECT: u32 = 1;
/// The low bits of some references are flags.
const TAG_BITS: u32 = 3;
pub(super) const WORD: u64 = 4;

/// A 32-bit distance from its own address to the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reference {
    pub target: u64,
    pub tag: u32,
}

pub(super) struct References<'a> {
    segments: &'a [Segment],
    pointers: BTreeMap<u64, u64>,
    pub found: BTreeMap<u64, Reference>,
    seen: BTreeSet<u64>,
}

impl<'a> References<'a> {
    pub fn new(segments: &'a [Segment], fixups: &[Fixup]) -> Self {
        let pointers = fixups.iter().filter_map(|fixup| match fixup {
            Fixup::Rebase { vmaddr, target } => Some((*vmaddr, *target)),
            Fixup::Bind { .. } => None,
        });
        Self {
            segments,
            pointers: pointers.collect(),
            found: BTreeMap::new(),
            seen: BTreeSet::new(),
        }
    }

    pub fn pointer(&self, slot: u64) -> Option<u64> {
        self.pointers.get(&slot).copied()
    }

    pub fn slice(&self, addr: u64, bytes: usize) -> Option<&[u8]> {
        let mut segments = self.segments.iter();
        let segment = segments.find(|s| (s.vmaddr..s.vmaddr + s.vmsize).contains(&addr))?;
        let start = usize::try_from(addr - segment.vmaddr).ok()?;
        segment.content.get(start..start.checked_add(bytes)?)
    }

    /// Returns true if nothing was read from this address before.
    pub fn is_new(&mut self, addr: u64) -> bool {
        self.seen.insert(addr)
    }

    pub fn bytes<const N: usize>(&self, addr: u64) -> Result<[u8; N], MachoError> {
        let mut segments = self.segments.iter();
        let segment = segments.find(|s| (s.vmaddr..s.vmaddr + s.vmsize).contains(&addr));
        let bytes = segment.and_then(|segment| {
            let start = usize::try_from(addr - segment.vmaddr).ok()?;
            segment.content.get(start..)?.first_chunk()
        });
        bytes.copied().ok_or_else(|| {
            MachoError::invalid(format!("Swift metadata outside segments: {addr:#x}"))
        })
    }

    pub fn word(&self, addr: u64) -> Result<u32, MachoError> {
        Ok(u32::from_le_bytes(self.bytes(addr)?))
    }

    pub fn half(&self, addr: u64) -> Result<u16, MachoError> {
        Ok(u16::from_le_bytes(self.bytes(addr)?))
    }

    pub fn is_data(&self, addr: u64) -> bool {
        let mut segments = self.segments.iter();
        segments.any(|s| s.name != SEG_TEXT && (s.vmaddr..s.vmaddr + s.vmsize).contains(&addr))
    }

    pub fn peek(&self, addr: u64) -> Result<Option<u64>, MachoError> {
        let distance = self.word(addr)?.cast_signed();
        Ok((distance != 0).then(|| addr.wrapping_add_signed(distance.into())))
    }

    pub fn direct(&mut self, addr: u64) -> Result<Option<u64>, MachoError> {
        self.tagged(addr, 0)
    }

    /// The target is in a pointer if the lowest bit is set. Returns nothing if it is imported.
    pub fn indirectable(&mut self, addr: u64) -> Result<Option<u64>, MachoError> {
        self.follow(addr, INDIRECT)
    }

    /// Like `indirectable`, with another flag in the second bit.
    pub fn indirectable_with_flag(&mut self, addr: u64) -> Result<Option<u64>, MachoError> {
        self.follow(addr, TAG_BITS)
    }

    /// The target is always in a pointer.
    pub fn indirect(&mut self, addr: u64) -> Result<Option<u64>, MachoError> {
        let slot = self.direct(addr)?;
        Ok(slot.and_then(|slot| self.pointers.get(&slot).copied()))
    }

    fn follow(&mut self, addr: u64, mask: u32) -> Result<Option<u64>, MachoError> {
        let target = self.tagged(addr, mask)?;
        if self.word(addr)? & INDIRECT == 0 {
            return Ok(target);
        }
        Ok(target.and_then(|slot| self.pointers.get(&slot).copied()))
    }

    fn tagged(&mut self, addr: u64, mask: u32) -> Result<Option<u64>, MachoError> {
        let value = self.word(addr)?;
        let tag = value & mask;
        let distance = (value & !mask).cast_signed();
        if distance == 0 {
            return Ok(None);
        }
        let target = addr.wrapping_add_signed(distance.into());
        self.found.insert(addr, Reference { target, tag });
        Ok(Some(target))
    }
}

pub(super) fn section_words(section: &Section) -> impl Iterator<Item = u64> + use<> {
    (section.addr..section.addr + section.size).step_by(WORD as usize)
}
