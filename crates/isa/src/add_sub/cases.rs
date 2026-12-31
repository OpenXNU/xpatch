use crate::{CaseKind, TestCase, VarField};

const GP_DST_SRC: &[VarField] =
    &[VarField::Gp { shift: 0, allow_zr: false }, VarField::Gp { shift: 5, allow_zr: false }];
const GP_FLAGS_IMM: &[VarField] = &[
    VarField::Gp { shift: 0, allow_zr: true },
    VarField::Gp { shift: 5, allow_zr: false },
    VarField::Imm { shift: 10, width: 12 },
];
const GP_THREE: &[VarField] = &[
    VarField::Gp { shift: 0, allow_zr: true },
    VarField::Gp { shift: 5, allow_zr: true },
    VarField::Gp { shift: 16, allow_zr: true },
];
const GP_EXT: &[VarField] = &[
    VarField::Gp { shift: 0, allow_zr: false },
    VarField::Gp { shift: 5, allow_zr: false },
    VarField::Gp { shift: 16, allow_zr: true },
];

pub const CASES: &[TestCase] = &[
    TestCase {
        name: "add_imm_x64",
        words: &[0x9100_4420],
        kind: CaseKind::Integer,
        vary: GP_DST_SRC,
    },
    TestCase {
        name: "add_imm_lsl12",
        words: &[0x9140_0c20],
        kind: CaseKind::Integer,
        vary: GP_DST_SRC,
    },
    TestCase {
        name: "sub_imm_w32",
        words: &[0x5100_0440],
        kind: CaseKind::Integer,
        vary: GP_DST_SRC,
    },
    TestCase {
        name: "adds_imm_x64",
        words: &[0xb100_0420],
        kind: CaseKind::Flags,
        vary: GP_FLAGS_IMM,
    },
    TestCase {
        name: "subs_imm_x64",
        words: &[0xf100_0420],
        kind: CaseKind::Flags,
        vary: GP_FLAGS_IMM,
    },
    TestCase {
        name: "add_reg_lsl",
        words: &[0x8b02_0c20],
        kind: CaseKind::Integer,
        vary: GP_THREE,
    },
    TestCase {
        name: "add_reg_asr",
        words: &[0x8b82_0420],
        kind: CaseKind::Integer,
        vary: GP_THREE,
    },
    TestCase {
        name: "sub_reg_x64",
        words: &[0xcb02_0020],
        kind: CaseKind::Integer,
        vary: GP_THREE,
    },
    TestCase { name: "adds_reg_w32", words: &[0x2b02_0020], kind: CaseKind::Flags, vary: GP_THREE },
    TestCase {
        name: "subs_reg_x64_xzr",
        words: &[0xeb02_003f],
        kind: CaseKind::Flags,
        vary: GP_THREE,
    },
    TestCase { name: "add_ext_sxtw", words: &[0x8b22_c820], kind: CaseKind::Integer, vary: GP_EXT },
    TestCase { name: "adc_w32", words: &[0x1a02_0020], kind: CaseKind::Flags, vary: GP_THREE },
    TestCase { name: "adcs_x64", words: &[0xba02_0020], kind: CaseKind::Flags, vary: GP_THREE },
    TestCase { name: "sbc_w32", words: &[0x5a02_0020], kind: CaseKind::Flags, vary: GP_THREE },
    TestCase { name: "sbcs_x64", words: &[0xfa02_0020], kind: CaseKind::Flags, vary: GP_THREE },
];
