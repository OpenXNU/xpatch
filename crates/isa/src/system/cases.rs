use crate::{CaseKind, TestCase, VarField};

const GP_RT: &[VarField] = &[VarField::Gp { shift: 0, allow_zr: true }];

pub const CASES: &[TestCase] = &[
    TestCase { name: "mrs_nzcv", words: &[0xd53b_4200], kind: CaseKind::Flags, vary: GP_RT },
    TestCase { name: "msr_nzcv", words: &[0xd51b_4200], kind: CaseKind::Flags, vary: GP_RT },
    TestCase {
        name: "msr_mrs_nzcv_roundtrip",
        words: &[0xd51b_4200, 0xd53b_4201],
        kind: CaseKind::Integer,
        vary: &[],
    },
    TestCase {
        name: "msr_mrs_dit_roundtrip",
        words: &[0xd503_415f, 0xd53b_42a0, 0xd503_405f, 0xd53b_42a1],
        kind: CaseKind::Integer,
        vary: &[],
    },
];
