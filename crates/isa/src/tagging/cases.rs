use crate::{CaseKind, TestCase, VarField};

const RD: VarField = VarField::Gp { shift: 0, allow_zr: true };
const RD_NOT_31: VarField = VarField::Gp { shift: 0, allow_zr: false };
const RN: VarField = VarField::Gp { shift: 5, allow_zr: false };
const RM: VarField = VarField::Gp { shift: 16, allow_zr: true };
const RM_NOT_31: VarField = VarField::Gp { shift: 16, allow_zr: false };
const OFFSET: VarField = VarField::Imm { shift: 16, width: 6 };
const TAG_OFFSET: VarField = VarField::Imm { shift: 10, width: 4 };

const fn case(
    name: &'static str,
    words: &'static [u32],
    kind: CaseKind,
    vary: &'static [VarField],
) -> TestCase {
    TestCase { name, words, kind, vary }
}

pub const CASES: &[TestCase] = &[
    case("addg", &[0x9180_0020], CaseKind::Integer, &[RD_NOT_31, RN, OFFSET, TAG_OFFSET]),
    case("subg", &[0xd180_0020], CaseKind::Integer, &[RD_NOT_31, RN, OFFSET, TAG_OFFSET]),
    case("irg", &[0x9ac2_1020], CaseKind::Integer, &[RD_NOT_31, RN, RM]),
    case("gmi", &[0x9ac2_1420], CaseKind::Integer, &[RD, RN, RM]),
    case("subp", &[0x9ac2_0020], CaseKind::Integer, &[RD, RN, RM_NOT_31]),
    case("subps", &[0xbac2_0020], CaseKind::Flags, &[RD, RN, RM_NOT_31]),
    case("ldg_stg", &[0xd920_0900, 0xd960_0108], CaseKind::Memory, &[]),
    case("stg_post_pre", &[0xd920_1508, 0xd93f_fd08], CaseKind::Memory, &[]),
    case("stzg", &[0xd960_1908], CaseKind::Memory, &[]),
    case("stzg_post", &[0xd960_1508], CaseKind::Memory, &[]),
    case("stz2g_pre", &[0xd9e0_1d08], CaseKind::Memory, &[]),
    case("st2g", &[0xd9a0_0908], CaseKind::Memory, &[]),
    case("stgp", &[0x6900_8500], CaseKind::Memory, &[]),
    case("stgp_post_pre", &[0x6880_8500, 0x69bf_8500], CaseKind::Memory, &[]),
    case("tco", &[0xd503_419f, 0xd503_409f], CaseKind::Integer, &[]),
    case("dc_gva", &[0xd50b_7468], CaseKind::Memory, &[]),
];
