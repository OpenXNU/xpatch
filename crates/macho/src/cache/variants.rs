//! Functions with variants for different processors. Pointers to them are empty in the shared cache,
//! and dyld sets them when a program starts.
use super::file::Cache;
use crate::parse::MachoError;
use std::collections::BTreeMap;

/// Where the header of the cache has its own size.
const HEADER_BYTES: u64 = 0x10;
/// Where the header has the address of the list of pointers.
const POINTER_LIST: u64 = 0x208;
const LIST_COUNT: u64 = 4;
const LIST_HEADER_BYTES: u64 = 8;
const LIST_ENTRY_BYTES: u64 = 32;
const ENTRY_TABLES: u64 = 8;
const ENTRY_LIBRARY: u64 = 16;
const ENTRY_INDEX: u64 = 24;
const INDEX_MASK: u32 = 0xfff;

const TABLE_COUNT: u64 = 4;
const TABLE_HEADER_BYTES: u64 = 8;
const VARIANT_BYTES: u64 = 8;
const VARIANT_CONDITIONS: u64 = 4;
/// The variant is the number of another table instead of a function.
const IS_TABLE: u32 = 1 << 31;
const MAX_TABLE_DEPTH: u32 = 8;

impl Cache {
    /// Finds the functions that work on every processor, with the pointers to them.
    pub(super) fn read_variants(&self, header: u64) -> Result<BTreeMap<u64, u64>, MachoError> {
        let mut out = BTreeMap::new();
        if u64::from(self.word(header + HEADER_BYTES)?) < POINTER_LIST + 8 {
            return Ok(out);
        }
        let list = self.address(header + POINTER_LIST)?;
        if list == 0 {
            return Ok(out);
        }
        for i in 0..u64::from(self.word(list + LIST_COUNT)?) {
            let entry = list + LIST_HEADER_BYTES + i * LIST_ENTRY_BYTES;
            let tables = self.address(entry + ENTRY_TABLES)?;
            let index = self.word(entry + ENTRY_INDEX)? & INDEX_MASK;
            let function = self.default_variant(tables, index)?;
            let library = self.address(entry + ENTRY_LIBRARY)?;
            out.insert(self.address(entry)?, library + u64::from(function));
        }
        Ok(out)
    }

    pub(super) fn has_variants(&self, slot: u64) -> bool {
        self.variants.contains_key(&slot)
    }

    fn default_variant(&self, tables: u64, mut index: u32) -> Result<u32, MachoError> {
        for _ in 0..MAX_TABLE_DEPTH {
            let table = tables + u64::from(self.word(tables + 4 + 4 * u64::from(index))?);
            let first = table + TABLE_HEADER_BYTES;
            let count = u64::from(self.word(table + TABLE_COUNT)?);
            let mut default = None;
            for variant in (first..first + count * VARIANT_BYTES).step_by(VARIANT_BYTES as usize) {
                if self.word(variant + VARIANT_CONDITIONS)? == 0 {
                    default = Some(self.word(variant)?);
                }
            }
            match default {
                Some(next) if next & IS_TABLE != 0 => index = next & !IS_TABLE,
                Some(function) => return Ok(function),
                None => break,
            }
        }
        Err(MachoError::invalid("a function has no variant for all processors"))
    }

    fn address(&self, at: u64) -> Result<u64, MachoError> {
        let bytes = self.read(at, 8)?;
        Ok(bytes.first_chunk().map_or(0, |&bytes| u64::from_le_bytes(bytes)))
    }
}
