use crate::objc_sections::{view, view_mut};
use anyhow::{Context, Result, bail};
use macho::{Image, LinkKind};
use object::LittleEndian as LE;
use object::macho::{
    DyldInfoCommand, DylibCommand, EXPORT_SYMBOL_FLAGS_WEAK_DEFINITION, LC_DYLD_EXPORTS_TRIE,
    LC_DYLD_INFO, LC_DYLD_INFO_ONLY, LC_LOAD_DYLIB, LC_LOAD_UPWARD_DYLIB, LinkeditDataCommand,
    LoadCommand, MH_WEAK_DEFINES, MachHeader64,
};
use std::collections::BTreeSet;
use std::ops::Range;

const OUTSIDE: &str = "exports end too early";
const ULEB_BITS: usize = 7;
const ULEB_CONTINUES: u8 = 0x80;

/// lld has no option for libraries that depend on each other. Without the mark, dyld could
/// initialize them in another order.
pub fn mark_upward_libraries(file: &mut [u8], image: &Image) -> Result<()> {
    let header: MachHeader64<LE> = *view(file, 0)?;
    let mut at = size_of::<MachHeader64<LE>>();
    for _ in 0..header.ncmds.get(LE) {
        let command: LoadCommand<LE> = *view(file, at)?;
        if command.cmd.get(LE) == LC_LOAD_DYLIB {
            let dylib: DylibCommand<LE> = *view(file, at)?;
            let name = file.get(at + dylib.dylib.name.offset.get(LE) as usize..);
            let name = name.and_then(|name| name.split(|&byte| byte == 0).next());
            let name = name.context("name of a library outside the file")?;
            let is_upward =
                image.linkage.libraries.iter().any(|library| {
                    library.kind == LinkKind::Upward && library.name.as_bytes() == name
                });
            if is_upward {
                let command: &mut LoadCommand<LE> = view_mut(file, at)?;
                command.cmd.set(LE, LC_LOAD_UPWARD_DYLIB);
            }
        }
        at += command.cmdsize.get(LE) as usize;
    }
    Ok(())
}

/// The code of a weak export is not linked as a weak definition, because lld would then also let
/// other files of this library replace it.
pub fn mark_weak_exports(file: &mut [u8], names: &BTreeSet<String>) -> Result<()> {
    let header: &mut MachHeader64<LE> = view_mut(file, 0)?;
    header.flags.set(LE, header.flags.get(LE) | MH_WEAK_DEFINES);
    let trie = exports_trie(file)?;
    let trie = file.get_mut(trie).context("exports outside the file")?;
    mark_node(trie, 0, &mut Vec::new(), names)
}

fn exports_trie(file: &[u8]) -> Result<Range<usize>> {
    let header: MachHeader64<LE> = *view(file, 0)?;
    let mut at = size_of::<MachHeader64<LE>>();
    for _ in 0..header.ncmds.get(LE) {
        let command: LoadCommand<LE> = *view(file, at)?;
        let (start, size) = match command.cmd.get(LE) {
            LC_DYLD_EXPORTS_TRIE => {
                let trie: &LinkeditDataCommand<LE> = view(file, at)?;
                (trie.dataoff.get(LE), trie.datasize.get(LE))
            }
            LC_DYLD_INFO | LC_DYLD_INFO_ONLY => {
                let info: &DyldInfoCommand<LE> = view(file, at)?;
                (info.export_off.get(LE), info.export_size.get(LE))
            }
            _ => (0, 0),
        };
        if size != 0 {
            return Ok(start as usize..(start + size) as usize);
        }
        at += command.cmdsize.get(LE) as usize;
    }
    bail!("the linked file has no exports")
}

/// A node has the size and the contents of its symbol, and then its children with the next part
/// of the name and the place of their node.
fn mark_node(
    trie: &mut [u8],
    start: usize,
    name: &mut Vec<u8>,
    names: &BTreeSet<String>,
) -> Result<()> {
    let (size, flags) = read_uleb(trie, start)?;
    let symbol = name.strip_prefix(b"_").and_then(|name| str::from_utf8(name).ok());
    if size != 0 && symbol.is_some_and(|symbol| names.contains(symbol)) {
        let flags = trie.get_mut(flags).context(OUTSIDE)?;
        *flags |= u8::try_from(EXPORT_SYMBOL_FLAGS_WEAK_DEFINITION.0)?;
    }
    let mut at = flags + size;
    let children = *trie.get(at).context(OUTSIDE)?;
    at += 1;
    for _ in 0..children {
        let rest = trie.get(at..).context(OUTSIDE)?;
        let bytes = rest.iter().position(|&byte| byte == 0).context(OUTSIDE)?;
        let before = name.len();
        name.extend_from_slice(&rest[..bytes]);
        let (child, next) = read_uleb(trie, at + bytes + 1)?;
        mark_node(trie, child, name, names)?;
        name.truncate(before);
        at = next;
    }
    Ok(())
}

/// Also returns where the number ends.
fn read_uleb(bytes: &[u8], mut at: usize) -> Result<(usize, usize)> {
    let mut value = 0;
    for shift in (0..usize::BITS).step_by(ULEB_BITS) {
        let byte = *bytes.get(at).context(OUTSIDE)?;
        at += 1;
        value |= usize::from(byte & !ULEB_CONTINUES) << shift;
        if byte & ULEB_CONTINUES == 0 {
            return Ok((value, at));
        }
    }
    bail!("number in the exports is too large")
}
