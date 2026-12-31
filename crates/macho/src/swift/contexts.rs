use super::Metadata;
use super::references::WORD;
use crate::parse::MachoError;

pub(super) const KIND: u32 = 0x1f;
const EXTENSION: u32 = 1;
const ANONYMOUS: u32 = 2;
pub(super) const PROTOCOL: u32 = 3;
const OPAQUE_TYPE: u32 = 4;
pub(super) const CLASS: u32 = 16;
pub(super) const STRUCT: u32 = 17;
pub(super) const ENUM: u32 = 18;

const HAS_INVERTIBLE_PROTOCOLS: u32 = 0x20;
pub(super) const IS_GENERIC: u32 = 0x80;
pub(super) const TYPE_FLAGS_SHIFT: u32 = 16;
const ANONYMOUS_HAS_NAME: u32 = 1;

const INITIALIZATION: u32 = 3;
const SINGLETON: u32 = 1;
const FOREIGN: u32 = 2;
const HAS_SPECIAL_METADATA: u32 = 1 << 3;
const HAS_DEFAULT_OVERRIDES: u32 = 1 << 6;
const HAS_RESILIENT_SUPERCLASS: u32 = 1 << 13;
const HAS_OVERRIDES: u32 = 1 << 14;
const HAS_VTABLE: u32 = 1 << 15;
const HAS_RESILIENT_STUB: u32 = 1;

const HEADER_BYTES: u64 = 2 * WORD;
const PROTOCOL_BYTES: u64 = 24;
const CLASS_BYTES: u64 = 44;
const VALUE_BYTES: u64 = 28;
const EXTRA_CLASS_FLAGS: u64 = 28;

impl Metadata<'_> {
    pub(super) fn read_context(&mut self, start: u64) -> Result<(), MachoError> {
        if !self.refs.is_new(start) {
            return Ok(());
        }
        let flags = self.refs.word(start)?;
        if let Some(parent) = self.refs.indirectable(start + WORD)? {
            self.read_context(parent)?;
        }
        let at = start + HEADER_BYTES;
        match flags & KIND {
            EXTENSION => {
                self.refs.direct(at)?;
                self.read_generics_if(flags, at + WORD)?;
            }
            ANONYMOUS => {
                let at = self.read_generics_if(flags, at)?;
                if flags >> TYPE_FLAGS_SHIFT & ANONYMOUS_HAS_NAME != 0 {
                    self.refs.direct(at)?;
                }
            }
            PROTOCOL => self.read_protocol(start)?,
            OPAQUE_TYPE => {
                let at = self.read_generics_if(flags, at)?;
                self.read_list(at, flags >> TYPE_FLAGS_SHIFT, 1)?;
            }
            CLASS..=ENUM => self.read_type(start, flags)?,
            _ => {
                self.refs.direct(at)?;
            }
        }
        Ok(())
    }

    fn read_generics_if(&mut self, flags: u32, at: u64) -> Result<u64, MachoError> {
        if flags & IS_GENERIC == 0 { Ok(at) } else { self.read_generics(at) }
    }

    fn read_protocol(&mut self, start: u64) -> Result<(), MachoError> {
        self.refs.direct(start + HEADER_BYTES)?;
        let signature = self.refs.word(start + 3 * WORD)?;
        let requirements = self.refs.word(start + 4 * WORD)?;
        self.refs.direct(start + 5 * WORD)?;
        let at = self.read_requirements(start + PROTOCOL_BYTES, signature)?;
        for i in 0..u64::from(requirements) {
            self.refs.direct(at + (2 * i + 1) * WORD)?;
        }
        Ok(())
    }

    fn read_type(&mut self, start: u64, flags: u32) -> Result<(), MachoError> {
        let is_class = flags & KIND == CLASS;
        let is_generic = flags & IS_GENERIC != 0;
        let type_flags = flags >> TYPE_FLAGS_SHIFT;
        self.read_list(start + HEADER_BYTES, 3, 1)?;
        let mut at = start + if is_class { CLASS_BYTES } else { VALUE_BYTES };
        if is_class {
            self.refs.direct(start + 5 * WORD)?;
        }
        if is_generic {
            self.refs.direct(at)?;
            if let Some(pattern) = self.refs.direct(at + WORD)? {
                self.read_pattern(pattern, is_class)?;
            }
            at = self.read_generics(at + 2 * WORD)?;
        }
        let is_resilient = is_class && type_flags & HAS_RESILIENT_SUPERCLASS != 0;
        if is_resilient {
            self.refs.direct(at)?;
            at += WORD;
        }
        match type_flags & INITIALIZATION {
            FOREIGN => at = self.read_list(at, 1, 1)?,
            SINGLETON => {
                let pattern = self.refs.direct(at + WORD)?;
                if let Some(pattern) = pattern.filter(|_| is_resilient) {
                    self.read_list(pattern, 3, 1)?;
                    self.read_list(pattern + 4 * WORD, 2, 1)?;
                }
                at = self.read_list(at, 3, 1)?;
            }
            _ => {}
        }
        if is_class {
            at = self.read_methods(at, type_flags)?;
            let has_stub = is_resilient
                && self.refs.word(start + EXTRA_CLASS_FLAGS)? & HAS_RESILIENT_STUB != 0;
            at = self.read_list(at, has_stub.into(), 1)?;
        }
        let has_special = type_flags & HAS_SPECIAL_METADATA != 0;
        if has_special && is_generic {
            let count = self.refs.word(at)?;
            let lists = if is_class { 2 } else { 1 };
            at = self.read_list(at + WORD, count * lists + 1, 1)?;
        }
        if flags & HAS_INVERTIBLE_PROTOCOLS != 0 {
            at += WORD;
        }
        if has_special && !is_generic {
            at = self.read_list(at, 1, 1)?;
        }
        if is_class && type_flags & HAS_DEFAULT_OVERRIDES != 0 {
            let count = self.refs.word(at)?;
            self.read_overrides(at + WORD, count)?;
        }
        Ok(())
    }

    fn read_methods(&mut self, start: u64, type_flags: u32) -> Result<u64, MachoError> {
        let mut at = start;
        if type_flags & HAS_VTABLE != 0 {
            let count = self.refs.word(at + WORD)?;
            at = self.read_list(at + 2 * WORD, count, 2)?;
        }
        if type_flags & HAS_OVERRIDES != 0 {
            let count = self.refs.word(at)?;
            at = self.read_overrides(at + WORD, count)?;
        }
        Ok(at)
    }

    fn read_overrides(&mut self, start: u64, count: u32) -> Result<u64, MachoError> {
        let mut at = start;
        for _ in 0..count {
            self.refs.indirectable(at)?;
            self.refs.indirectable(at + WORD)?;
            self.refs.direct(at + 2 * WORD)?;
            at += 3 * WORD;
        }
        Ok(at)
    }

    /// Reads the last word of each entry. Returns the address after the list.
    pub(super) fn read_list(
        &mut self,
        start: u64,
        count: u32,
        words: u64,
    ) -> Result<u64, MachoError> {
        let mut at = start;
        for _ in 0..count {
            at += words * WORD;
            self.refs.direct(at - WORD)?;
        }
        Ok(at)
    }
}
