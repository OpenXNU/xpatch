//! Undoes what the linker of the cache did to the Objective-C data of a library, so that the
//! runtime prepares it like the data of any other file.
use super::file::Cache;
use crate::commands::Commands;
use crate::objc::{
    CATEGORY_SECTIONS, CLASS_SECTIONS, METHOD_SECTION, PROTOCOL_SECTION, SELECTOR_SECTION,
    category, class, class_data, method_list, protocol,
};
use crate::parse::{MachoError, Section};
use std::collections::{BTreeMap, BTreeSet};

const POINTER_BYTES: u64 = 8;
const IMAGE_INFO_SECTION: &str = "__objc_imageinfo";
/// Where the flags are in `__objc_imageinfo`.
const IMAGE_FLAGS: u64 = 4;
/// Categories were already added to the classes, and the cache was prepared for the library.
const PREPARED: u32 = 1 | 1 << 3;
/// Marks a list of lists, with the one of the class and those of its categories.
const LIST_OF_LISTS: u64 = 1;
const LIST_COUNT: u64 = 4;
const LIST_HEADER_BYTES: u64 = 8;
/// An entry has the number of the library in the lower bits, and the offset of the list above.
const LIST_OFFSET_SHIFT: u32 = 16;
/// Where a class has the place of its method cache in the shared cache.
const CLASS_METHOD_CACHE: u64 = 24;
const CLASS_LISTS: [u64; 3] = [class_data::METHODS, class_data::PROTOCOLS, class_data::PROPERTIES];

/// The changes that the original data needs.
#[derive(Default)]
pub(super) struct Restored {
    /// New targets of pointers, which are removed if there is none.
    pub pointers: BTreeMap<u64, Option<u64>>,
    /// Targets of the 32-bit offsets in method lists.
    pub offsets: BTreeMap<u64, u64>,
    /// Strings in common parts of the cache that the lists use.
    pub strings: BTreeSet<u64>,
    /// The pointer in `__objc_selrefs` for each selector.
    pub selectors: BTreeMap<u64, u64>,
    words: BTreeMap<u64, u32>,
}

impl Restored {
    pub fn write(&self, commands: &mut Commands<'_>) {
        let zeros = self.pointers.iter().filter(|(_, target)| target.is_none());
        let zeros = zeros.flat_map(|(&addr, _)| [(addr, 0), (addr + POINTER_BYTES / 2, 0)]);
        for (addr, word) in zeros.chain(self.words.iter().map(|(&addr, &word)| (addr, word))) {
            for segment in &mut commands.segments {
                let start =
                    addr.checked_sub(segment.vmaddr).and_then(|at| usize::try_from(at).ok());
                let bytes = start.and_then(|start| segment.content.get_mut(start..start + 4));
                if let Some(bytes) = bytes {
                    bytes.copy_from_slice(&word.to_le_bytes());
                }
            }
        }
    }
}

struct Restorer<'a> {
    cache: &'a Cache,
    commands: &'a Commands<'a>,
    seen: BTreeSet<u64>,
    out: Restored,
}

fn slots<'a>(sections: &'a [Section], names: &'a [&str]) -> impl Iterator<Item = u64> + 'a {
    let sections = sections.iter().filter(|section| names.contains(&section.sectname.as_str()));
    sections.flat_map(|s| (s.addr..s.addr + s.size).step_by(POINTER_BYTES as usize))
}

impl Cache {
    pub(super) fn restore_objc(&self, commands: &Commands<'_>) -> Result<Restored, MachoError> {
        let mut restorer =
            Restorer { cache: self, commands, seen: BTreeSet::new(), out: Restored::default() };
        let sections = &commands.sections;
        for slot in slots(sections, &[SELECTOR_SECTION]) {
            if let Some(name) = self.pointer(slot)? {
                restorer.out.selectors.insert(name, slot);
            }
        }
        for slot in slots(sections, &CLASS_SECTIONS) {
            restorer.class(slot)?;
        }
        for slot in slots(sections, &CATEGORY_SECTIONS) {
            restorer.category(slot)?;
        }
        for slot in slots(sections, &[PROTOCOL_SECTION]) {
            restorer.protocol(slot)?;
        }
        for section in sections.iter().filter(|section| section.sectname == METHOD_SECTION) {
            restorer.other_methods(section)?;
        }
        for section in sections.iter().filter(|section| section.sectname == IMAGE_INFO_SECTION) {
            let flags = self.word(section.addr + IMAGE_FLAGS)?;
            restorer.out.words.insert(section.addr + IMAGE_FLAGS, flags & !PREPARED);
        }
        Ok(restorer.out)
    }

    pub(super) fn word(&self, addr: u64) -> Result<u32, MachoError> {
        let bytes = self.read(addr, 4)?;
        Ok(bytes.first_chunk().map_or(0, |&bytes| u32::from_le_bytes(bytes)))
    }
}

impl Restorer<'_> {
    fn is_own(&self, addr: u64) -> bool {
        self.commands.segments.iter().any(|s| (s.vmaddr..s.vmaddr + s.vmsize).contains(&addr))
    }

    fn follow(&mut self, slot: u64) -> Result<Option<u64>, MachoError> {
        let target = self.cache.pointer(slot)?.filter(|&target| self.is_own(target));
        Ok(target.filter(|&target| self.seen.insert(target)))
    }

    /// Categories come first, because they have to be known when the lists of classes are split.
    fn category(&mut self, slot: u64) -> Result<(), MachoError> {
        let Some(category) = self.follow(slot)? else {
            return Ok(());
        };
        for methods in category::METHODS {
            self.methods(category + methods)?;
        }
        Ok(())
    }

    fn class(&mut self, slot: u64) -> Result<(), MachoError> {
        let Some(class) = self.follow(slot)? else {
            return Ok(());
        };
        if self.cache.pointer(class + CLASS_METHOD_CACHE)?.is_some() {
            self.out.pointers.insert(class + CLASS_METHOD_CACHE, None);
        }
        if let Some(data) = self.cache.pointer(class + class::DATA)? {
            let data = data & class::DATA_MASK;
            for list in CLASS_LISTS {
                self.split(data + list)?;
            }
            self.methods(data + class_data::METHODS)?;
        }
        self.class(class + class::METACLASS)
    }

    fn protocol(&mut self, slot: u64) -> Result<(), MachoError> {
        let Some(protocol) = self.follow(slot)? else {
            return Ok(());
        };
        for methods in protocol::METHODS {
            self.methods(protocol + methods)?;
        }
        Ok(())
    }

    /// The list of the class itself is the last one, if there is one.
    fn split(&mut self, slot: u64) -> Result<(), MachoError> {
        let Some(lists) = self.cache.pointer(slot)?.filter(|list| list & LIST_OF_LISTS != 0) else {
            return Ok(());
        };
        let lists = lists & !LIST_OF_LISTS;
        let count = u64::from(self.cache.word(lists + LIST_COUNT)?);
        let last = lists + LIST_HEADER_BYTES + count.saturating_sub(1) * POINTER_BYTES;
        let bytes = self.cache.read(last, POINTER_BYTES)?;
        let entry = bytes.first_chunk().map_or(0, |&bytes| i64::from_le_bytes(bytes));
        let list = last.wrapping_add_signed(entry >> LIST_OFFSET_SHIFT);
        let is_from_class = count > 0 && self.is_own(list) && !self.is_in_category(list)?;
        self.out.pointers.insert(slot, is_from_class.then_some(list));
        Ok(())
    }

    fn is_in_category(&self, list: u64) -> Result<bool, MachoError> {
        for slot in slots(&self.commands.sections, &CATEGORY_SECTIONS) {
            let Some(category) = self.cache.pointer(slot)? else {
                continue;
            };
            for field in category::METHODS.into_iter().chain(category::OTHER_LISTS) {
                if self.cache.pointer(category + field)? == Some(list) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    fn methods(&mut self, slot: u64) -> Result<(), MachoError> {
        let list = match self.out.pointers.get(&slot) {
            Some(&list) => list.filter(|&list| self.seen.insert(list)),
            None => self.follow(slot)?,
        };
        list.map_or(Ok(()), |list| self.method_list(list))
    }

    /// Generic classes of Swift are in no list of classes, but their methods are in the section.
    fn other_methods(&mut self, section: &Section) -> Result<(), MachoError> {
        for list in method_list::find_all(section.addr..section.addr + section.size, |addr| {
            self.cache.word(addr)
        })? {
            if self.seen.insert(list) {
                self.method_list(list)?;
            }
        }
        Ok(())
    }

    fn method_list(&mut self, list: u64) -> Result<(), MachoError> {
        let flags = self.cache.word(list)?;
        let prepared =
            method_list::PREPARED | method_list::SHARED_SELECTORS | method_list::SHARED_TYPES;
        self.out.words.insert(list, flags & !prepared);
        if flags & method_list::SHARED_SELECTORS == 0 {
            return Ok(());
        }
        let base = self.cache.selectors;
        let entry_bytes = u64::from(flags & method_list::ENTRY_BYTES_MASK);
        for i in 0..u64::from(self.cache.word(list + method_list::COUNT)?) {
            let name = list + method_list::HEADER_BYTES + i * entry_bytes;
            let types = name + method_list::TYPES;
            let shared = |addr| -> Result<u64, MachoError> {
                let offset = self.cache.word(addr)?.cast_signed();
                Ok(base.wrapping_add_signed(offset.into()))
            };
            let selector = shared(name)?;
            let slot = self.out.selectors.get(&selector).ok_or_else(|| {
                MachoError::invalid(format!("the method at {name:#x} has an unknown selector"))
            })?;
            self.out.offsets.insert(name, *slot);
            if flags & method_list::SHARED_TYPES != 0 {
                let string = shared(types)?;
                self.out.offsets.insert(types, string);
                self.out.strings.insert(string);
            }
        }
        Ok(())
    }
}
