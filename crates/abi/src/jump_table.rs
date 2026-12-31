use macho::Image;
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Table {
    pub addr: u64,
    pub entry_bytes: u32,
    pub signed: bool,
    pub last: Option<u64>,
}

impl Table {
    /// Reads the table up to its last entry, the next address that the library uses, or an entry
    /// that does not lead into the function.
    pub fn targets(
        self,
        image: &Image,
        base: u64,
        shift: u8,
        next: u64,
        in_function: impl Fn(u64) -> bool,
    ) -> Option<Vec<u64>> {
        let entry_bytes = u64::from(self.entry_bytes);
        let end = self.last.map_or(next, |last| self.addr + (last + 1).saturating_mul(entry_bytes));
        let mut targets = BTreeSet::new();
        let mut addr = self.addr;
        while addr < end
            && let Some(entry) = self.read_entry(image, addr)
        {
            let target = base.wrapping_add_signed(entry << shift);
            if !in_function(target) {
                break;
            }
            targets.insert(target);
            addr += entry_bytes;
        }
        (!targets.is_empty()).then(|| targets.into_iter().collect())
    }

    fn read_entry(self, image: &Image, addr: u64) -> Option<i64> {
        let bytes = image.read_vm(addr, self.entry_bytes as usize).ok()?;
        Some(match (bytes, self.signed) {
            (&[a], false) => a.into(),
            (&[a], true) => a.cast_signed().into(),
            (&[a, b], false) => u16::from_le_bytes([a, b]).into(),
            (&[a, b], true) => i16::from_le_bytes([a, b]).into(),
            (&[a, b, c, d], false) => u32::from_le_bytes([a, b, c, d]).into(),
            (&[a, b, c, d], true) => i32::from_le_bytes([a, b, c, d]).into(),
            _ => return None,
        })
    }
}
