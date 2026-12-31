//! Types of C++ that several files define, for example in a header. arm64 marks them and compares
//! their names. On x86_64, dyld picks one of them, which needs a symbol.
use crate::fixups::{Fixup, symbol_name};
use crate::{Handler, Image, MachoError, TypeInfo};
use object::macho::BIND_SPECIAL_DYLIB_WEAK_LOOKUP;
use std::collections::BTreeMap;

/// arm64 sets this bit in the pointer to the name.
pub const TYPE_NAME_NOT_UNIQUE: u64 = 1 << 63;
const NAME_OFFSET: u64 = 8;
/// Classes with several base classes store the number of them here.
const BASE_COUNT_OFFSET: u64 = 20;
const BASES_OFFSET: u64 = 24;
const BASE_BYTES: u64 = 16;
/// The vtables of the classes for types, in the C++ runtime.
const TYPE_CLASSES: &str = "_ZTVN10__cxxabiv1";
const SEVERAL_BASES: &str = "21__vmi_class_type_infoE";
const TYPE_BYTES: [(&str, u64); 7] = [
    ("16__enum_type_infoE", 16),
    ("17__array_type_infoE", 16),
    ("17__class_type_infoE", 16),
    ("20__function_type_infoE", 16),
    ("20__si_class_type_infoE", 24),
    ("19__pointer_type_infoE", 32),
    ("29__pointer_to_member_type_infoE", 40),
];
const TYPE_PREFIX: &str = "_ZTI";

#[derive(Debug, Clone)]
pub struct SharedType {
    pub symbol: String,
    pub bytes: u64,
}

impl Image {
    /// Uses a symbol for these types everywhere.
    pub fn share_types(&mut self) -> Result<(), MachoError> {
        self.shared_types = self.find_shared_types()?;
        let types = &self.shared_types;
        for fixup in &mut self.fixups {
            if let Fixup::Rebase { vmaddr, target } = *fixup
                && let Some(SharedType { symbol, .. }) = types.get(&target)
            {
                let library = BIND_SPECIAL_DYLIB_WEAK_LOOKUP;
                *fixup = Fixup::Bind { vmaddr, symbol: symbol.clone(), addend: 0, library };
            }
        }
        let sites = self.exceptions.values_mut().flat_map(|table| &mut table.call_sites);
        let caught = sites.flat_map(|site| &mut site.handlers).flat_map(|handler| match handler {
            Handler::Catch { type_info, .. } => std::slice::from_mut(type_info),
            Handler::AllExcept(types) => types,
        });
        for ty in caught {
            if let TypeInfo::Local(addr) = ty
                && let Some(SharedType { symbol, .. }) = types.get(addr)
            {
                *ty = TypeInfo::Imported(symbol.clone());
            }
        }
        Ok(())
    }

    fn find_shared_types(&self) -> Result<BTreeMap<u64, SharedType>, MachoError> {
        let names: BTreeMap<u64, u64> = self
            .fixups
            .iter()
            .filter_map(|fixup| match fixup {
                Fixup::Rebase { vmaddr, target } if target & TYPE_NAME_NOT_UNIQUE != 0 => {
                    Some((*vmaddr, target & !TYPE_NAME_NOT_UNIQUE))
                }
                _ => None,
            })
            .collect();
        let mut types = BTreeMap::new();
        for fixup in &self.fixups {
            if let Fixup::Bind { vmaddr, symbol, .. } = fixup
                && let Some(class) = symbol.strip_prefix(TYPE_CLASSES)
                && let Some(&name) = names.get(&(vmaddr + NAME_OFFSET))
                && let Some(bytes) = self.type_bytes(*vmaddr, class)?
            {
                let symbol = format!("{TYPE_PREFIX}{}", self.read_text(name)?);
                types.insert(*vmaddr, SharedType { symbol, bytes });
            }
        }
        types.retain(|_, ty| !self.exports.contains_key(&ty.symbol));
        Ok(types)
    }

    fn type_bytes(&self, addr: u64, class: &str) -> Result<Option<u64>, MachoError> {
        if class == SEVERAL_BASES {
            let count = self.read_vm(addr + BASE_COUNT_OFFSET, size_of::<u32>())?;
            let count = count.iter().rev().fold(0, |count, &byte| count << 8 | u64::from(byte));
            return Ok(Some(BASES_OFFSET + count * BASE_BYTES));
        }
        Ok(TYPE_BYTES.iter().find(|(name, _)| *name == class).map(|&(_, bytes)| bytes))
    }

    fn read_text(&self, addr: u64) -> Result<String, MachoError> {
        let invalid = || MachoError::invalid(format!("no name of a type at {addr:#x}"));
        let segment = self.segment_at(addr).ok_or_else(invalid)?;
        let start = usize::try_from(addr - segment.vmaddr).map_err(|_| invalid())?;
        let text = segment.content.get(start..).ok_or_else(invalid)?;
        symbol_name(text.split(|&byte| byte == 0).next().unwrap_or_default())
    }
}
