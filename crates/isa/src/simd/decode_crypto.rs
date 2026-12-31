use super::{CryptoOp, SimdOp};
use arm64::bits::{RM, RN, bit, field};
use arm64::{Encoding, VecReg};

const PMUL: Encoding = Encoding::new("0 . 101110001 ..... 100111 ..........");
const PMULL: Encoding = Encoding::new("0 . 001110 .. 1 ..... 111000 ..........");
const AES: Encoding = Encoding::new("010011100010100001 .. 10 ..........");
const SHA2_REG: Encoding = Encoding::new("010111100010100000 .. 10 ..........");
const SHA3_REG: Encoding = Encoding::new("01011110000 ..... 0 ... 00 ..........");
const SHA512_3: Encoding = Encoding::new("11001110011 ..... 1000 .. ..........");
const SHA512_SU0: Encoding = Encoding::new("1100111011000000100000 ..........");
const CRYPTO4: Encoding = Encoding::new("1100111000 . ..... 0 ..... ..........");
const XAR: Encoding = Encoding::new("11001110100 ..... ...... ..........");

pub(super) fn decode_crypto(word: u32) -> Option<SimdOp> {
    let vd = VecReg::from_bits(word);
    let vn = VecReg::from_bits(word >> RN);
    let vm = VecReg::from_bits(word >> RM);
    let va = VecReg::from_bits(word >> 10);
    if PMUL.matches(word) {
        return Some(crypto(CryptoOp::Pmul { q: bit(word, 30) }, vd, vn, vm, va, 0));
    }
    if PMULL.matches(word) {
        let high = bit(word, 30);
        let op = match field(word, 22, 2) {
            0 => CryptoOp::Pmull8 { high },
            3 => CryptoOp::Pmull64 { high },
            _ => return None,
        };
        return Some(crypto(op, vd, vn, vm, va, 0));
    }
    if AES.matches(word) {
        let op = match field(word, 12, 2) {
            0 => CryptoOp::Aese,
            1 => CryptoOp::Aesd,
            2 => CryptoOp::Aesmc,
            _ => CryptoOp::Aesimc,
        };
        return Some(crypto(op, vd, vn, vm, va, 0));
    }
    decode_sha_and_sha3(word, vd, vn, vm, va)
}

fn decode_sha_and_sha3(
    word: u32,
    vd: VecReg,
    vn: VecReg,
    vm: VecReg,
    va: VecReg,
) -> Option<SimdOp> {
    if SHA2_REG.matches(word) {
        let op = match field(word, 12, 2) {
            0 => CryptoOp::Sha1h,
            1 => CryptoOp::Sha1su1,
            2 => CryptoOp::Sha256su0,
            _ => return None,
        };
        return Some(crypto(op, vd, vn, vm, va, 0));
    }
    if SHA3_REG.matches(word) {
        let op = match field(word, 12, 3) {
            0 => CryptoOp::Sha1c,
            1 => CryptoOp::Sha1p,
            2 => CryptoOp::Sha1m,
            3 => CryptoOp::Sha1su0,
            4 => CryptoOp::Sha256h,
            5 => CryptoOp::Sha256h2,
            6 => CryptoOp::Sha256su1,
            _ => return None,
        };
        return Some(crypto(op, vd, vn, vm, va, 0));
    }
    if SHA512_3.matches(word) {
        let op = match field(word, 10, 2) {
            0 => CryptoOp::Sha512h,
            1 => CryptoOp::Sha512h2,
            2 => CryptoOp::Sha512su1,
            _ => CryptoOp::Rax1,
        };
        return Some(crypto(op, vd, vn, vm, va, 0));
    }
    if SHA512_SU0.matches(word) {
        return Some(crypto(CryptoOp::Sha512su0, vd, vn, vm, va, 0));
    }
    if CRYPTO4.matches(word) {
        let op = if bit(word, 21) { CryptoOp::Bcax } else { CryptoOp::Eor3 };
        return Some(crypto(op, vd, vn, vm, va, 0));
    }
    if XAR.matches(word) {
        return Some(crypto(CryptoOp::Xar, vd, vn, vm, va, field(word, 10, 6) as u8));
    }
    None
}

const fn crypto(op: CryptoOp, vd: VecReg, vn: VecReg, vm: VecReg, va: VecReg, imm: u8) -> SimdOp {
    SimdOp::Crypto { op, vd, vn, vm, va, imm }
}
