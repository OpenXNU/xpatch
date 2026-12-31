use crate::{CaseKind, TestCase, VarField};

const GP_TWO_ZR: &[VarField] =
    &[VarField::Gp { shift: 0, allow_zr: false }, VarField::Gp { shift: 5, allow_zr: true }];
const GP_FLAGS_IMM: &[VarField] =
    &[VarField::Gp { shift: 0, allow_zr: true }, VarField::Gp { shift: 5, allow_zr: true }];
const GP_THREE: &[VarField] = &[
    VarField::Gp { shift: 0, allow_zr: true },
    VarField::Gp { shift: 5, allow_zr: true },
    VarField::Gp { shift: 16, allow_zr: true },
];
const MOV_WIDE: &[VarField] =
    &[VarField::Gp { shift: 0, allow_zr: true }, VarField::Imm { shift: 5, width: 16 }];
const BITFIELD: &[VarField] =
    &[VarField::Gp { shift: 0, allow_zr: true }, VarField::Gp { shift: 5, allow_zr: true }];

pub const CASES: &[TestCase] = &[
    TestCase {
        name: "and_imm_x64",
        words: &[0x9240_1c20],
        kind: CaseKind::Integer,
        vary: GP_TWO_ZR,
    },
    TestCase {
        name: "ands_imm_w32",
        words: &[0x7200_003f],
        kind: CaseKind::Flags,
        vary: GP_FLAGS_IMM,
    },
    TestCase {
        name: "orr_reg_x64",
        words: &[0xaa02_0020],
        kind: CaseKind::Integer,
        vary: GP_THREE,
    },
    TestCase {
        name: "eor_reg_lsr",
        words: &[0xca42_4420],
        kind: CaseKind::Integer,
        vary: GP_THREE,
    },
    TestCase {
        name: "bic_reg_w32",
        words: &[0x0a22_0020],
        kind: CaseKind::Integer,
        vary: GP_THREE,
    },
    TestCase { name: "movz_x64", words: &[0xd28f_82a0], kind: CaseKind::Integer, vary: MOV_WIDE },
    TestCase { name: "movn_x64", words: &[0x9299_37e0], kind: CaseKind::Integer, vary: MOV_WIDE },
    TestCase { name: "movk_lsl32", words: &[0xf2cf_3720], kind: CaseKind::Integer, vary: MOV_WIDE },
    TestCase { name: "ubfm_lsr29", words: &[0xd35d_fc20], kind: CaseKind::Integer, vary: BITFIELD },
    TestCase { name: "ubfm_lsl5", words: &[0xd37b_e820], kind: CaseKind::Integer, vary: BITFIELD },
    TestCase { name: "sbfm_sxtw", words: &[0x9340_7c20], kind: CaseKind::Integer, vary: BITFIELD },
    TestCase { name: "bfm_bfxil", words: &[0xb340_0c20], kind: CaseKind::Integer, vary: BITFIELD },
    TestCase { name: "lslv_x64", words: &[0x9ac2_2020], kind: CaseKind::Integer, vary: GP_THREE },
    TestCase { name: "rorv_w32", words: &[0x1ac2_2c20], kind: CaseKind::Integer, vary: GP_THREE },
    TestCase { name: "extr_w32", words: &[0x1382_1420], kind: CaseKind::Integer, vary: GP_THREE },
    TestCase { name: "extr_x64", words: &[0x93c2_4420], kind: CaseKind::Integer, vary: GP_THREE },
    TestCase { name: "rbit_w32", words: &[0x5ac0_0020], kind: CaseKind::Integer, vary: BITFIELD },
    TestCase { name: "rbit_x64", words: &[0xdac0_0020], kind: CaseKind::Integer, vary: BITFIELD },
    TestCase { name: "rev16_w32", words: &[0x5ac0_0420], kind: CaseKind::Integer, vary: BITFIELD },
    TestCase { name: "rev16_x64", words: &[0xdac0_0420], kind: CaseKind::Integer, vary: BITFIELD },
    TestCase { name: "rev32_x64", words: &[0xdac0_0820], kind: CaseKind::Integer, vary: BITFIELD },
    TestCase { name: "rev_w32", words: &[0x5ac0_0820], kind: CaseKind::Integer, vary: BITFIELD },
    TestCase { name: "rev_x64", words: &[0xdac0_0c20], kind: CaseKind::Integer, vary: BITFIELD },
    TestCase { name: "clz_w32", words: &[0x5ac0_1020], kind: CaseKind::Integer, vary: BITFIELD },
    TestCase { name: "clz_x64", words: &[0xdac0_1020], kind: CaseKind::Integer, vary: BITFIELD },
    TestCase { name: "cls_w32", words: &[0x5ac0_1420], kind: CaseKind::Integer, vary: BITFIELD },
    TestCase { name: "cls_x64", words: &[0xdac0_1420], kind: CaseKind::Integer, vary: BITFIELD },
    TestCase { name: "rmif", words: &[0xba03_842f], kind: CaseKind::Flags, vary: &[] },
    TestCase { name: "setf8", words: &[0x3a00_082d], kind: CaseKind::Flags, vary: &[] },
    TestCase { name: "setf16", words: &[0x3a00_482d], kind: CaseKind::Flags, vary: &[] },
    TestCase {
        name: "pacia_autia",
        words: &[0x9240_bc00, 0xdac1_0020, 0xdac1_1020],
        kind: CaseKind::Integer,
        vary: &[],
    },
    TestCase {
        name: "pacib_autib",
        words: &[0x9240_bc00, 0xdac1_0420, 0xdac1_1420],
        kind: CaseKind::Integer,
        vary: &[],
    },
    TestCase {
        name: "pacda_autda",
        words: &[0x9240_bc00, 0xdac1_0820, 0xdac1_1820],
        kind: CaseKind::Integer,
        vary: &[],
    },
    TestCase {
        name: "pacdb_autdb",
        words: &[0x9240_bc00, 0xdac1_0c20, 0xdac1_1c20],
        kind: CaseKind::Integer,
        vary: &[],
    },
    TestCase {
        name: "paciz_autiz_all",
        words: &[
            0x9240_bc00,
            0xdac1_23e0,
            0xdac1_33e0,
            0xdac1_27e0,
            0xdac1_37e0,
            0xdac1_2be0,
            0xdac1_3be0,
            0xdac1_2fe0,
            0xdac1_3fe0,
        ],
        kind: CaseKind::Integer,
        vary: &[],
    },
    TestCase {
        name: "xpaci_xpacd",
        words: &[0x9240_bc00, 0xdac1_0020, 0xdac1_43e0, 0xdac1_0820, 0xdac1_47e0],
        kind: CaseKind::Integer,
        vary: &[],
    },
];
