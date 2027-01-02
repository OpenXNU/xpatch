use super::Metadata;
use super::references::WORD;
use crate::parse::MachoError;

const TYPE_KIND: u32 = 7 << 3;
const DIRECT_CONTEXT: u32 = 0;
const IS_RETROACTIVE: u32 = 1 << 6;
const HAS_RESILIENT_WITNESSES: u32 = 1 << 16;
const HAS_GENERIC_TABLE: u32 = 1 << 17;
const HAS_GLOBAL_ACTOR: u32 = 1 << 19;
const REQUIREMENTS_SHIFT: u32 = 8;
const PACKS_SHIFT: u32 = 24;
const COUNT: u32 = 0xff;
const CONFORMANCE_BYTES: u64 = 16;
const PACK_SHAPE_BYTES: u64 = 8;
const GENERIC_TABLE_BYTES: u64 = 12;

const SHAPE_HAS_GENERICS: u32 = 1 << 8;
const SHAPE_HAS_TYPE: u32 = 1 << 9;
const SHAPE_HAS_WITNESSES: u32 = 1 << 10;
const SHAPE_HAS_IMPLICIT_PARAMS: u32 = 1 << 11;
const SHAPE_HAS_IMPLICIT_GENERIC_PARAMS: u32 = 1 << 12;

impl Metadata<'_> {
    pub(super) fn read_conformance(&mut self, start: u64) -> Result<(), MachoError> {
        if !self.refs.is_new(start) {
            return Ok(());
        }
        let flags = self.refs.word(start + 3 * WORD)?;
        if let Some(protocol) = self.refs.indirectable(start)? {
            self.read_context(protocol)?;
        }
        let ty = self.refs.direct(start + WORD)?;
        if let Some(ty) = ty.filter(|_| flags & TYPE_KIND == DIRECT_CONTEXT) {
            self.read_context(ty)?;
        }
        self.refs.direct(start + 2 * WORD)?;
        let mut at = start + CONFORMANCE_BYTES;
        if flags & IS_RETROACTIVE != 0 {
            if let Some(module) = self.refs.indirectable(at)? {
                self.read_context(module)?;
            }
            at += WORD;
        }
        at = self.read_requirements(at, flags >> REQUIREMENTS_SHIFT & COUNT)?;
        at += u64::from(flags >> PACKS_SHIFT) * PACK_SHAPE_BYTES;
        if flags & HAS_RESILIENT_WITNESSES != 0 {
            let count = self.refs.word(at)?;
            at += WORD;
            for _ in 0..count {
                self.refs.indirectable(at)?;
                if let Some(function) = self.refs.direct(at + WORD)? {
                    self.witnesses.push((at, function));
                }
                at += 2 * WORD;
            }
        }
        if flags & HAS_GENERIC_TABLE != 0 {
            self.read_list(at + WORD, 2, 1)?;
            at += GENERIC_TABLE_BYTES;
        }
        if flags & HAS_GLOBAL_ACTOR != 0 {
            self.refs.direct(at)?;
            self.refs.indirectable(at + WORD)?;
        }
        Ok(())
    }

    /// Reads the description of a protocol type with constraints, like `any Sequence<Int>`.
    pub(super) fn read_shape(&mut self, start: u64, is_unique: bool) -> Result<(), MachoError> {
        if !self.refs.is_new(start) {
            return Ok(());
        }
        // The others start with a variable for the address of the unique one.
        let start = if is_unique { start } else { self.read_list(start, 1, 1)? };
        let flags = self.refs.word(start)?;
        self.refs.direct(start + WORD)?;
        let signature = start + 2 * WORD;
        let params = u64::from(self.refs.half(signature)?);
        let requirements = self.refs.half(signature + 2)?;
        let mut at = signature + 2 * WORD;
        let mut generics = (0, 0);
        if flags & SHAPE_HAS_GENERICS != 0 {
            generics = (u64::from(self.refs.half(at)?), self.refs.half(at + 2)?);
            at += 2 * WORD;
        }
        at = self.read_list(at, (flags & SHAPE_HAS_TYPE != 0).into(), 1)?;
        if flags & SHAPE_HAS_WITNESSES != 0 {
            self.refs.indirectable(at)?;
            at += WORD;
        }
        let params = if flags & SHAPE_HAS_IMPLICIT_PARAMS != 0 { 0 } else { params };
        let is_implicit = flags & SHAPE_HAS_IMPLICIT_GENERIC_PARAMS != 0;
        let generic_params = if is_implicit { 0 } else { generics.0 };
        at = (at + params + generic_params).next_multiple_of(WORD);
        self.read_requirements(at, u32::from(requirements) + u32::from(generics.1))?;
        Ok(())
    }
}
