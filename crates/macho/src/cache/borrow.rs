use super::code::{Goal, Outside};
use super::exports::{Import, Imports};
use super::file::Cache;
use crate::commands::{Commands, SELECTOR_STUBS};
use crate::fixups::Fixup;
use crate::lazy::LazyLibrary;
use crate::parse::{MachoError, Section, Segment};
use crate::swift;
use crate::symbols::LAZY_SECTIONS;
use core::ops::Range;
use object::macho::{S_ATTR_PURE_INSTRUCTIONS, S_SYMBOL_STUBS, SECTION_TYPE};
use std::collections::{BTreeMap, BTreeSet};

const POINTER_BYTES: u64 = 8;
/// No library uses this address.
const IMPORT_TABLE: u64 = 1 << 49;
/// Where the name is in a protocol.
const PROTOCOL_NAME: u64 = 8;
const PROTOCOL_LIST: &str = "__objc_protolist";
const MESSAGE_STUB_BYTES: u64 = 16;
/// Parts that are closer to each other become one segment.
const MAX_GAP: u64 = 4 * PAGE_BYTES;
const PAGE_BYTES: u64 = 4096;

fn is_inside(segments: &[Segment], addr: u64) -> bool {
    segments.iter().any(|segment| (segment.vmaddr..segment.vmaddr + segment.vmsize).contains(&addr))
}

/// The bits above are a tag.
const fn without_tag(pointer: u64) -> u64 {
    pointer & (u64::MAX >> 8)
}

/// A segment that is being put together, with the number of the original one.
struct Area {
    addrs: Range<u64>,
    originals: Vec<usize>,
}

/// Code computes the address of a page first and adds the rest later. So everything that is in
/// the same page has to be in the same segment.
fn join_pages(segments: Vec<Segment>, pieces: &BTreeMap<u64, Vec<u8>>) -> Vec<Segment> {
    let area = |start: u64, len: u64, originals| Area {
        addrs: start / PAGE_BYTES * PAGE_BYTES..(start + len).next_multiple_of(PAGE_BYTES),
        originals,
    };
    let originals = segments.iter().enumerate();
    let mut areas: Vec<Area> =
        originals.map(|(i, segment)| area(segment.vmaddr, segment.vmsize, vec![i])).collect();
    areas.extend(pieces.iter().map(|(&start, bytes)| area(start, bytes.len() as u64, vec![])));
    areas.sort_by_key(|area| area.addrs.start);
    let mut joined: Vec<Area> = Vec::new();
    for area in areas {
        match joined.last_mut().filter(|last| {
            let is_new = last.originals.is_empty() && area.originals.is_empty();
            let end = last.addrs.end + if is_new { MAX_GAP } else { 0 };
            area.addrs.start < end
        }) {
            Some(last) => {
                last.addrs.end = last.addrs.end.max(area.addrs.end);
                last.originals.extend(area.originals);
            }
            None => joined.push(area),
        }
    }
    let mut out = Vec::new();
    for (i, Area { addrs, originals }) in joined.into_iter().enumerate() {
        let vmsize = addrs.end - addrs.start;
        let mut content = vec![0; vmsize as usize];
        let mut copy = |start: u64, bytes: &[u8]| {
            let start = (start - addrs.start) as usize;
            content[start..start + bytes.len()].copy_from_slice(bytes);
        };
        let originals: Vec<&Segment> = originals.iter().map(|&index| &segments[index]).collect();
        for segment in &originals {
            copy(segment.vmaddr, &segment.content);
        }
        for (&start, bytes) in pieces.range(addrs.clone()) {
            copy(start, bytes);
        }
        out.push(Segment {
            name: originals
                .first()
                .map_or_else(|| format!("__SHARED_{i}"), |segment| segment.name.clone()),
            vmaddr: addrs.start,
            vmsize,
            fileoff: 0,
            filesize: vmsize,
            writable: originals.iter().any(|segment| segment.writable),
            content,
        });
    }
    out
}

/// Stubs in the cache do not tell which library they belong to, unlike the pointers of a file.
fn add_import_table(
    cache: &Cache,
    segments: &mut Vec<Segment>,
    imports: &Imports,
    outside: &Outside,
) -> Vec<Fixup> {
    let targets: BTreeSet<u64> = outside.jumps.values().filter_map(|goal| goal.target()).collect();
    let used = targets.into_iter().filter_map(|target| cache.import_at(target, imports));
    let slots = (IMPORT_TABLE..).step_by(POINTER_BYTES as usize);
    let fixups: Vec<Fixup> = slots
        .zip(used)
        .map(|(vmaddr, import)| Fixup::Bind {
            vmaddr,
            symbol: import.name,
            addend: 0,
            library: import.library,
        })
        .collect();
    let len = fixups.len() as u64 * POINTER_BYTES;
    if len > 0 {
        segments.push(Segment {
            name: "__IMPORTS".to_string(),
            vmaddr: IMPORT_TABLE,
            vmsize: len,
            fileoff: 0,
            filesize: len,
            writable: false,
            content: vec![0; len as usize],
        });
    }
    fixups
}

/// What the library uses from common parts of the cache.
pub(super) struct Borrowed {
    pub copied_stubs: Vec<u64>,
    pub fixups: Vec<Fixup>,
    /// Pointers and where they lead to, which is nothing that a library offers.
    pub lost_pointers: Vec<(u64, u64)>,
}

impl Outside {
    /// Also returns the stubs of functions without a name, which can only be in the library itself.
    pub(super) fn stubs(
        &self,
        cache: &Cache,
        imports: &Imports,
        exports: &BTreeMap<String, u64>,
    ) -> (BTreeMap<u64, String>, Vec<u64>) {
        let name = |target: u64| {
            let import = cache.import_at(target, imports).map(|import| import.name);
            let own = || exports.iter().find(|&(_, &addr)| addr == target);
            import.or_else(|| Some(own()?.0.clone()))
        };
        let (mut named, mut unnamed) = (BTreeMap::new(), Vec::new());
        for (&addr, goal) in &self.jumps {
            match goal.target().map(name) {
                Some(Some(name)) => _ = named.insert(addr, name),
                Some(None) => unnamed.push(addr),
                None => {}
            }
        }
        (named, unnamed)
    }
}

impl Cache {
    pub(super) fn outside(
        &self,
        commands: &Commands<'_>,
        imports: &Imports,
    ) -> Result<Outside, MachoError> {
        let segments = &commands.segments;
        let is_own = |addr| is_inside(segments, addr);
        let mut stubs = Vec::new();
        for section in &commands.sections {
            if section.flags & SECTION_TYPE == u32::from(S_SYMBOL_STUBS.0) {
                stubs.push(section.addr..section.addr + section.size);
            }
        }
        let is_own_code = |addr| is_own(addr) && !stubs.iter().any(|range| range.contains(&addr));
        let functions = |addr| is_own_code(addr) || self.import_at(addr, imports).is_some();
        let mut out = Outside::default();
        let helpers = commands.sections.iter().filter(|s| LAZY_SECTIONS.contains(&&*s.sectname));
        for section in helpers {
            out.find_pages(&self.read(section.addr, section.size)?, section.addr);
        }
        let is_code = |section: &&Section| section.flags & S_ATTR_PURE_INSTRUCTIONS.0 != 0;
        for section in commands.sections.iter().filter(is_code) {
            let code = self.read(section.addr, section.size)?;
            self.find_outside(&code, section.addr, &is_own, &is_own_code, &functions, &mut out)?;
        }
        let stubs = out.jumps.iter().filter(|&(_, goal)| *goal == Goal::Copy);
        for addr in stubs.map(|(&addr, _)| addr).collect::<Vec<_>>() {
            let code = self.read(addr, MESSAGE_STUB_BYTES)?;
            self.find_outside(&code, addr, &is_own, &is_own_code, &functions, &mut out)?;
        }
        Ok(out)
    }

    fn fixup(
        &self,
        vmaddr: u64,
        target: u64,
        imports: &Imports,
        is_known: &impl Fn(u64) -> bool,
    ) -> Option<Fixup> {
        let place = without_tag(target);
        if is_known(place) && imports.around(place).is_none() {
            return Some(Fixup::Rebase { vmaddr, target });
        }
        let import = imports.around(place).map(|(import, addend)| (import.clone(), addend));
        let (import, addend) = match import {
            Some(import) => import,
            None => match self.own_protocol(place, imports) {
                Some(target) => return Some(Fixup::Rebase { vmaddr, target }),
                None => (self.import_at(place, imports)?, 0),
            },
        };
        let Import { name: symbol, library } = import;
        Some(Fixup::Bind { vmaddr, symbol, addend: addend.cast_signed(), library })
    }

    /// What a pointer that belongs to all libraries leads to.
    pub(super) fn find_target(
        &self,
        segments: &[Segment],
        imports: &Imports,
        slot: u64,
    ) -> Option<Fixup> {
        let target = self.pointer(slot).ok()??;
        self.fixup(slot, target, imports, &|addr| is_inside(segments, addr))
    }

    /// Pointers of other parts of the cache that the data of Swift refers to.
    pub(super) fn swift_references(
        &self,
        commands: &Commands<'_>,
        exports: &BTreeMap<String, u64>,
        functions: &[u64],
    ) -> Result<Vec<u64>, MachoError> {
        let own = &commands.segments;
        let mut fixups = Vec::new();
        for segment in own {
            let pointers = self.pointers(segment.vmaddr..segment.vmaddr + segment.vmsize)?;
            let inside = pointers.into_iter().filter(|&(_, target)| is_inside(own, target));
            fixups.extend(inside.map(|(vmaddr, target)| Fixup::Rebase { vmaddr, target }));
        }
        let found = swift::read(&commands.sections, own, &fixups, exports, functions)?;
        let targets = found.references.values().map(|reference| reference.target);
        Ok(targets.filter(|&target| !is_inside(own, target)).collect())
    }

    /// The protocols of the library, also without a symbol table.
    pub(super) fn listed_protocols(
        &self,
        commands: &Commands<'_>,
    ) -> Result<BTreeMap<String, u64>, MachoError> {
        let mut out = BTreeMap::new();
        for list in commands.sections.iter().filter(|section| section.sectname == PROTOCOL_LIST) {
            for (_, protocol) in self.pointers(list.addr..list.addr + list.size)? {
                if is_inside(&commands.segments, protocol)
                    && let Some(name) = self.protocol_name(protocol)
                {
                    out.insert(name, protocol);
                }
            }
        }
        Ok(out)
    }

    fn protocol_name(&self, protocol: u64) -> Option<String> {
        let mut name = self.string(self.pointer(protocol + PROTOCOL_NAME).ok()??).ok()?;
        name.pop();
        String::from_utf8(name).ok()
    }

    /// All libraries use the same copy of a protocol, but each of them also has its own.
    fn own_protocol(&self, addr: u64, imports: &Imports) -> Option<u64> {
        imports.protocols.get(&self.protocol_name(addr)?).copied()
    }

    /// Adds copies of the used pointers, strings and stubs to the segments of the library.
    pub(super) fn borrow(
        &self,
        commands: &mut Commands<'_>,
        imports: &Imports,
        outside: &Outside,
        lazy_libraries: &[LazyLibrary],
        changed: &BTreeMap<u64, Option<u64>>,
    ) -> Result<Borrowed, MachoError> {
        let own = &commands.segments;
        let own_range = |segment: &Segment| segment.vmaddr..segment.vmaddr + segment.vmsize;
        let mut fixups = Vec::new();
        for segment in own {
            fixups.extend(self.pointers(own_range(segment))?);
        }
        fixups.retain_mut(|(vmaddr, target)| match changed.get(vmaddr) {
            Some(Some(new)) => {
                *target = *new;
                true
            }
            Some(None) => false,
            None => true,
        });
        // The new file loads these libraries itself.
        let lazy = lazy_libraries.iter().map(|library| {
            library.pointers..library.pointers + library.names.len() as u64 * POINTER_BYTES
        });
        let lazy: Vec<_> = lazy.collect();
        fixups.retain(|(vmaddr, _)| !lazy.iter().any(|range| range.contains(vmaddr)));
        let mut known: Vec<Range<u64>> = own.iter().map(own_range).collect();
        let mut pieces = BTreeMap::new();
        let mut addresses = outside.addresses.clone();
        addresses.extend(fixups.iter().map(|&(_, target)| without_tag(target)).filter(|&target| {
            !is_inside(own, target) && self.is_data(target) && !self.belongs_to_library(target)
        }));
        for addr in addresses {
            if self.is_data(addr) {
                let used = self.pointer(addr)?.filter(|&target| {
                    let target = without_tag(target);
                    imports.around(target).is_some()
                        || is_inside(own, target)
                        || self.import_at(target, imports).is_some()
                });
                if let Some(target) = used {
                    pieces.insert(addr, vec![0; POINTER_BYTES as usize]);
                    fixups.push((addr, target));
                } else if self.is_null(addr)? {
                    pieces.insert(addr, vec![0; POINTER_BYTES as usize]);
                }
            } else if self.is_constant(addr) {
                pieces.insert(addr, self.string(addr)?);
            }
        }
        for &(_, target) in &fixups {
            let target = without_tag(target);
            if is_inside(own, target) {
                continue;
            }
            if self.is_constant(target) || self.is_empty_string(target, imports)? {
                pieces.insert(target, self.string(target)?);
            }
        }
        let stubs = outside.jumps.iter().filter(|&(_, goal)| *goal == Goal::Copy);
        let copied_stubs: Vec<u64> = stubs.map(|(&addr, _)| addr).collect();
        for &addr in &copied_stubs {
            pieces.insert(addr, self.read(addr, MESSAGE_STUB_BYTES)?);
        }
        known.extend(pieces.iter().map(|(&start, bytes)| start..start + bytes.len() as u64));
        known.sort_by_key(|range| range.start);
        let is_known = |addr: u64| {
            let next = known.partition_point(|range| range.start <= addr);
            next.checked_sub(1).is_some_and(|index| known[index].contains(&addr))
        };
        commands.segments = join_pages(std::mem::take(&mut commands.segments), &pieces);
        commands.sections.extend(copied_stubs.iter().map(|&addr| Section {
            segname: String::new(),
            sectname: SELECTOR_STUBS.to_string(),
            addr,
            size: MESSAGE_STUB_BYTES,
            align: 4,
            offset: 0,
            flags: S_ATTR_PURE_INSTRUCTIONS.0,
            reserved1: 0,
            reserved2: 0,
        }));
        let (mut found, mut lost_pointers) = (Vec::new(), Vec::new());
        for (vmaddr, target) in fixups {
            match self.fixup(vmaddr, target, imports, &is_known) {
                Some(fixup) => found.push(fixup),
                None => lost_pointers.push((vmaddr, without_tag(target))),
            }
        }
        let mut fixups = found;
        fixups.extend(add_import_table(self, &mut commands.segments, imports, outside));
        Ok(Borrowed { copied_stubs, fixups, lost_pointers })
    }
}
