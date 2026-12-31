use crate::random::run_and_verify;
use crate::{InstCase, Rng, State, build_inputs};
use isa::{CaseKind, TestCase};

const SEED: u64 = 0x4650_4352_4650_5352;
/// Up, down, towards zero, and to the nearest number without subnormal ones.
const MODES: [u32; 4] = [0x40, 0x80, 0xc0, 0x100];
const CLEAR_FPCR: u32 = 0xd51b_441f;
const CLEAR_FPSR: u32 = 0xd51b_443f;
const READ_FPCR: u32 = 0xd53b_4406;
const READ_FPSR: u32 = 0xd53b_4427;
const WRITE_FPCR: u32 = 0xd51b_4407;
/// Instructions of which the flags are compared too.
const WITH_FLAGS: [&str; 12] = [
    "fadd_", "fsub_", "fmul_", "fdiv_", "fsqrt_", "fcvtzs_", "fcvtns_", "scvtf_", "ucvtf_",
    "frintx_", "frinti_", "fcvt_",
];

fn set_mode(mode: u32) -> [u32; 2] {
    [0xd2a0_0007 | mode << 5, WRITE_FPCR]
}

fn is_float(case: &TestCase) -> bool {
    matches!(case.kind, CaseKind::FloatArith | CaseKind::SimdFloatArith) && case.words.len() == 1
}

fn verify(name: &str, cases: &[InstCase]) {
    let mut rng = Rng(SEED);
    let mut records: Vec<(usize, State)> = Vec::new();
    for (index, case) in cases.iter().enumerate() {
        records.extend(build_inputs(case.kind, &mut rng).into_iter().map(|state| (index, state)));
    }
    run_and_verify(name, cases, cases, &records);
}

#[test]
fn rounding_modes() {
    let all = isa::all_cases();
    let cases = MODES.iter().flat_map(|&mode| {
        all.iter().filter(|case| is_float(case)).map(move |case| InstCase {
            name: format!("{}_mode_{mode:x}", case.name),
            words: [&set_mode(mode), case.words, &[READ_FPCR, CLEAR_FPCR]].concat(),
            kind: case.kind,
        })
    });
    verify("rounding", &cases.collect::<Vec<_>>());
}

#[test]
fn exception_flags() {
    let all = isa::all_cases();
    let cases = all.iter().filter(|case| {
        case.words.len() == 1 && WITH_FLAGS.iter().any(|name| case.name.starts_with(name))
    });
    let cases = cases.map(|case| InstCase {
        name: format!("{}_flags", case.name),
        words: [&[CLEAR_FPSR], case.words, &[READ_FPSR]].concat(),
        kind: case.kind,
    });
    verify("flags", &cases.collect::<Vec<_>>());
}
