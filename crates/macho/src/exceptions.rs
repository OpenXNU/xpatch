use crate::Fixup;
use crate::parse::{MachoError, Section, Segment};
use crate::reader::Reader;
use crate::unwind::{Personality, read_functions};
use core::ops::Range;
use std::collections::BTreeMap;

const UNWIND_SECTION: &str = "__unwind_info";
const DWARF_SECTION: &str = "__eh_frame";
const MAX_HANDLERS: usize = 1000;

const ENCODING_ULEB128: u8 = 0x01;
const ENCODING_INDIRECT_PCREL_SDATA4: u8 = 0x9b;
const ENCODING_OMIT: u8 = 0xff;
const TYPE_ENTRY_BYTES: u64 = 4;

#[derive(Debug, Clone)]
pub struct ExceptionTable {
    pub personality: String,
    pub call_sites: Vec<CallSite>,
}

#[derive(Debug, Clone)]
pub struct CallSite {
    pub range: Range<u64>,
    pub landing_pad: Option<u64>,
    pub cleanup: bool,
    pub handlers: Vec<Handler>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Handler {
    Catch {
        selector: u32,
        type_info: TypeInfo,
    },
    /// `throw(int)` after a function: handles all exceptions of other types.
    AllExcept(Vec<TypeInfo>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TypeInfo {
    Any,
    Local(u64),
    Imported(String),
}

/// `find` returns what a pointer leads to.
pub(crate) struct Tables<'a, F> {
    segments: &'a [Segment],
    text_base: u64,
    find: F,
}

impl<'a, F: Fn(u64) -> Option<Fixup>> Tables<'a, F> {
    pub fn new(segments: &'a [Segment], text_base: u64, find: F) -> Self {
        Self { segments, text_base, find }
    }

    /// `exports` is needed for the library that has the personality function itself.
    pub fn read(
        &self,
        sections: &[Section],
        exports: &BTreeMap<String, u64>,
    ) -> Result<BTreeMap<u64, ExceptionTable>, MachoError> {
        let mut out = BTreeMap::new();
        let Some(section) = sections.iter().find(|s| s.sectname == UNWIND_SECTION) else {
            return Ok(out);
        };
        let word = |offset: u32| self.reader(section.addr + u64::from(offset))?.0.u32();
        for described in read_functions(word)? {
            let slot = match described.personality {
                Personality::Pointer(offset) => self.text_base + u64::from(offset),
                Personality::Dwarf(offset) => {
                    let section = sections.iter().find(|s| s.sectname == DWARF_SECTION);
                    let section =
                        section.ok_or_else(|| MachoError::invalid("missing __eh_frame"))?;
                    self.dwarf_personality(section.addr + u64::from(offset))?
                }
            };
            let personality = match self.type_info(slot)? {
                TypeInfo::Imported(name) => Some(name),
                TypeInfo::Local(target) => {
                    let own = exports.iter().find(|&(_, &addr)| addr == target);
                    own.map(|(name, _)| name.clone())
                }
                TypeInfo::Any => None,
            };
            let personality = personality
                .ok_or_else(|| MachoError::invalid("exception personality has no name"))?;
            let start = self.text_base + u64::from(described.function);
            let call_sites = self.call_sites(start, self.text_base + u64::from(described.table))?;
            out.insert(start, ExceptionTable { personality, call_sites });
        }
        Ok(out)
    }

    fn dwarf_personality(&self, description: u64) -> Result<u64, MachoError> {
        let distance = self.reader(description + 4)?.0.u32()?;
        let common = (description + 4).wrapping_sub(distance.into());
        let (mut r, base) = self.reader(common)?;
        let (_length, _id, version) = (r.u32()?, r.u32()?, r.u8()?);
        let mut augmentation = Vec::new();
        loop {
            match r.u8()? {
                0 => break,
                letter => augmentation.push(letter),
            }
        }
        let (_code_align, _data_align) = (r.uleb()?, r.sleb()?);
        let _return_register = if version == 1 { r.u8()?.into() } else { r.uleb()? };
        // Each letter after the length of this data stands for one value.
        if augmentation.first() == Some(&b'z') {
            r.uleb()?;
            for letter in &augmentation[1..] {
                let encoding = r.u8()?;
                if *letter == b'P' && encoding == ENCODING_INDIRECT_PCREL_SDATA4 {
                    let here = base + r.pos as u64;
                    return Ok(here.wrapping_add_signed(r.u32()?.cast_signed().into()));
                }
                if *letter == b'P' {
                    break;
                }
            }
        }
        Err(MachoError::invalid("unknown frame description of a function with exceptions"))
    }

    fn call_sites(&self, function: u64, table: u64) -> Result<Vec<CallSite>, MachoError> {
        let (mut r, base) = self.reader(table)?;
        if r.u8()? != ENCODING_OMIT {
            return Err(MachoError::invalid("unknown landing pad encoding"));
        }
        let types = match r.u8()? {
            ENCODING_OMIT => None,
            ENCODING_INDIRECT_PCREL_SDATA4 => {
                let bytes = r.uleb()?;
                Some(base + r.pos as u64 + bytes)
            }
            _ => return Err(MachoError::invalid("unknown type encoding in exception table")),
        };
        if r.u8()? != ENCODING_ULEB128 {
            return Err(MachoError::invalid("unknown call site encoding"));
        }
        let bytes = r.uleb()?;
        let actions = r.pos + usize::try_from(bytes).unwrap_or(usize::MAX / 2);
        let mut out = Vec::new();
        while r.pos < actions {
            let start = function + r.uleb()?;
            let range = start..start + r.uleb()?;
            let landing_pad = match r.uleb()? {
                0 => None,
                offset => Some(function + offset),
            };
            let action = r.uleb()?;
            let mut site = CallSite { range, landing_pad, cleanup: action == 0, handlers: vec![] };
            if let Some(first) = action.checked_sub(1) {
                let first = actions + usize::try_from(first).unwrap_or(usize::MAX / 2);
                self.read_actions(base, first, types, &mut site)?;
            }
            out.push(site);
        }
        Ok(out)
    }

    fn read_actions(
        &self,
        base: u64,
        first: usize,
        types: Option<u64>,
        site: &mut CallSite,
    ) -> Result<(), MachoError> {
        let (mut r, _) = self.reader(base)?;
        r.pos = first;
        loop {
            let selector = r.sleb()?;
            if selector == 0 {
                site.cleanup = true;
            } else {
                let types =
                    types.ok_or_else(|| MachoError::invalid("missing types in exception table"))?;
                site.handlers.push(match u32::try_from(selector) {
                    Ok(selector) => {
                        let type_info = self.listed_type(types, selector.into())?;
                        Handler::Catch { selector, type_info }
                    }
                    Err(_) => Handler::AllExcept(self.allowed_types(types, selector)?),
                });
            }
            let here = r.pos;
            match r.sleb()? {
                0 => return Ok(()),
                next => {
                    r.pos = here
                        .checked_add_signed(isize::try_from(next).unwrap_or(isize::MAX))
                        .ok_or_else(|| MachoError::invalid("bad action in exception table"))?;
                }
            }
            if site.handlers.len() > MAX_HANDLERS {
                return Err(MachoError::invalid("endless action list in exception table"));
            }
        }
    }

    /// The list for selector -1 starts at `types`, where the entries of the type table end.
    fn allowed_types(&self, types: u64, selector: i64) -> Result<Vec<TypeInfo>, MachoError> {
        let mut r = self.reader(types.saturating_add(selector.unsigned_abs() - 1))?.0;
        let mut out = Vec::new();
        loop {
            match r.uleb()? {
                0 => return Ok(out),
                number => out.push(self.listed_type(types, number)?),
            }
        }
    }

    /// Entries of the type table are counted backwards from its end.
    fn listed_type(&self, types: u64, number: u64) -> Result<TypeInfo, MachoError> {
        let entry = types.wrapping_sub(number.wrapping_mul(TYPE_ENTRY_BYTES));
        match self.reader(entry)?.0.u32()?.cast_signed() {
            0 => Ok(TypeInfo::Any),
            offset => self.type_info(entry.wrapping_add_signed(offset.into())),
        }
    }

    fn type_info(&self, slot: u64) -> Result<TypeInfo, MachoError> {
        match (self.find)(slot) {
            Some(Fixup::Rebase { target, .. }) => Ok(TypeInfo::Local(target)),
            Some(Fixup::Bind { symbol, addend: 0, .. }) => Ok(TypeInfo::Imported(symbol)),
            _ => Err(MachoError::invalid("exception table uses a pointer without a target")),
        }
    }

    fn reader(&self, addr: u64) -> Result<(Reader<'a>, u64), MachoError> {
        let segment = self
            .segments
            .iter()
            .find(|s| (s.vmaddr..s.vmaddr + s.content.len() as u64).contains(&addr))
            .ok_or_else(|| MachoError::invalid("exception table outside the segments"))?;
        let pos = usize::try_from(addr - segment.vmaddr)
            .map_err(|_| MachoError::invalid("exception table outside the segments"))?;
        Ok((Reader::new(&segment.content, pos), segment.vmaddr))
    }
}
