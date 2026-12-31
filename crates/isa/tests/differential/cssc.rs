use crate::random::run_and_verify;
use crate::{InstCase, Rng, State, build_inputs};
use isa::CaseKind;

const SEED: u64 = 0x4353_5343_4353_5343;
const X: u32 = 1 << 31;
/// Registers that the runner does not compare.
const TEMP: u32 = 10;
const TEMP_VEC: u32 = 16;
const SAVE_FLAGS: u32 = 0xd53b_4209;
const RESTORE_FLAGS: u32 = 0xd51b_4209;
const REGISTERS: [[u32; 3]; 5] = [[0, 1, 2], [3, 3, 4], [5, 6, 5], [7, 7, 7], [0, 31, 1]];
const IMMEDIATES: [u32; 7] = [0, 1, 2, 63, 0x7f, 0x80, 0xff];
/// Bits of the instruction and the condition under which the first operand is the result.
const MIN_MAX: [(u32, u32); 4] = [(0, 12), (1, 8), (2, 11), (3, 3)];

/// QEMU does not know these instructions. It runs longer sequences with the same result.
#[test]
fn cssc_against_older_instructions() {
    let mut words = Vec::new();
    for size in [0, X] {
        for [rd, rn, rm] in REGISTERS {
            let regs = rn << 5 | rd;
            for (op, cond) in MIN_MAX {
                words.push((
                    size | 0x1ac0_6000 | rm << 16 | op << 10 | regs,
                    vec![compare(size, rn, rm), select(size, rd, rn, rm, cond)],
                ));
                for imm in IMMEDIATES {
                    words.push((
                        size | 0x11c0_0000 | op << 18 | imm << 10 | regs,
                        vec![
                            load_immediate(imm, op % 2 == 0),
                            compare(size, rn, TEMP),
                            select(size, rd, rn, TEMP, cond),
                        ],
                    ));
                }
            }
            let unary = size | 0x5ac0_0000 | regs;
            words.push((unary | 0x1800, count_trailing_zeros(size, rd, rn)));
            words.push((unary | 0x1c00, count_ones(size, rd, rn)));
            words.push((unary | 0x2000, absolute(size, rd, rn)));
        }
    }
    let case = |word: u32, words| InstCase {
        name: format!("cssc_{word:08x}"),
        words,
        kind: CaseKind::Integer,
    };
    let cases: Vec<InstCase> = words.iter().map(|&(word, _)| case(word, vec![word])).collect();
    let references: Vec<InstCase> = words
        .into_iter()
        .map(|(word, body)| case(word, [vec![SAVE_FLAGS], body, vec![RESTORE_FLAGS]].concat()))
        .collect();
    let mut rng = Rng(SEED);
    let mut records: Vec<(usize, State)> = Vec::new();
    for (index, case) in cases.iter().enumerate() {
        records.extend(build_inputs(case.kind, &mut rng).into_iter().map(|state| (index, state)));
    }
    run_and_verify("cssc", &references, &cases, &records);
}

fn compare(size: u32, rn: u32, rm: u32) -> u32 {
    size | 0x6b00_001f | rm << 16 | rn << 5
}

fn select(size: u32, rd: u32, rn: u32, rm: u32, cond: u32) -> u32 {
    size | 0x1a80_0000 | rm << 16 | cond << 12 | rn << 5 | rd
}

fn load_immediate(imm: u32, signed: bool) -> u32 {
    if signed && imm >= 0x80 {
        0x9280_0000 | (0xff - imm) << 5 | TEMP
    } else {
        0xd280_0000 | imm << 5 | TEMP
    }
}

fn count_trailing_zeros(size: u32, rd: u32, rn: u32) -> Vec<u32> {
    vec![size | 0x5ac0_0000 | rn << 5 | TEMP, size | 0x5ac0_1000 | TEMP << 5 | rd]
}

fn count_ones(size: u32, rd: u32, rn: u32) -> Vec<u32> {
    let vec_regs = TEMP_VEC << 5 | TEMP_VEC;
    vec![
        size | 0x2a00_03e0 | rn << 16 | TEMP,
        0x9e67_0000 | TEMP << 5 | TEMP_VEC,
        0x0e20_5800 | vec_regs,
        0x0e31_b800 | vec_regs,
        0x1e26_0000 | TEMP_VEC << 5 | rd,
    ]
}

fn absolute(size: u32, rd: u32, rn: u32) -> Vec<u32> {
    let condition_plus = 5 << 12;
    vec![
        size | 0x7100_001f | rn << 5,
        size | 0x5a80_0400 | rn << 16 | condition_plus | rn << 5 | rd,
    ]
}
