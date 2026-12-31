use arm64::Encoding;

const FNV1A_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV1A_PRIME: u64 = 0x0100_0000_01b3;

const BRANCH: Encoding = Encoding::new(". 00101 ..........................");
const PC_RELATIVE: Encoding = Encoding::new("... 10000 ........................");
const BRANCH_OFFSET: u32 = 0x03ff_ffff;
const PC_RELATIVE_OFFSET: u32 = 0x60ff_ffe0;

/// Branch and page offsets move with every link, so they are left out.
#[must_use]
pub fn fingerprint_words(words: &[(u64, u32)]) -> u64 {
    let mut hash = FNV1A_OFFSET_BASIS;
    for &(_, word) in words {
        let norm = normalize_relocatable(word);
        for b in norm.to_le_bytes() {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(FNV1A_PRIME);
        }
    }
    hash
}

const fn normalize_relocatable(word: u32) -> u32 {
    if BRANCH.matches(word) {
        word & !BRANCH_OFFSET
    } else if PC_RELATIVE.matches(word) {
        word & !PC_RELATIVE_OFFSET
    } else {
        word
    }
}
