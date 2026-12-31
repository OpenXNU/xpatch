//! The format for addresses that dyld fills in, which files for macOS 11 and older use.
use crate::fixups::{Fixup, symbol_name};
use crate::parse::{MachoError, Segment};
use object::LittleEndian;
use object::macho::{BIND_SYMBOL_FLAGS_WEAK_IMPORT, DyldInfoCommand};
use std::collections::{BTreeMap, BTreeSet};

const POINTER_BYTES: u8 = 8;
/// Looks up functions when they are called for the first time. The new format does not have it.
const LAZY_BINDER: &str = "dyld_stub_binder";

pub(crate) fn parse(
    data: &[u8],
    info: &DyldInfoCommand<LittleEndian>,
    segment_addrs: &[u64],
    segments: &[Segment],
) -> Result<(Vec<Fixup>, BTreeSet<String>), MachoError> {
    let endian = LittleEndian;
    let address = |segment: u8, offset: u64| {
        let start = segment_addrs.get(usize::from(segment));
        start
            .and_then(|start| start.checked_add(offset))
            .ok_or_else(|| MachoError::invalid("pointer in an unknown segment"))
    };
    let mut fixups = BTreeMap::new();
    for rebase in info.rebases(endian, data, POINTER_BYTES)? {
        let rebase = rebase?;
        let vmaddr = address(rebase.segment_index, rebase.segment_offset)?;
        let target = read_pointer(segments, vmaddr)?;
        fixups.insert(vmaddr, Fixup::Rebase { vmaddr, target });
    }
    let mut optional = BTreeSet::new();
    let binds = info.binds(endian, data, POINTER_BYTES)?;
    let lazy = info.lazy_binds(endian, data, POINTER_BYTES)?;
    // Later ones replace the pointers to code that looks up the function.
    for bind in binds.chain(lazy).chain(info.weak_binds(endian, data, POINTER_BYTES)?) {
        let bind = bind?;
        let vmaddr = address(bind.segment_index, bind.segment_offset)?;
        let symbol = symbol_name(bind.symbol)?;
        if symbol == LAZY_BINDER {
            continue;
        }
        if bind.flags.0 & BIND_SYMBOL_FLAGS_WEAK_IMPORT.0 != 0 {
            optional.insert(symbol.clone());
        }
        let (addend, library) = (bind.addend, bind.dylib);
        fixups.insert(vmaddr, Fixup::Bind { vmaddr, symbol, addend, library });
    }
    Ok((fixups.into_values().collect(), optional))
}

fn read_pointer(segments: &[Segment], addr: u64) -> Result<u64, MachoError> {
    let segment = segments.iter().find(|segment| {
        (segment.vmaddr..segment.vmaddr + segment.content.len() as u64).contains(&addr)
    });
    segment
        .and_then(|segment| {
            segment.content.get(usize::try_from(addr - segment.vmaddr).ok()?..)?.first_chunk()
        })
        .map(|&bytes| u64::from_le_bytes(bytes))
        .ok_or_else(|| MachoError::invalid(format!("pointer at {addr:#x} outside the segments")))
}
