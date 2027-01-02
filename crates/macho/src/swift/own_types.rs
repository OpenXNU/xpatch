//! Reads the layout of the types in a library from their descriptors, see `Metadata.h` and
//! `Reflection/Records.h` in the Swift repository.
use super::contexts::{CLASS, ENUM, IS_GENERIC, KIND, PROTOCOL, STRUCT, TYPE_FLAGS_SHIFT};
use super::mangling::{self, Kind, Layout, Type};
use super::names::name_length;
use super::references::{References, WORD};
use super::{DISPATCH_SUFFIX, MANGLED_PREFIX};
use crate::fixups::Fixup;
use crate::parse::Image;
use arm64::{PhysReg, RegSet};
use std::cell::RefCell;
use std::collections::BTreeMap;

const DESCRIPTOR: &str = "Mn";
const PROTOCOL_DESCRIPTOR: &str = "Mp";
const METADATA: &str = "N";
const GETTER: &str = "vg";
const PROPERTY: &str = "MV";
/// Libraries export a symbol for each case of an enum that they can still change.
const ENUM_CASE: &str = "WC";
pub(super) const SELF: PhysReg = PhysReg::Gp(20);
const ARGS: RegSet = RegSet::gp(0..=7).union(RegSet::vec(0..=7));

const FIELDS: u64 = 4 * WORD;
const COUNTS: u64 = 5 * WORD;
const PAYLOAD_CASES: u32 = 0x00ff_ffff;
const FIELD_COUNT: u64 = 3 * WORD;
const FIELD_LIST: u64 = 4 * WORD;
const FIELD_BYTES: u64 = 3 * WORD;
/// The value of an `indirect` case is in an object.
const IS_INDIRECT_CASE: u32 = 1;
const HAS_NO_CLASS_CONSTRAINT: u32 = 1;

/// The pointer to the value witnesses is before the address of the metadata.
const WITNESSES_BEFORE: u64 = 8;
const SIZE: u64 = 64;
const FLAGS: u64 = 80;
const UNUSED_VALUES: u64 = 84;
const ALIGN_MASK: u32 = 0xff;

#[derive(Default)]
pub(super) struct OwnTypes<'a> {
    refs: Option<References<'a>>,
    exports: Option<&'a BTreeMap<String, u64>>,
    imports: BTreeMap<u64, &'a str>,
    descriptors: BTreeMap<String, u64>,
    symbols: BTreeMap<u64, &'a str>,
    /// Whether the size of public types can change in later versions.
    can_change: Option<bool>,
    /// Types that can change, or cannot, although others in the library can.
    seen_changing: BTreeMap<String, bool>,
    /// The types that were already read. One that is not complete yet has no layout: a type can
    /// only contain itself behind a pointer, for example in an array.
    known: RefCell<BTreeMap<u64, Type>>,
}

impl<'a> OwnTypes<'a> {
    /// `inputs` tells which registers a function reads before it writes them.
    pub fn new(image: &'a Image, inputs: impl Fn(u64) -> RegSet) -> Self {
        let imports = image.fixups.iter().filter_map(|fixup| match fixup {
            Fixup::Bind { vmaddr, symbol, .. } => Some((*vmaddr, symbol.as_str())),
            Fixup::Rebase { .. } => None,
        });
        let mut out = Self {
            refs: Some(References::new(&image.segments, &image.fixups)),
            exports: Some(&image.exports),
            imports: imports.collect(),
            ..Self::default()
        };
        let names = || image.exports.iter().filter(|(name, _)| name.starts_with(MANGLED_PREFIX));
        for (name, &addr) in names() {
            if let Some((symbol, ty)) = out.described(name)
                && let Some(path) = ty.path
            {
                out.descriptors.insert(path, addr);
                out.symbols.insert(addr, symbol);
                out.known.take();
            }
        }
        out.can_change = out.find_can_change(image);
        out.known.take();
        if out.can_change != Some(false) {
            for (name, &addr) in names() {
                if let Some(text) = name[MANGLED_PREFIX.len()..].strip_suffix(GETTER)
                    && let Some((owner, property)) =
                        mangling::owner_of_property(text.as_bytes(), &out)
                {
                    let inputs = inputs(addr);
                    // The value of the only field is already in the right registers.
                    let is_known = inputs.contains(SELF) || !(inputs & ARGS).is_empty();
                    if is_known || out.has_field(&owner, &property) {
                        out.seen_changing.insert(owner, inputs.contains(SELF));
                        out.known.take();
                    }
                }
            }
        }
        out
    }

    /// The type of the descriptor with this name, and the name without its suffix.
    fn described<'b>(&self, name: &'b str) -> Option<(&'b str, Type)> {
        // The names of protocols do not contain that they are protocols.
        let (symbol, kind) = match name.strip_suffix(PROTOCOL_DESCRIPTOR) {
            Some(symbol) => (symbol, "P"),
            None => (name.strip_suffix(DESCRIPTOR)?, ""),
        };
        let text = format!("{}{kind}", symbol.strip_prefix(MANGLED_PREFIX)?);
        Some((symbol, mangling::read_type(text.as_bytes(), 0, self)?))
    }

    fn find_can_change(&self, image: &Image) -> Option<bool> {
        let mut found = None;
        for (name, &addr) in &image.exports {
            if !name.starts_with(MANGLED_PREFIX) {
                continue;
            }
            if name.ends_with(ENUM_CASE) || name.ends_with(DISPATCH_SUFFIX) {
                return Some(true);
            }
            // Other code can access the fields directly if this has no information.
            if name.ends_with(PROPERTY) && self.word(addr) == Some(0) {
                found = Some(false);
            }
        }
        found
    }

    fn word(&self, addr: u64) -> Option<u32> {
        self.refs.as_ref()?.word(addr).ok()
    }

    fn follow(&self, addr: u64) -> Option<u64> {
        self.refs.as_ref()?.peek(addr).ok()?
    }

    pub fn find(&self, path: &str, kind: Kind) -> Type {
        let own = self.descriptors.get(path).and_then(|&descriptor| self.at(descriptor));
        own.unwrap_or_else(|| Type::nominal(kind))
    }

    pub fn is_empty_struct(&self, path: &str) -> bool {
        let count = self.descriptors.get(path).and_then(|&descriptor| {
            (self.word(descriptor)? & KIND == STRUCT).then(|| self.word(descriptor + COUNTS))?
        });
        count == Some(0)
    }

    pub fn is_class_bound(&self, path: &str) -> Option<bool> {
        let flags = self.word(*self.descriptors.get(path)?)?;
        (flags & KIND == PROTOCOL)
            .then_some(flags >> TYPE_FLAGS_SHIFT & HAS_NO_CLASS_CONSTRAINT == 0)
    }

    pub fn imported(&self, slot: u64) -> Option<Type> {
        if let Some(target) = self.refs.as_ref()?.pointer(slot) {
            return self.at(target);
        }
        Some(self.described(self.imports.get(&slot)?)?.1)
    }

    /// The type with this descriptor.
    pub fn at(&self, descriptor: u64) -> Option<Type> {
        if let Some(ty) = self.known.borrow().get(&descriptor) {
            return Some(ty.clone());
        }
        let flags = self.word(descriptor)?;
        let kind = match flags & KIND {
            PROTOCOL => Kind::Protocol,
            CLASS => Kind::Class,
            STRUCT | ENUM => Kind::Value,
            _ => return None,
        };
        let path = self.descriptors.iter().find(|&(_, &addr)| addr == descriptor);
        let path = path.map(|(path, _)| path.clone());
        let mut ty = Type::nominal(kind).named(path.clone());
        self.known.borrow_mut().insert(descriptor, ty.clone());
        if matches!(ty.kind, Kind::Value) {
            ty = Type::value(self.layout(descriptor, flags, path.as_deref())).named(path);
            ty.is_maybe_generic = flags & IS_GENERIC != 0;
            self.known.borrow_mut().insert(descriptor, ty.clone());
        }
        Some(ty)
    }

    fn layout(&self, descriptor: u64, flags: u32, path: Option<&str>) -> Option<Layout> {
        if flags & IS_GENERIC != 0 {
            return None;
        }
        let symbol = self.symbols.get(&descriptor);
        let is_enum = flags & KIND == ENUM;
        if let Some(symbol) = symbol
            && self.can_change != Some(false)
        {
            let changes = if is_enum {
                self.has_case_symbol(symbol)
            } else {
                *self.seen_changing.get(path?)?
            };
            if changes && is_enum {
                return Some(Layout::address());
            } else if changes {
                // Methods of large structs get them as pointers too.
                let layout = self.struct_layout(descriptor);
                let is_maybe_large = layout.is_none_or(|layout| layout.is_indirect());
                let mut address = Layout::address();
                address.is_maybe_large = is_maybe_large;
                return Some(address);
            }
        }
        if is_enum {
            self.enum_layout(descriptor, symbol.copied())
        } else {
            self.struct_layout(descriptor)
        }
    }

    fn struct_layout(&self, descriptor: u64) -> Option<Layout> {
        let count = self.word(descriptor + COUNTS)?;
        Some(Layout::of_struct(self.fields(descriptor, count)?))
    }

    fn has_case_symbol(&self, symbol: &str) -> bool {
        let exports =
            self.exports.into_iter().flat_map(|exports| exports.range(symbol.to_owned()..));
        let mut own = exports.take_while(|(name, _)| name.starts_with(symbol));
        own.any(|(name, _)| name.ends_with(ENUM_CASE))
    }

    fn has_field(&self, path: &str, field: &str) -> bool {
        let descriptor = self.descriptors.get(path).copied();
        // Other kinds of types have something else in the place of the number of fields.
        let is_struct = |&addr: &u64| self.word(addr).is_some_and(|flags| flags & KIND == STRUCT);
        let Some(descriptor) = descriptor.filter(is_struct) else {
            return false;
        };
        let Some(list) = self.follow(descriptor + FIELDS) else {
            return false;
        };
        let count = self.word(descriptor + COUNTS).unwrap_or_default();
        (0..count.into()).any(|i| {
            let name = self.follow(list + FIELD_LIST + i * FIELD_BYTES + 2 * WORD);
            let text = name.and_then(|name| self.refs.as_ref()?.slice(name, field.len() + 1));
            text.is_some_and(|text| text.split_last() == Some((&0, field.as_bytes())))
        })
    }

    /// The types of the fields of a struct or the cases of an enum.
    fn fields(&self, descriptor: u64, count: u32) -> Option<Vec<Layout>> {
        let list = self.follow(descriptor + FIELDS)?;
        (self.word(list + FIELD_COUNT)? == count).then_some(())?;
        let mut layouts = Vec::new();
        for i in 0..count.into() {
            let record = list + FIELD_LIST + i * FIELD_BYTES;
            if self.word(record)? & IS_INDIRECT_CASE != 0 {
                layouts.push(Layout::pointers(1));
            } else if let Some(name) = self.follow(record + WORD) {
                let refs = self.refs.as_ref()?;
                let text = refs.slice(name, name_length(refs, name).ok()?)?;
                layouts.push(mangling::read_type(text, name, self)?.layout()?);
            }
        }
        Some(layouts)
    }

    fn enum_layout(&self, descriptor: u64, symbol: Option<&str>) -> Option<Layout> {
        let with_payload = self.word(descriptor + COUNTS)? & PAYLOAD_CASES;
        let empty = self.word(descriptor + COUNTS + WORD)?;
        if with_payload == 0 {
            let bytes = match empty {
                0..=1 => 0,
                2..=0x100 => 1,
                0x101..=0x1_0000 => 2,
                _ => 4,
            };
            let values = 1_u32.checked_shl(bytes * u8::BITS).unwrap_or(u32::MAX);
            let unused = if bytes == 0 { 0 } else { values.saturating_sub(empty) };
            return Some(Layout::of_enum(bytes, bytes.max(1), unused));
        }
        let cases = Layout::of_struct(self.fields(descriptor, with_payload + empty)?);
        if cases.is_address || with_payload + empty == 1 {
            return Some(cases);
        }
        let metadata = *self.exports?.get(&format!("{}{METADATA}", symbol?))?;
        let witnesses = self.refs.as_ref()?.pointer(metadata - WITNESSES_BEFORE)?;
        let align = (self.word(witnesses + FLAGS)? & ALIGN_MASK) + 1;
        let size = self.word(witnesses + SIZE)?;
        Some(Layout::of_enum(size, align, self.word(witnesses + UNUSED_VALUES)?))
    }
}
