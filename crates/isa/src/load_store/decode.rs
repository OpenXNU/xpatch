use super::{LoadStore, MemSize, OffsetMode};
use arm64::bits::{RA, RM, RN, bit, field, sign_extend};
use arm64::{AddrMode, DecodeError, Encoding, Extend, INSN_BYTES, Reg, SpReg, VecReg, Width};

const LITERAL_VEC: Encoding = Encoding::new(".. 011100 ........................");
const LITERAL: Encoding = Encoding::new(".. 011000 ........................");
const PAIR: Encoding = Encoding::new(".. 101 . 0 .........................");
const UNSIGNED_OFFSET: Encoding = Encoding::new(".. 111 . 01 ........................");
const UNSCALED_OFFSET: Encoding = Encoding::new(".. 111 . 00 .. 0 ......... 00 ..........");
const UNPRIVILEGED: Encoding = Encoding::new(".. 111 0 00 .. 0 ......... 10 ..........");
const INDEXED: Encoding = Encoding::new(".. 111 . 00 .. 0 .......... 1 ..........");
const LDR_PAC: Encoding = Encoding::new("11111000 .. 1 .......... 1 ..........");
const REG_OFFSET: Encoding = Encoding::new(".. 111 . 00 .. 1 ......... 10 ..........");

/// The memory that shares one tag.
const TAGGED_BYTES: u32 = 16;

pub fn decode(addr: u64, word: u32) -> Result<Option<LoadStore>, DecodeError> {
    if let Some(vs) = super::vec_struct::decode(word) {
        return Ok(Some(LoadStore::VecStruct(vs)));
    }
    if LITERAL_VEC.matches(word) {
        return decode_vec_literal(addr, word).map(Some);
    }
    if LITERAL.matches(word) {
        return Ok(decode_literal(addr, word));
    }
    if PAIR.matches(word) {
        return decode_pair(addr, word);
    }
    let imm9 = sign_extend(field(word, 12, 9), 9);
    if UNSIGNED_OFFSET.matches(word) {
        if is_prefetch_single(word) {
            return Ok(Some(LoadStore::Prefetch));
        }
        let imm12 = i64::from(field(word, 10, 12));
        let mode = |size: MemSize| AddrMode::UnsignedOffset(imm12 * i64::from(size.bytes()));
        return decode_single(addr, word, mode).map(Some);
    }
    if UNSCALED_OFFSET.matches(word) {
        if is_prefetch_single(word) {
            return Ok(Some(LoadStore::Prefetch));
        }
        return Ok(decode_single(addr, word, |_| AddrMode::UnsignedOffset(imm9)).ok());
    }
    if UNPRIVILEGED.matches(word) {
        return Ok(decode_single(addr, word, |_| AddrMode::UnsignedOffset(imm9)).ok());
    }
    if INDEXED.matches(word) {
        let mode = if bit(word, 11) { AddrMode::PreIndex(imm9) } else { AddrMode::PostIndex(imm9) };
        return decode_single(addr, word, |_| mode).map(Some);
    }
    if LDR_PAC.matches(word) {
        let raw = (u32::from(bit(word, 22)) << 9) | field(word, 12, 9);
        let off = sign_extend(raw, 10) * 8;
        let mode =
            if bit(word, 11) { AddrMode::PreIndex(off) } else { AddrMode::UnsignedOffset(off) };
        return Ok(Some(LoadStore::Gp {
            load: true,
            size: MemSize::X64,
            signed: None,
            rt: Reg::from_bits(word),
            rn: SpReg::from_bits(word >> RN),
            mode,
        }));
    }
    if REG_OFFSET.matches(word) {
        return decode_reg_offset(addr, word).map(Some);
    }
    Ok(None)
}

fn decode_vec_literal(addr: u64, word: u32) -> Result<LoadStore, DecodeError> {
    let size = wide_vec_size(field(word, 30, 2))
        .ok_or_else(|| DecodeError::new(addr, word, "reserved vector literal size"))?;
    let target = literal_target(addr, word);
    Ok(LoadStore::VecLiteral { size, vt: VecReg::from_bits(word), target })
}

fn decode_literal(addr: u64, word: u32) -> Option<LoadStore> {
    let (size, signed) = match field(word, 30, 2) {
        0 => (MemSize::W32, None),
        1 => (MemSize::X64, None),
        2 => (MemSize::W32, Some(Width::X64)),
        _ => return Some(LoadStore::Prefetch),
    };
    let target = literal_target(addr, word);
    Some(LoadStore::Literal { size, signed, rt: Reg::from_bits(word), target })
}

fn literal_target(addr: u64, word: u32) -> u64 {
    let insns = sign_extend(field(word, 5, 19), 19);
    addr.wrapping_add_signed(insns * INSN_BYTES as i64)
}

fn decode_pair(addr: u64, word: u32) -> Result<Option<LoadStore>, DecodeError> {
    let imm7 = sign_extend(field(word, 15, 7), 7);
    let kind = field(word, 23, 2);
    let mode = |bytes: u32| {
        let off = imm7 * i64::from(bytes);
        match kind {
            0 | 2 => OffsetMode::Offset(off),
            1 => OffsetMode::PostIndex(off),
            _ => OffsetMode::PreIndex(off),
        }
    };
    let load = bit(word, 22);
    let opc = field(word, 30, 2);
    let rn = SpReg::from_bits(word >> RN);
    if bit(word, 26) {
        let Some(size) = wide_vec_size(opc) else {
            return Ok(None);
        };
        return Ok(Some(LoadStore::VecPair {
            load,
            size,
            vt: VecReg::from_bits(word),
            vt2: VecReg::from_bits(word >> RA),
            rn,
            mode: mode(size.bytes()),
        }));
    }
    let (width, signed) = match (opc, load, kind) {
        (0, _, _) => (Width::W32, false),
        (1, true, 1..=3) => (Width::W32, true),
        (2, _, _) | (1, false, 1..=3) => (Width::X64, false),
        _ => return Err(DecodeError::new(addr, word, "unsupported pair load/store opc")),
    };
    // `stgp`, whose offset counts pairs.
    let stores_tag = opc == 1 && !load;
    Ok(Some(LoadStore::Pair {
        load,
        width,
        signed,
        rt: Reg::from_bits(word),
        rt2: Reg::from_bits(word >> RA),
        rn,
        mode: mode(if stores_tag { TAGGED_BYTES } else { width.bytes() }),
    }))
}

fn decode_reg_offset(addr: u64, word: u32) -> Result<LoadStore, DecodeError> {
    let extend = Extend::from_bits(field(word, 13, 3));
    if !matches!(extend, Extend::Uxtw | Extend::Uxtx | Extend::Sxtw | Extend::Sxtx) {
        return Err(DecodeError::new(addr, word, "invalid register-offset extend option"));
    }
    if is_prefetch_single(word) {
        return Ok(LoadStore::Prefetch);
    }
    let scaled = bit(word, 12);
    decode_single(addr, word, |size| AddrMode::RegOffset {
        rm: Reg::from_bits(word >> RM),
        extend,
        shift: if scaled { size.bytes().trailing_zeros() as u8 } else { 0 },
    })
}

const fn is_prefetch_single(word: u32) -> bool {
    !bit(word, 26) && field(word, 30, 2) == 3 && field(word, 22, 2) == 2
}

fn decode_single(
    addr: u64,
    word: u32,
    mode: impl Fn(MemSize) -> AddrMode,
) -> Result<LoadStore, DecodeError> {
    let rn = SpReg::from_bits(word >> RN);
    if bit(word, 26) {
        let (load, size) = decode_vec_size(addr, word)?;
        return Ok(LoadStore::Vec {
            load,
            size,
            vt: VecReg::from_bits(word),
            rn,
            mode: mode(size),
        });
    }
    let (load, size, signed) = decode_gp_size(addr, word)?;
    Ok(LoadStore::Gp { load, size, signed, rt: Reg::from_bits(word), rn, mode: mode(size) })
}

fn decode_gp_size(addr: u64, word: u32) -> Result<(bool, MemSize, Option<Width>), DecodeError> {
    let size = scalar_size(field(word, 30, 2));
    match (size, field(word, 22, 2)) {
        (_, 0) => Ok((false, size, None)),
        (_, 1) => Ok((true, size, None)),
        (MemSize::B8 | MemSize::H16 | MemSize::W32, 2) => Ok((true, size, Some(Width::X64))),
        (MemSize::B8 | MemSize::H16, 3) => Ok((true, size, Some(Width::W32))),
        _ => Err(DecodeError::new(addr, word, "reserved gp load/store opc")),
    }
}

fn decode_vec_size(addr: u64, word: u32) -> Result<(bool, MemSize), DecodeError> {
    let load = bit(word, 22);
    let size = field(word, 30, 2);
    match (bit(word, 23), size) {
        (false, _) => Ok((load, scalar_size(size))),
        (true, 0) => Ok((load, MemSize::Q128)),
        _ => Err(DecodeError::new(addr, word, "reserved vector load/store opc")),
    }
}

const fn scalar_size(bits: u32) -> MemSize {
    match bits {
        0 => MemSize::B8,
        1 => MemSize::H16,
        2 => MemSize::W32,
        _ => MemSize::X64,
    }
}

const fn wide_vec_size(bits: u32) -> Option<MemSize> {
    match bits {
        0 => Some(MemSize::W32),
        1 => Some(MemSize::X64),
        2 => Some(MemSize::Q128),
        _ => None,
    }
}
