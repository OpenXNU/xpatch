use crate::Fixup;
use crate::parse::{MachoError, Section, Segment};
use std::collections::{BTreeMap, BTreeSet};

const POINTER_BYTES: u64 = 8;
const RELATIVE_BYTES: u64 = 4;
pub(crate) const SELECTOR_SECTION: &str = "__objc_selrefs";
pub(crate) const CLASS_SECTIONS: [&str; 2] = ["__objc_classlist", "__objc_nlclslist"];
pub(crate) const CATEGORY_SECTIONS: [&str; 3] =
    ["__objc_catlist", "__objc_nlcatlist", "__objc_catlist2"];
pub(crate) const PROTOCOL_SECTION: &str = "__objc_protolist";
pub(crate) const METHOD_SECTION: &str = "__objc_methlist";

pub(crate) mod class {
    pub const METACLASS: u64 = 0;
    pub const DATA: u64 = 32;
    /// The lower bits of the pointer to the data are flags.
    pub const DATA_MASK: u64 = !7;
}
pub(crate) mod class_data {
    pub const METHODS: u64 = 32;
    pub const PROTOCOLS: u64 = 40;
    pub const PROPERTIES: u64 = 64;
}
pub(crate) mod category {
    pub const METHODS: [u64; 2] = [16, 24];
    pub const PROTOCOLS: u64 = 32;
    /// Protocols and properties.
    pub const OTHER_LISTS: [u64; 3] = [32, 40, 48];
}
pub(crate) mod protocol {
    pub const PROTOCOLS: u64 = 16;
    pub const METHODS: [u64; 4] = [24, 32, 40, 48];
}
pub(crate) mod method_list {
    use super::{MachoError, RELATIVE_BYTES};
    use std::ops::Range;

    pub const COUNT: u64 = 4;
    pub const HEADER_BYTES: u64 = 8;
    /// Where an entry with offsets has the one of its types.
    pub const TYPES: u64 = 4;
    /// The list has 32-bit offsets instead of pointers.
    pub const RELATIVE: u32 = 1 << 31;
    pub const ENTRY_BYTES_MASK: u32 = 0xfffc;
    /// The selectors are unique and the list is sorted.
    pub const PREPARED: u32 = 3;
    /// In the shared cache, offsets of names start at the first selector instead of the entry.
    pub const SHARED_SELECTORS: u32 = 1 << 30;
    /// The same for the types.
    pub const SHARED_TYPES: u32 = 1 << 29;

    /// Finds the lists in a section, which has nothing else.
    pub fn find_all(
        addresses: Range<u64>,
        word: impl Fn(u64) -> Result<u32, MachoError>,
    ) -> Result<Vec<u64>, MachoError> {
        let (mut lists, mut addr) = (Vec::new(), addresses.start);
        while addr + HEADER_BYTES <= addresses.end {
            let entry_bytes = u64::from(word(addr)? & ENTRY_BYTES_MASK);
            if entry_bytes == 0 {
                addr += RELATIVE_BYTES;
                continue;
            }
            lists.push(addr);
            addr += HEADER_BYTES + u64::from(word(addr + COUNT)?) * entry_bytes;
        }
        Ok(lists)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Send {
    ToObject,
    ToSuper,
}

impl Send {
    pub const ALL: [Self; 2] = [Self::ToObject, Self::ToSuper];

    #[must_use]
    pub const fn symbol(self) -> &'static str {
        match self {
            Self::ToObject => "objc_msgSend",
            Self::ToSuper => "objc_msgSendSuper2",
        }
    }

    #[must_use]
    pub fn from_symbol(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|send| send.symbol() == name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Method {
    pub selector: String,
    pub types: String,
    pub function: Option<u64>,
}

#[derive(Debug, Clone, Default)]
pub struct ObjC {
    pub selectors: BTreeMap<u64, String>,
    pub methods: Vec<Method>,
    pub relative_pointers: BTreeMap<u64, u64>,
    pub send_pointers: BTreeMap<u64, Send>,
    /// Address that stands for a call with this selector, if its types are known. No code is there.
    pub typed_sends: BTreeMap<(Send, String), u64>,
    pub send_variants: Vec<SendVariant>,
    /// Selectors whose address is in the code. The value is the pointer that has to be used.
    pub direct_selectors: BTreeMap<u64, u64>,
}

/// The types that a method can have if other classes use its selector for other types.
#[derive(Debug, Clone)]
pub struct SendVariant {
    pub selector: String,
    pub types: String,
    /// Addresses like the ones in `typed_sends`.
    pub to_object: u64,
    pub to_super: u64,
}

struct Reader<'a> {
    segments: &'a [Segment],
    pointers: BTreeMap<u64, u64>,
    seen: BTreeSet<u64>,
    /// Targets of offsets that are not next to them.
    offsets: &'a BTreeMap<u64, u64>,
    out: ObjC,
}

impl ObjC {
    pub(crate) fn read(
        sections: &[Section],
        segments: &[Segment],
        fixups: &[Fixup],
        offsets: &BTreeMap<u64, u64>,
    ) -> Result<Self, MachoError> {
        let mut reader = Reader {
            offsets,
            segments,
            pointers: BTreeMap::new(),
            seen: BTreeSet::new(),
            out: Self::default(),
        };
        for fixup in fixups {
            match fixup {
                Fixup::Rebase { vmaddr, target } => {
                    reader.pointers.insert(*vmaddr, *target);
                }
                Fixup::Bind { vmaddr, symbol, .. } => {
                    if let Some(send) = Send::from_symbol(symbol) {
                        reader.out.send_pointers.insert(*vmaddr, send);
                    }
                }
            }
        }
        let listed = |names: &[&str]| -> Vec<u64> {
            sections
                .iter()
                .filter(|section| names.contains(&section.sectname.as_str()))
                .flat_map(|s| (s.addr..s.addr + s.size).step_by(POINTER_BYTES as usize))
                .collect()
        };
        for slot in listed(&[SELECTOR_SECTION]) {
            if let Some(&name) = reader.pointers.get(&slot) {
                let name = reader.string(name)?;
                reader.out.selectors.insert(slot, name);
            }
        }
        for slot in listed(&CLASS_SECTIONS) {
            reader.class(slot)?;
        }
        for slot in listed(&CATEGORY_SECTIONS) {
            reader.category(slot)?;
        }
        for slot in listed(&[PROTOCOL_SECTION]) {
            reader.protocol(slot)?;
        }
        for section in sections.iter().filter(|section| section.sectname == METHOD_SECTION) {
            let word = |addr| reader.bytes(addr).map(u32::from_le_bytes);
            for list in method_list::find_all(section.addr..section.addr + section.size, word)? {
                if reader.seen.insert(list) {
                    reader.method_list(list)?;
                }
            }
        }
        Ok(reader.out)
    }
}

impl Reader<'_> {
    fn follow(&mut self, slot: u64) -> Option<u64> {
        let target = *self.pointers.get(&slot)?;
        self.seen.insert(target).then_some(target)
    }

    fn class(&mut self, slot: u64) -> Result<(), MachoError> {
        let Some(class) = self.follow(slot) else {
            return Ok(());
        };
        if let Some(&data) = self.pointers.get(&(class + class::DATA)) {
            let data = data & class::DATA_MASK;
            self.methods(data + class_data::METHODS)?;
            self.protocols(data + class_data::PROTOCOLS)?;
        }
        self.class(class + class::METACLASS)
    }

    fn category(&mut self, slot: u64) -> Result<(), MachoError> {
        let Some(category) = self.follow(slot) else {
            return Ok(());
        };
        for methods in category::METHODS {
            self.methods(category + methods)?;
        }
        self.protocols(category + category::PROTOCOLS)
    }

    fn protocols(&mut self, slot: u64) -> Result<(), MachoError> {
        let Some(list) = self.follow(slot) else {
            return Ok(());
        };
        let count = u64::from_le_bytes(self.bytes(list)?);
        for i in 1..=count {
            // The list ends early if the count is wrong.
            let slot = list.saturating_add(i.saturating_mul(POINTER_BYTES));
            self.bytes::<{ POINTER_BYTES as usize }>(slot)?;
            self.protocol(slot)?;
        }
        Ok(())
    }

    fn protocol(&mut self, slot: u64) -> Result<(), MachoError> {
        let Some(protocol) = self.follow(slot) else {
            return Ok(());
        };
        for methods in protocol::METHODS {
            self.methods(protocol + methods)?;
        }
        self.protocols(protocol + protocol::PROTOCOLS)
    }

    fn methods(&mut self, slot: u64) -> Result<(), MachoError> {
        self.follow(slot).map_or(Ok(()), |list| self.method_list(list))
    }

    fn method_list(&mut self, list: u64) -> Result<(), MachoError> {
        let flags = u32::from_le_bytes(self.bytes(list)?);
        let count = u32::from_le_bytes(self.bytes(list + method_list::COUNT)?);
        let is_relative = flags & method_list::RELATIVE != 0;
        let field_bytes = if is_relative { RELATIVE_BYTES } else { POINTER_BYTES };
        let entry_bytes = u64::from(flags & method_list::ENTRY_BYTES_MASK);
        if entry_bytes < 3 * field_bytes {
            return Err(MachoError::invalid(format!("unknown kind of method list at {list:#x}")));
        }
        for i in 0..u64::from(count) {
            let entry = list + method_list::HEADER_BYTES + i * entry_bytes;
            let mut fields = [None; 3];
            for (field, slot) in fields.iter_mut().zip((entry..).step_by(field_bytes as usize)) {
                *field = if is_relative {
                    self.relative(slot)?
                } else {
                    self.pointers.get(&slot).copied()
                };
            }
            let [name, types, function] = fields;
            let name = name.ok_or_else(|| MachoError::invalid("method without a name"))?;
            let selector = match self.out.selectors.get(&name) {
                Some(selector) if is_relative => selector.clone(),
                _ => self.string(name)?,
            };
            let types = types.map(|types| self.string(types)).transpose()?.unwrap_or_default();
            self.out.methods.push(Method { selector, types, function });
        }
        Ok(())
    }

    fn relative(&mut self, addr: u64) -> Result<Option<u64>, MachoError> {
        let target = match self.offsets.get(&addr) {
            Some(&target) => target,
            None => match i32::from_le_bytes(self.bytes(addr)?) {
                0 => return Ok(None),
                offset => addr.wrapping_add_signed(offset.into()),
            },
        };
        self.out.relative_pointers.insert(addr, target);
        Ok(Some(target))
    }

    fn string(&self, addr: u64) -> Result<String, MachoError> {
        let bytes = self.content(addr)?;
        let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
        Ok(String::from_utf8_lossy(&bytes[..end]).into_owned())
    }

    fn bytes<const N: usize>(&self, addr: u64) -> Result<[u8; N], MachoError> {
        self.content(addr)?
            .first_chunk()
            .copied()
            .ok_or_else(|| MachoError::invalid("Objective-C data outside the segments"))
    }

    fn content(&self, addr: u64) -> Result<&[u8], MachoError> {
        self.segments
            .iter()
            .find(|segment| (segment.vmaddr..segment.vmaddr + segment.vmsize).contains(&addr))
            .and_then(|segment| segment.content.get(usize::try_from(addr - segment.vmaddr).ok()?..))
            .ok_or_else(|| MachoError::invalid("Objective-C data outside the segments"))
    }
}

#[cfg(test)]
mod tests {
    use super::{MachoError, method_list};

    #[test]
    fn finds_method_lists_between_padding() {
        let words = [0x8000_000c, 1, 10, 20, 30, 0, 24, 0];
        let word = |addr: u64| {
            let word = words.get(usize::try_from(addr / 4).unwrap()).copied();
            word.ok_or_else(|| MachoError::invalid("outside of the section"))
        };
        assert_eq!(method_list::find_all(0..32, word).unwrap(), [0, 24]);
    }
}
