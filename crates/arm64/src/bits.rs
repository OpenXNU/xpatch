use crate::Width;

pub const RN: u32 = 5;
pub const RA: u32 = 10;
pub const RM: u32 = 16;

#[must_use]
pub const fn field(word: u32, lo: u32, width: u32) -> u32 {
    (word >> lo) & ((1u32 << width) - 1)
}

#[must_use]
pub const fn bit(word: u32, pos: u32) -> bool {
    ((word >> pos) & 1) != 0
}

#[must_use]
pub const fn sign_extend(val: u32, bits: u32) -> i64 {
    let shift = 64 - bits;
    ((val as i64) << shift) >> shift
}

/// Returns `None` for the reserved encodings (`len < 1` or all-ones pattern).
#[must_use]
pub const fn decode_bitmask(n: u32, immr: u32, imms: u32, width: Width) -> Option<u64> {
    if matches!(width, Width::W32) && n != 0 {
        return None;
    }
    let combined = ((n & 1) << 6) | (!imms & 0x3f);
    let len = highest_set_bit(combined);
    let Some(len) = len else {
        return None;
    };
    if len < 1 {
        return None;
    }
    let esize = 1u32 << len;
    let levels = esize - 1;
    let s = imms & levels;
    if s == levels {
        return None;
    }
    let r = immr & levels;
    let welem = if s + 1 == 64 { u64::MAX } else { (1u64 << (s + 1)) - 1 };
    let elem = rotate_right(welem, r, esize);
    let replicated = replicate(elem, esize);
    Some(match width {
        Width::W32 => replicated & 0xffff_ffff,
        Width::X64 => replicated,
    })
}

const fn highest_set_bit(mut v: u32) -> Option<u32> {
    if v == 0 {
        return None;
    }
    let mut bit_idx = 0;
    while v > 1 {
        v >>= 1;
        bit_idx += 1;
    }
    Some(bit_idx)
}

const fn rotate_right(val: u64, amount: u32, width: u32) -> u64 {
    let shift = amount % width;
    if shift == 0 {
        return val;
    }
    let mask = if width == 64 { u64::MAX } else { (1u64 << width) - 1 };
    ((val >> shift) | (val << (width - shift))) & mask
}

const fn replicate(elem: u64, mut esize: u32) -> u64 {
    let mut out = elem;
    while esize < 64 {
        out |= out << esize;
        esize <<= 1;
    }
    out
}
