use crate::Fixup;
use crate::parse::{MachoError, Section, Segment};
use object::macho::{S_INIT_FUNC_OFFSETS, S_MOD_INIT_FUNC_POINTERS};

pub(crate) fn find_initializers(
    sections: &[Section],
    segments: &[Segment],
    fixups: &[Fixup],
    text_base: u64,
) -> Result<Vec<u64>, MachoError> {
    let mut out = Vec::new();
    for section in sections {
        let range = section.addr..section.addr + section.size;
        let kind = section.kind();
        if kind == S_MOD_INIT_FUNC_POINTERS {
            out.extend(fixups.iter().filter_map(|fixup| match fixup {
                Fixup::Rebase { vmaddr, target } if range.contains(vmaddr) => Some(*target),
                _ => None,
            }));
        } else if kind == S_INIT_FUNC_OFFSETS {
            let bytes = segments
                .iter()
                .find(|segment| segment.name == section.segname)
                .and_then(|segment| {
                    let start = usize::try_from(section.addr - segment.vmaddr).ok()?;
                    let len = usize::try_from(section.size).ok()?;
                    segment.content.get(start..start.checked_add(len)?)
                })
                .ok_or_else(|| MachoError::invalid("initializer list outside its segment"))?;
            let offsets = bytes.as_chunks().0.iter().map(|&bytes| u32::from_le_bytes(bytes));
            out.extend(offsets.map(|offset| text_base + u64::from(offset)));
        }
    }
    Ok(out)
}
