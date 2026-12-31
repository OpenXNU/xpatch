use crate::{Image, MachoError, Section, Segment};

impl Image {
    #[must_use]
    pub fn is_function(&self, addr: u64) -> bool {
        self.functions.binary_search(&addr).is_ok()
    }

    #[must_use]
    pub fn in_text(&self, addr: u64) -> bool {
        let mut code = self.sections.iter().filter(|section| section.has_functions());
        code.any(|section| (section.addr..section.addr + section.size).contains(&addr))
    }

    #[must_use]
    pub fn segment_at(&self, addr: u64) -> Option<&Segment> {
        self.segments.iter().find(|seg| (seg.vmaddr..seg.vmaddr + seg.vmsize).contains(&addr))
    }

    #[must_use]
    pub fn section_at(&self, addr: u64) -> Option<&Section> {
        self.sections.iter().find(|s| (s.addr..s.addr + s.size).contains(&addr))
    }

    pub fn read_vm(&self, addr: u64, len: usize) -> Result<&[u8], MachoError> {
        let len_u64 = len as u64;
        for seg in &self.segments {
            let Some(end_vm) = addr.checked_add(len_u64) else {
                break;
            };
            let Some(seg_end) = seg.vmaddr.checked_add(seg.content.len() as u64) else {
                continue;
            };
            if addr >= seg.vmaddr && end_vm <= seg_end {
                let off = usize::try_from(addr - seg.vmaddr)
                    .map_err(|_| MachoError::invalid("segment offset overflow"))?;
                if let Some(slice) = off.checked_add(len).and_then(|e| seg.content.get(off..e)) {
                    return Ok(slice);
                }
            }
        }
        Err(MachoError::invalid(format!("address {addr:#x} (+{len}) outside segments")))
    }
}
