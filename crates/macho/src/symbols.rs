use crate::cache::{jumps, words};
use crate::commands::SELECTOR_STUBS;
use crate::fixups::symbol_name;
use crate::parse::{MachoError, Section};
use crate::swift::{self, MANGLED_PREFIX, WITNESS_SUFFIX};
use object::ReadRef;
use object::macho::{
    self, BindDylib, DyldInfoCommand, DysymtabCommand, LinkeditDataCommand, MachHeader64,
    S_ATTR_PURE_INSTRUCTIONS, SymtabCommand,
};
use object::read::macho::{ExportData, ExportsTrieIterator, Nlist as _};
use object::{LittleEndian, U32};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const LAZY_SECTIONS: [&str; 3] = ["__lazy_helpers", "__delay_stubs", "__delay_helper"];

/// `bl` with the distance in the other 26 bits.
const CALL: u32 = 0x9400_0000;
const CALL_MASK: u32 = 0xfc00_0000;
const CALL_BITS: u32 = 6;

pub(crate) fn is_made_by_linker(section: &str) -> bool {
    section == SELECTOR_STUBS || LAZY_SECTIONS.contains(&section)
}

pub(crate) fn parse_function_starts<'a>(
    data: impl ReadRef<'a>,
    cmd: &LinkeditDataCommand<LittleEndian>,
    text_base: u64,
    sections: &[Section],
) -> Result<Vec<u64>, MachoError> {
    let mut iter = cmd.function_starts(LittleEndian, data, text_base)?;
    let mut out = Vec::new();
    while let Some(addr) = iter.next()? {
        let mut code = sections.iter().filter(|section| section.has_functions());
        if code.any(|section| (section.addr..section.addr + section.size).contains(&addr)) {
            out.push(addr);
        }
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

/// The functions of a program without a list of them: its main function and all that are called.
pub(crate) fn find_functions<'a>(
    data: impl ReadRef<'a>,
    sections: &[Section],
    main: u64,
) -> Result<Vec<u64>, MachoError> {
    let mut found = BTreeSet::from([main]);
    let code = || sections.iter().filter(|section| section.has_functions());
    for section in code() {
        let words = data
            .read_slice_at::<U32<LittleEndian>>(section.offset.into(), section.size as usize / 4)
            .map_err(|()| MachoError::invalid("the code is outside the file"))?;
        for (addr, word) in (section.addr..).step_by(4).zip(words) {
            let word = word.get(LittleEndian);
            if word & CALL_MASK == CALL {
                let words = (word << CALL_BITS).cast_signed() >> CALL_BITS;
                found.insert(addr.wrapping_add_signed(i64::from(words) * 4));
            }
        }
    }
    found.retain(|addr| code().any(|s| (s.addr..s.addr + s.size).contains(addr)));
    Ok(found.into_iter().collect())
}

pub(crate) fn exports_trie<'a>(
    data: impl ReadRef<'a>,
    trie: Option<&LinkeditDataCommand<LittleEndian>>,
    info: Option<&DyldInfoCommand<LittleEndian>>,
) -> Result<Option<ExportsTrieIterator<'a>>, MachoError> {
    Ok(match (trie, info) {
        (Some(trie), _) => Some(trie.exports_trie(LittleEndian, data)?),
        (None, Some(info)) => Some(info.exports_trie(LittleEndian, data)?),
        (None, None) => None,
    })
}

/// A function or variable that a library offers, although it is in another one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reexport {
    pub name: String,
    pub library: BindDylib,
    pub original: String,
    /// It is a function of a translated library, so other translated files can call it directly.
    pub is_shared: bool,
}

impl Reexport {
    #[must_use]
    pub fn is_renamed(&self) -> bool {
        self.name != self.original
    }
}

pub(crate) fn reexports(
    symbols: Option<ExportsTrieIterator<'_>>,
) -> Result<Vec<Reexport>, MachoError> {
    let mut out = Vec::new();
    for symbol in symbols.into_iter().flatten() {
        let symbol = symbol?;
        if let ExportData::Reexport { dylib_ordinal, import_name } = *symbol.data() {
            let name = symbol_name(symbol.name())?;
            let original = symbol_name(import_name)?;
            let original = if original.is_empty() { name.clone() } else { original };
            let library = i32::try_from(dylib_ordinal)
                .map_err(|_| MachoError::invalid("unknown library number"))?;
            out.push(Reexport { name, library: BindDylib(library), original, is_shared: false });
        }
    }
    Ok(out)
}

/// Names of which every library can have a copy. All of them use the first one.
pub(crate) fn weak_exports(
    symbols: Option<ExportsTrieIterator<'_>>,
) -> Result<BTreeSet<String>, MachoError> {
    let mut out = BTreeSet::new();
    for symbol in symbols.into_iter().flatten() {
        let symbol = symbol?;
        let is_regular = matches!(symbol.data(), ExportData::Regular { .. });
        if is_regular && symbol.flags().0 & macho::EXPORT_SYMBOL_FLAGS_WEAK_DEFINITION.0 != 0 {
            out.insert(symbol_name(symbol.name())?);
        }
    }
    Ok(out)
}

pub(crate) fn regular_exports(
    symbols: Option<ExportsTrieIterator<'_>>,
    text_base: u64,
) -> Result<BTreeMap<String, u64>, MachoError> {
    let mut out = BTreeMap::new();
    for sym in symbols.into_iter().flatten() {
        let sym = sym?;
        if sym.flags().kind() != macho::EXPORT_SYMBOL_FLAGS_KIND_REGULAR {
            continue;
        }
        if let ExportData::Regular { address } = *sym.data() {
            out.insert(symbol_name(sym.name())?, text_base + address);
        }
    }
    Ok(out)
}

pub(crate) fn absolute_exports(
    symbols: Option<ExportsTrieIterator<'_>>,
) -> Result<BTreeMap<String, u64>, MachoError> {
    let mut out = BTreeMap::new();
    for sym in symbols.into_iter().flatten() {
        let sym = sym?;
        if let (macho::EXPORT_SYMBOL_FLAGS_KIND_ABSOLUTE, ExportData::Regular { address }) =
            (sym.flags().kind(), sym.data())
        {
            out.insert(symbol_name(sym.name())?, *address);
        }
    }
    Ok(out)
}

/// The stubs of functions that have several variants.
pub(crate) fn with_resolvers(
    symbols: Option<ExportsTrieIterator<'_>>,
    text_base: u64,
) -> Result<Vec<(String, u64)>, MachoError> {
    let mut out = Vec::new();
    for sym in symbols.into_iter().flatten() {
        let sym = sym?;
        if let ExportData::StubAndResolver { stub_address, .. } = *sym.data() {
            out.push((symbol_name(sym.name())?, text_base + stub_address));
        }
    }
    Ok(out)
}

/// The names of closures, and of functions that call the methods of a type for a protocol. They
/// are not exported.
pub(crate) fn local_functions<'a>(
    data: impl ReadRef<'a>,
    symtab: Option<&SymtabCommand<LittleEndian>>,
) -> Result<BTreeMap<u64, String>, MachoError> {
    let mut out = BTreeMap::new();
    let Some(symtab) = symtab else {
        return Ok(out);
    };
    let table = symtab.symbols::<MachHeader64<LittleEndian>, _>(LittleEndian, data)?;
    for symbol in table.iter().filter(|symbol| !symbol.is_undefined()) {
        let name = String::from_utf8_lossy(symbol.name(LittleEndian, table.strings())?);
        if let Some(name) = name.strip_prefix('_')
            && name.starts_with(MANGLED_PREFIX)
            && (name.ends_with(WITNESS_SUFFIX) || swift::is_closure(name))
        {
            out.insert(symbol.n_value(LittleEndian), name.to_string());
        }
    }
    Ok(out)
}

/// Functions that the linker adds for lazily loaded libraries are only in the symbol table, which
/// can be incomplete.
pub(crate) fn lazy_functions<'a>(
    data: impl ReadRef<'a>,
    symtab: Option<&SymtabCommand<LittleEndian>>,
    sections: &[Section],
) -> Result<BTreeSet<u64>, MachoError> {
    if !sections.iter().any(|section| LAZY_SECTIONS.contains(&section.sectname.as_str())) {
        return Ok(BTreeSet::new());
    }
    let mut addrs = BTreeSet::new();
    if let Some(symtab) = symtab {
        let table = symtab.symbols::<MachHeader64<LittleEndian>, _>(LittleEndian, data)?;
        addrs.extend(table.iter().map(|symbol| symbol.n_value(LittleEndian)));
    }
    for section in sections.iter().filter(|section| {
        section.flags & S_ATTR_PURE_INSTRUCTIONS.0 != 0 && !is_made_by_linker(&section.sectname)
    }) {
        let code = data.read_bytes_at(section.offset.into(), section.size);
        let code = code.map_err(|()| MachoError::invalid("section extends past end of file"))?;
        addrs.extend(jumps(words(code, section.addr)).map(|(target, _)| target));
    }
    Ok(in_lazy_sections(sections, &addrs).collect())
}

pub(crate) fn in_lazy_sections(
    sections: &[Section],
    addrs: &BTreeSet<u64>,
) -> impl Iterator<Item = u64> {
    let sections = sections.iter().filter(|s| LAZY_SECTIONS.contains(&s.sectname.as_str()));
    sections.flat_map(|s| addrs.range(s.addr..s.addr + s.size)).copied()
}

pub(crate) fn parse_stubs(
    data: &[u8],
    sections: &[Section],
    symtab: Option<&SymtabCommand<LittleEndian>>,
    dysymtab: Option<&DysymtabCommand<LittleEndian>>,
) -> Result<BTreeMap<u64, String>, MachoError> {
    let mut out = BTreeMap::new();
    let (Some(symtab), Some(dysymtab)) = (symtab, dysymtab) else {
        return Ok(out);
    };
    let endian = LittleEndian;
    let table = symtab.symbols::<MachHeader64<LittleEndian>, _>(endian, data)?;
    let indirect = dysymtab.indirect_symbols(endian, data)?;
    let syms = table.symbols();
    let strs = table.strings();
    for sec in sections {
        if (sec.flags & macho::SECTION_TYPE) != u32::from(macho::S_SYMBOL_STUBS.0)
            || sec.reserved2 == 0
        {
            continue;
        }
        let stride = u64::from(sec.reserved2);
        let count = sec.size / stride;
        for i in 0..count {
            let ind_idx = sec.reserved1 as usize + usize::try_from(i).unwrap_or(usize::MAX);
            let Some(entry) = indirect.get(ind_idx) else {
                return Err(MachoError::invalid("indirect symbol index out of bounds"));
            };
            let sym_idx = entry.get(endian).0 as usize;
            let Some(nlist) = syms.get(sym_idx) else {
                continue;
            };
            out.insert(sec.addr + i * stride, symbol_name(nlist.name(endian, strs)?)?);
        }
    }
    Ok(out)
}
