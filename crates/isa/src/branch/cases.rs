use crate::{CaseKind, TestCase};

pub const CASES: &[TestCase] = &[
    TestCase {
        name: "cbz_branch",
        words: &[0xb400_0040, 0x9100_0400, 0xd503_201f],
        kind: CaseKind::Integer,
        vary: &[],
    },
    TestCase {
        name: "cbnz_w32",
        words: &[0x3500_0041, 0x9100_0800, 0xd503_201f],
        kind: CaseKind::Integer,
        vary: &[],
    },
    TestCase {
        name: "b_ne_after_subs",
        words: &[0xeb01_001f, 0x5400_0041, 0xd280_00e0, 0xd503_201f],
        kind: CaseKind::Flags,
        vary: &[],
    },
    TestCase {
        name: "tbz_bit3",
        words: &[0x3618_0040, 0x9100_1400, 0xd503_201f],
        kind: CaseKind::Integer,
        vary: &[],
    },
    TestCase { name: "hint_nop", words: &[0xd503_201f], kind: CaseKind::Integer, vary: &[] },
];
