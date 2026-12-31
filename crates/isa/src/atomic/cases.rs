use crate::{CaseKind, TestCase, VarField};

const RMW_VARY: &[VarField] =
    &[VarField::Gp { shift: 0, allow_zr: true }, VarField::Gp { shift: 16, allow_zr: true }];

pub const CASES: &[TestCase] = &[
    TestCase { name: "ldaddal_x64", words: &[0xf8e0_0101], kind: CaseKind::Atomic, vary: RMW_VARY },
    TestCase { name: "ldaddb", words: &[0x3820_0101], kind: CaseKind::Atomic, vary: RMW_VARY },
    TestCase { name: "ldclrh", words: &[0x7820_1101], kind: CaseKind::Atomic, vary: RMW_VARY },
    TestCase { name: "ldeor_w32", words: &[0xb820_2101], kind: CaseKind::Atomic, vary: RMW_VARY },
    TestCase { name: "ldset_x64", words: &[0xf820_3101], kind: CaseKind::Atomic, vary: RMW_VARY },
    TestCase { name: "ldsmax_w32", words: &[0xb820_4101], kind: CaseKind::Atomic, vary: RMW_VARY },
    TestCase { name: "ldsmin_x64", words: &[0xf820_5101], kind: CaseKind::Atomic, vary: RMW_VARY },
    TestCase { name: "ldumaxb", words: &[0x3820_6101], kind: CaseKind::Atomic, vary: RMW_VARY },
    TestCase { name: "lduminh", words: &[0x7820_7101], kind: CaseKind::Atomic, vary: RMW_VARY },
    TestCase { name: "swpal_w32", words: &[0xb8e0_8101], kind: CaseKind::Atomic, vary: RMW_VARY },
    TestCase { name: "swpb", words: &[0x3820_8101], kind: CaseKind::Atomic, vary: RMW_VARY },
    TestCase { name: "cas_w32", words: &[0x88a0_7d01], kind: CaseKind::Atomic, vary: RMW_VARY },
    TestCase { name: "casal_x64", words: &[0xc8e0_fd01], kind: CaseKind::Atomic, vary: RMW_VARY },
    TestCase { name: "casb", words: &[0x08a0_7d01], kind: CaseKind::Atomic, vary: RMW_VARY },
    TestCase { name: "cash", words: &[0x48a0_7d01], kind: CaseKind::Atomic, vary: RMW_VARY },
    TestCase { name: "casp_w32", words: &[0x0820_7d02], kind: CaseKind::Atomic, vary: &[] },
    TestCase { name: "caspal_x64", words: &[0x4860_fd02], kind: CaseKind::Atomic, vary: &[] },
    TestCase {
        name: "stlr_ldar_x64",
        words: &[0xc89f_fd00, 0xc8df_fd01],
        kind: CaseKind::Atomic,
        vary: &[],
    },
    TestCase {
        name: "stlrb_ldaprb_ldarh",
        words: &[0x089f_fd00, 0x38bf_c101, 0x48df_fd02],
        kind: CaseKind::Atomic,
        vary: &[],
    },
    TestCase {
        name: "stlur_ldapur_ldapursb",
        words: &[0xd900_8100, 0xd940_8101, 0x1980_8102],
        kind: CaseKind::Atomic,
        vary: &[],
    },
    TestCase {
        name: "ldxr_stxr_w32",
        words: &[0x885f_7d00, 0x1100_0400, 0x8802_7d00],
        kind: CaseKind::Atomic,
        vary: &[],
    },
    TestCase {
        name: "ldaxr_stlxr_x64",
        words: &[0xc85f_fd00, 0x9100_1400, 0xc802_fd00],
        kind: CaseKind::Atomic,
        vary: &[],
    },
    TestCase {
        name: "ldxr_clrex_stxr",
        words: &[0xc85f_7d00, 0xd503_3f5f, 0xc802_7d00],
        kind: CaseKind::Atomic,
        vary: &[],
    },
    TestCase {
        name: "ldaxp_stlxp_w32",
        words: &[0x887f_8500, 0x1100_0400, 0x8822_8500],
        kind: CaseKind::Atomic,
        vary: &[],
    },
    TestCase {
        name: "ldaxp_stlxp_x64",
        words: &[0xc87f_8500, 0x9100_0400, 0xc822_8500],
        kind: CaseKind::Atomic,
        vary: &[],
    },
    TestCase { name: "dmb_ish", words: &[0xd503_3bbf], kind: CaseKind::Atomic, vary: &[] },
    TestCase {
        name: "isb_sb",
        words: &[0xd503_3fdf, 0xd503_30ff],
        kind: CaseKind::Atomic,
        vary: &[],
    },
];
