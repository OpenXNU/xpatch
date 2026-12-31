use crate::commands::Commands;
use crate::parse::{MachoError, Section, Segment};
use object::macho::S_THREAD_LOCAL_VARIABLES;

const DESCRIPTOR_BYTES: usize = 24;
/// In the cache, a key and an offset of 32 bits, the distance to the initial values and their size
/// follow the function. In a file, a key and an offset of 64 bits do.
const FUNCTION_BYTES: usize = 8;
const CACHE_OFFSET: usize = 12;

/// Restores the descriptors that a file has.
pub(super) fn restore(commands: &mut Commands<'_>) -> Result<(), MachoError> {
    let sections = commands.sections.iter();
    for section in sections.filter(|section| section.kind() == S_THREAD_LOCAL_VARIABLES) {
        let descriptors = find(&mut commands.segments, section)
            .ok_or_else(|| MachoError::invalid("thread-local variable outside the segments"))?;
        for descriptor in descriptors.as_chunks_mut::<DESCRIPTOR_BYTES>().0 {
            let offset = descriptor[CACHE_OFFSET..].first_chunk().copied().unwrap_or_default();
            let mut fields = [0; DESCRIPTOR_BYTES - FUNCTION_BYTES];
            fields[size_of::<u64>()..]
                .copy_from_slice(&u64::from(u32::from_le_bytes(offset)).to_le_bytes());
            descriptor[FUNCTION_BYTES..].copy_from_slice(&fields);
        }
    }
    Ok(())
}

fn find<'a>(segments: &'a mut [Segment], section: &Section) -> Option<&'a mut [u8]> {
    segments.iter_mut().find_map(|segment| {
        let start = usize::try_from(section.addr.checked_sub(segment.vmaddr)?).ok()?;
        segment.content.get_mut(start..)?.get_mut(..usize::try_from(section.size).ok()?)
    })
}
