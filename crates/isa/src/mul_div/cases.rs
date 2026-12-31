use crate::{CaseKind, TestCase, VarField};

const GP_FOUR: &[VarField] = &[
    VarField::Gp { shift: 0, allow_zr: true },
    VarField::Gp { shift: 5, allow_zr: true },
    VarField::Gp { shift: 10, allow_zr: true },
    VarField::Gp { shift: 16, allow_zr: true },
];
const GP_THREE: &[VarField] = &[
    VarField::Gp { shift: 0, allow_zr: true },
    VarField::Gp { shift: 5, allow_zr: true },
    VarField::Gp { shift: 16, allow_zr: true },
];

pub const CASES: &[TestCase] = &[
    TestCase { name: "madd_x64", words: &[0x9b02_0c20], kind: CaseKind::Integer, vary: GP_FOUR },
    TestCase { name: "msub_x64", words: &[0x9b02_8c20], kind: CaseKind::Integer, vary: GP_FOUR },
    TestCase { name: "umaddl", words: &[0x9ba2_0c20], kind: CaseKind::Integer, vary: GP_FOUR },
    TestCase { name: "smaddl", words: &[0x9b22_0c20], kind: CaseKind::Integer, vary: GP_FOUR },
    TestCase { name: "smulh", words: &[0x9b42_7c20], kind: CaseKind::Integer, vary: GP_THREE },
    TestCase { name: "umulh", words: &[0x9bc2_7c20], kind: CaseKind::Integer, vary: GP_THREE },
    TestCase { name: "sdiv_x64", words: &[0x9ac2_0c20], kind: CaseKind::Integer, vary: GP_THREE },
    TestCase { name: "udiv_w32", words: &[0x1ac2_0820], kind: CaseKind::Integer, vary: GP_THREE },
    TestCase { name: "crc32b", words: &[0x1ac2_4020], kind: CaseKind::Integer, vary: GP_THREE },
    TestCase { name: "crc32h", words: &[0x1ac2_4420], kind: CaseKind::Integer, vary: GP_THREE },
    TestCase { name: "crc32w", words: &[0x1ac2_4820], kind: CaseKind::Integer, vary: GP_THREE },
    TestCase { name: "crc32x", words: &[0x9ac2_4c20], kind: CaseKind::Integer, vary: GP_THREE },
    TestCase { name: "crc32cb", words: &[0x1ac2_5020], kind: CaseKind::Integer, vary: GP_THREE },
    TestCase { name: "crc32ch", words: &[0x1ac2_5420], kind: CaseKind::Integer, vary: GP_THREE },
    TestCase { name: "crc32cw", words: &[0x1ac2_5820], kind: CaseKind::Integer, vary: GP_THREE },
    TestCase { name: "crc32cx", words: &[0x9ac2_5c20], kind: CaseKind::Integer, vary: GP_THREE },
];
