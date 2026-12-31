use crate::linkage::{FileKind, LinkKind, Linkage};
use crate::parse::{MachoError, Segment};
use object::LittleEndian;
use object::macho::{
    BIND_SPECIAL_DYLIB_FLAT_LOOKUP, BIND_SPECIAL_DYLIB_MAIN_EXECUTABLE, BindDylib,
    LinkeditDataCommand,
};
use object::read::macho::Fixup as ObjFixup;
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fixup {
    Rebase { vmaddr: u64, target: u64 },
    Bind { vmaddr: u64, symbol: String, addend: i64, library: BindDylib },
}

impl Fixup {
    #[must_use]
    pub fn vmaddr(&self) -> u64 {
        match self {
            Self::Rebase { vmaddr, .. } | Self::Bind { vmaddr, .. } => *vmaddr,
        }
    }
}

pub fn parse_chained(
    data: &[u8],
    cmd: &LinkeditDataCommand<LittleEndian>,
    text_base: u64,
    segments: &[Segment],
) -> Result<(Vec<Fixup>, BTreeSet<String>), MachoError> {
    let endian = LittleEndian;
    let chained = cmd.chained_fixups(endian, data)?;
    let imports = parse_imports(data, cmd)?;
    let mut out = Vec::new();
    for seg_chain in chained.segments(endian)? {
        let seg_chain = seg_chain?;
        let fileoff = seg_chain.header().segment_offset.get(endian);
        let seg = segments
            .iter()
            .find(|s| s.fileoff == fileoff)
            .ok_or_else(|| MachoError::invalid("chained segment fileoff not found"))?;
        for item in seg_chain.fixups(endian, text_base, &seg.content) {
            let (seg_off, fixup) = item?;
            let vmaddr = seg.vmaddr + seg_off;
            match fixup {
                ObjFixup::Rebase(r) => out.push(Fixup::Rebase {
                    vmaddr,
                    target: text_base.wrapping_add(r.target_offset),
                }),
                ObjFixup::Bind(b) => {
                    let import = imports
                        .get(b.ordinal as usize)
                        .ok_or_else(|| MachoError::invalid("chained bind ordinal out of range"))?;
                    out.push(Fixup::Bind {
                        vmaddr,
                        symbol: import.name.clone(),
                        addend: import.addend.wrapping_add(i64::from(b.addend)),
                        library: import.library,
                    });
                }
                ObjFixup::SegmentedRebase(sr) => {
                    let base = segments
                        .get(usize::from(sr.target_segment_index))
                        .map_or(text_base, |s| s.vmaddr);
                    out.push(Fixup::Rebase {
                        vmaddr,
                        target: base.wrapping_add(sr.target_segment_offset),
                    });
                }
                ObjFixup::KernelCacheRebase(_) => {
                    return Err(MachoError::invalid("kernel cache fixups are not supported"));
                }
            }
        }
    }
    let optional = imports.into_iter().filter(|import| import.is_optional);
    Ok((out, optional.map(|import| import.name).collect()))
}

/// Functions and variables of libraries that do not belong to macOS, or of the program that loads
/// a plugin.
pub(crate) fn foreign_imports(fixups: &[Fixup], linkage: &Linkage) -> BTreeSet<String> {
    let is_foreign = |library| match linkage.library(library) {
        Some(library) => !library.is_from_macos(),
        None => {
            linkage.kind == FileKind::Plugin
                && matches!(
                    library,
                    BIND_SPECIAL_DYLIB_MAIN_EXECUTABLE | BIND_SPECIAL_DYLIB_FLAT_LOOKUP
                )
        }
    };
    let names = fixups.iter().filter_map(|fixup| match fixup {
        Fixup::Bind { symbol, library, .. } if is_foreign(*library) => Some(symbol.clone()),
        _ => None,
    });
    names.collect()
}

/// Everything from a library that may be missing is null in that case.
pub(crate) fn optional_libraries<'a>(
    fixups: &'a [Fixup],
    linkage: &'a Linkage,
) -> impl Iterator<Item = String> + 'a {
    fixups.iter().filter_map(|fixup| match fixup {
        Fixup::Bind { symbol, library, .. } => {
            let library = linkage.library(*library)?;
            (library.kind == LinkKind::Optional).then(|| symbol.clone())
        }
        Fixup::Rebase { .. } => None,
    })
}

struct Import {
    name: String,
    addend: i64,
    library: BindDylib,
    is_optional: bool,
}

fn parse_imports(
    data: &[u8],
    cmd: &LinkeditDataCommand<LittleEndian>,
) -> Result<Vec<Import>, MachoError> {
    let endian = LittleEndian;
    let chained = cmd.chained_fixups(endian, data)?;
    let mut imports = Vec::new();
    for imp in chained.imports(endian)? {
        let imp = imp?;
        imports.push(Import {
            name: symbol_name(imp.name)?,
            addend: imp.addend,
            library: imp.dylib,
            is_optional: imp.weak_import,
        });
    }
    Ok(imports)
}

/// The name in C, without the underscore.
pub(crate) fn symbol_name(raw: &[u8]) -> Result<String, MachoError> {
    let name = core::str::from_utf8(raw).map_err(|_| MachoError::invalid("non-utf8 symbol"))?;
    Ok(name.strip_prefix('_').unwrap_or(name).to_string())
}
