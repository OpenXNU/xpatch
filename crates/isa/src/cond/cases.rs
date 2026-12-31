use crate::{CaseKind, TestCase, VarField};

const CSEL_VARY: &[VarField] = &[
    VarField::Gp { shift: 0, allow_zr: true },
    VarField::Gp { shift: 5, allow_zr: true },
    VarField::Gp { shift: 16, allow_zr: true },
    VarField::Cond { shift: 12 },
];
const CCMP_REG_VARY: &[VarField] = &[
    VarField::Imm { shift: 0, width: 4 },
    VarField::Gp { shift: 5, allow_zr: true },
    VarField::Cond { shift: 12 },
    VarField::Gp { shift: 16, allow_zr: true },
];
const CCMP_IMM_VARY: &[VarField] = &[
    VarField::Imm { shift: 0, width: 4 },
    VarField::Gp { shift: 5, allow_zr: true },
    VarField::Cond { shift: 12 },
    VarField::Imm { shift: 16, width: 5 },
];

pub const CASES: &[TestCase] = &[
    TestCase { name: "csel_ge", words: &[0x9a82_a020], kind: CaseKind::Flags, vary: CSEL_VARY },
    TestCase { name: "csinc_ne", words: &[0x1a82_1420], kind: CaseKind::Flags, vary: CSEL_VARY },
    TestCase { name: "csinv_lt", words: &[0xda82_b020], kind: CaseKind::Flags, vary: CSEL_VARY },
    TestCase { name: "csneg_eq", words: &[0xda82_0420], kind: CaseKind::Flags, vary: CSEL_VARY },
    TestCase {
        name: "ccmp_reg_ne",
        words: &[0xfa42_1025],
        kind: CaseKind::Flags,
        vary: CCMP_REG_VARY,
    },
    TestCase {
        name: "ccmp_imm_eq",
        words: &[0xfa43_082a],
        kind: CaseKind::Flags,
        vary: CCMP_IMM_VARY,
    },
    TestCase { name: "cfinv", words: &[0xd500_401f], kind: CaseKind::Flags, vary: &[] },
    TestCase { name: "axflag", words: &[0xd500_405f], kind: CaseKind::Flags, vary: &[] },
    TestCase { name: "xaflag", words: &[0xd500_403f], kind: CaseKind::Flags, vary: &[] },
];
