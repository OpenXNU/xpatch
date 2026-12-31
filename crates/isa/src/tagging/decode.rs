use super::Tagging;
use crate::load_store::OffsetMode;
use arm64::bits::{RM, RN, bit, field, sign_extend};
use arm64::{Encoding, Reg, SpReg};

const GRANULE: u32 = 16;
const ADD: Encoding = Encoding::new("1 . 01000110 ...... 00 .... ..........");
const INSERT: Encoding = Encoding::new("10011010110 ..... 000100 ..........");
const MASK: Encoding = Encoding::new("10011010110 ..... 000101 ..........");
const DISTANCE: Encoding = Encoding::new("10 . 11010110 ..... 000000 ..........");
const LOAD: Encoding = Encoding::new("11011001011 ......... 00 ..........");
const STORE: Encoding = Encoding::new("11011001 .. 1 ......... .. ..........");
const DC_GVA: Encoding = Encoding::new("110101010000101101110100011 .....");
const MSR_TCO_IMM: Encoding = Encoding::new("11010101000000110100 .... 10011111");

pub fn decode(word: u32) -> Option<Tagging> {
    let (rd, rn) = (Reg::from_bits(word), SpReg::from_bits(word >> RN));
    if ADD.matches(word) {
        let offset = i64::from(field(word, 16, 6) * GRANULE);
        let offset = if bit(word, 30) { -offset } else { offset };
        return Some(Tagging::Add { rd: SpReg::from_bits(word), rn, offset });
    }
    if INSERT.matches(word) {
        return Some(Tagging::Insert { rd: SpReg::from_bits(word), rn });
    }
    if MASK.matches(word) {
        return Some(Tagging::Mask { rd, rn, rm: Reg::from_bits(word >> RM) });
    }
    if DISTANCE.matches(word) {
        let rm = SpReg::from_bits(word >> RM);
        return Some(Tagging::Distance { set_flags: bit(word, 29), rd, rn, rm });
    }
    if LOAD.matches(word) {
        return Some(Tagging::Load { rt: rd });
    }
    if STORE.matches(word) {
        let offset = sign_extend(field(word, 12, 9), 9) * i64::from(GRANULE);
        let mode = match field(word, 10, 2) {
            0 => return None,
            1 => OffsetMode::PostIndex(offset),
            2 => OffsetMode::Offset(offset),
            _ => OffsetMode::PreIndex(offset),
        };
        let bytes = if bit(word, 23) { 2 * GRANULE } else { GRANULE };
        return Some(Tagging::Store { clear: bit(word, 22), bytes, rn, mode });
    }
    (DC_GVA.matches(word) || MSR_TCO_IMM.matches(word)).then_some(Tagging::Nothing)
}
