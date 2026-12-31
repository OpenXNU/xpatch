use crate::random::run_and_verify;
use crate::{InstCase, Rng, State, build_inputs};
use isa::CaseKind;

const SEED: u64 = 0x5354_5255_4354_5331;
const X8_BASE: u32 = 8 << 5;
const Q: u32 = 1 << 30;
const LOAD: u32 = 1 << 22;
const POST_INDEX: u32 = 1 << 23 | 31 << 16;
const MULTIPLE: u32 = 0x0c00_0000;
const SINGLE: u32 = 0x0d00_0000;
const TWO_OR_FOUR: u32 = 1 << 21;

#[test]
fn structure_loads_and_stores_against_qemu_aarch64() {
    let mut rng = Rng(SEED);
    let cases: Vec<InstCase> = structure_words()
        .filter(|&word| isa::decode(0, word).is_ok())
        .map(|word| InstCase {
            name: format!("structure_{word:08x}"),
            words: vec![word],
            kind: CaseKind::Memory,
        })
        .collect();
    assert!(cases.len() > 700, "too few structure forms: {}", cases.len());
    let mut records: Vec<(usize, State)> = Vec::new();
    for (index, case) in cases.iter().enumerate() {
        records.extend(build_inputs(case.kind, &mut rng).into_iter().map(|state| (index, state)));
    }
    run_and_verify("structures", &cases, &cases, &records);
}

/// Every opcode, size, lane and register count, starting at v0 so that at most v3 is used.
fn structure_words() -> impl Iterator<Item = u32> {
    let forms = [MULTIPLE, SINGLE, SINGLE | TWO_OR_FOUR];
    forms.into_iter().flat_map(|form| {
        [0, Q].into_iter().flat_map(move |q| {
            [0, LOAD, POST_INDEX, LOAD | POST_INDEX].into_iter().flat_map(move |mode| {
                (0..64u32).map(move |opcode_size| form | q | mode | opcode_size << 10 | X8_BASE)
            })
        })
    })
}
