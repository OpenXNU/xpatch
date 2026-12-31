use crate::classify::{classify_insn, is_testable_dp, op_tag};
use crate::{InstCase, Rng, State, make_temp_dir, runners};
use arm64::PhysReg;
use isa::{CaseKind, Insn};
use std::collections::HashSet;
use std::fs;
use std::process::Command;

const DEFAULT_SEED: u64 = 0x5241_4e44_4449_4646;
const DEFAULT_WORDS_PER_FORM: usize = 4;
const DEFAULT_INPUTS_PER_WORD: usize = 12;
const MAX_TRIES_PER_FORM: usize = 400;
const STATE_BYTES: usize = 200;

/// Halves, bfloats and singles of a similar size, so that sums depend on the rounding.
const SIMILAR_BASE: u64 = 0x3e00_3e00_3e00_3e00;
const SIMILAR_MASK: u64 = 0x81ff_81ff_81ff_81ff;

const INT_SPECIAL: &[u64] = &[
    0,
    1,
    u64::MAX,
    0x7fff,
    0x8000,
    0x7fff_ffff,
    0x8000_0000,
    i64::MAX as u64,
    i64::MIN as u64,
    0x8080_8080_8080_8080,
    0x7f7f_7f7f_7f7f_7f7f,
];
const F16_SPECIAL: &[u16] =
    &[0x0000, 0x8000, 0x3c00, 0xbc00, 0x3e00, 0x7bff, 0x7c00, 0xfc00, 0x7e00, 0x7c01, 0x0001];
const F32_SPECIAL: &[u32] = &[
    0x0000_0000,
    0x8000_0000,
    0x3f80_0000,
    0xbf80_0000,
    0x3fc0_0000,
    0x4f00_0000,
    0x7f80_0000,
    0xff80_0000,
    0x7fc0_0000,
    0x7f80_0001,
    0x0000_0001,
];
const F64_SPECIAL: &[u64] = &[
    0x0000_0000_0000_0000,
    0x8000_0000_0000_0000,
    0x3ff0_0000_0000_0000,
    0xbff0_0000_0000_0000,
    0x3ff8_0000_0000_0000,
    0x43e0_0000_0000_0000,
    0x7ff0_0000_0000_0000,
    0xfff0_0000_0000_0000,
    0x7ff8_0000_0000_0000,
    0x7ff0_0000_0000_0001,
    0x0000_0000_0000_0001,
];

#[test]
fn random_data_processing_against_qemu_aarch64() {
    let seed = env_u64("XPATCH_RAND_SEED", DEFAULT_SEED);
    let words_per_form = env_usize("XPATCH_RAND_WORDS", DEFAULT_WORDS_PER_FORM);
    let inputs_per_word = env_usize("XPATCH_RAND_INPUTS", DEFAULT_INPUTS_PER_WORD);
    eprintln!(
        "random differential seed = {seed:#018x}, words/form = {words_per_form}, inputs/word = {inputs_per_word}"
    );
    let mut rng = Rng(seed);
    let cases = generate_random_cases(&mut rng, words_per_form);
    assert!(cases.len() >= 1_000, "too few generated cases: {}", cases.len());
    eprintln!("generated {} random data-processing instructions", cases.len());

    let mut records: Vec<(usize, State)> = Vec::with_capacity(cases.len() * inputs_per_word);
    for (idx, tc) in cases.iter().enumerate() {
        for st in build_random_inputs(tc.kind, inputs_per_word, &mut rng) {
            records.push((idx, st));
        }
    }
    run_and_verify("rand-diff", &cases, &cases, &records);
}

/// `references` are the instructions that QEMU runs for each case.
pub(crate) fn run_and_verify(
    tag: &str,
    references: &[InstCase],
    cases: &[InstCase],
    records: &[(usize, State)],
) {
    let mut stdin_bytes = Vec::with_capacity(records.len() * (STATE_BYTES + 8));
    for (idx, st) in records {
        stdin_bytes.extend_from_slice(&(*idx as u64).to_le_bytes());
        st.encode(&mut stdin_bytes);
    }

    let tmp = make_temp_dir(tag);
    let in_path = tmp.join("inputs.bin");
    fs::write(&in_path, &stdin_bytes).unwrap();
    let arm_bin = runners::build_arm64_runner(&tmp, references);
    let x64_bin = runners::build_x64_runner(&tmp, cases);
    let arm_out = runners::run_arm64(&arm_bin, &in_path);
    let x64_out = runners::run_with_stdin(&mut Command::new(&x64_bin), &in_path);
    let _ = fs::remove_dir_all(&tmp);

    verify_outputs(cases, records, &arm_out, &x64_out);
}

fn verify_outputs(cases: &[InstCase], records: &[(usize, State)], arm_out: &[u8], x64_out: &[u8]) {
    assert_eq!(arm_out.len(), records.len() * STATE_BYTES);
    assert_eq!(x64_out.len(), records.len() * STATE_BYTES);
    let mut failures: Vec<String> = Vec::new();
    let mut seen_fail: HashSet<String> = HashSet::new();
    for (i, (cidx, _)) in records.iter().enumerate() {
        let a = State::decode(&arm_out[i * STATE_BYTES..(i + 1) * STATE_BYTES]);
        let b = State::decode(&x64_out[i * STATE_BYTES..(i + 1) * STATE_BYTES]);
        if let Err(msg) = check_states(&cases[*cidx], i, &a, &b) {
            let prefix =
                cases[*cidx].name.rsplit_once('_').map_or(cases[*cidx].name.as_str(), |(p, _)| p);
            if seen_fail.insert(prefix.to_string()) {
                failures.push(msg);
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} distinct form failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

fn check_states(tc: &InstCase, rec: usize, arm: &State, x64: &State) -> Result<(), String> {
    if arm.gp != x64.gp {
        return Err(format!(
            "GP mismatch on {} (#{rec}): arm={:x?} x64={:x?}",
            tc.name, arm.gp, x64.gp
        ));
    }
    if arm.mem != x64.mem {
        return Err(format!("MEM mismatch on {} (#{rec})", tc.name));
    }
    if arm.nzcv != x64.nzcv {
        return Err(format!(
            "NZCV mismatch on {} (#{rec}): arm={:#x} x64={:#x}",
            tc.name, arm.nzcv, x64.nzcv
        ));
    }
    for r in 0..4 {
        let ok = match tc.kind {
            CaseKind::FloatArith => crate::eq_fp_arith(arm.vec[r], x64.vec[r]),
            CaseKind::SimdFloatArith => crate::eq_simd_fp_arith(arm.vec[r], x64.vec[r]),
            _ => arm.vec[r] == x64.vec[r],
        };
        if !ok {
            return Err(format!(
                "VEC v{r} mismatch on {} (#{rec}): arm={:016x?} x64={:016x?}",
                tc.name, arm.vec[r], x64.vec[r]
            ));
        }
    }
    Ok(())
}

fn generate_random_cases(rng: &mut Rng, words_per_form: usize) -> Vec<InstCase> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for form in isa::coverage::forms() {
        if !matches!(form.class, "add_sub" | "logic" | "mul_div" | "cond" | "float" | "simd") {
            continue;
        }
        let Ok(base_insn) = isa::decode(0, form.sample) else {
            continue;
        };
        if !is_testable_dp(base_insn) {
            continue;
        }
        let base_tag = op_tag(base_insn);
        let mut added = 0;
        if regs_in_harness(base_insn) && seen.insert(form.sample) {
            out.push(InstCase {
                name: format!("{}_{:08x}", form.name, form.sample),
                words: vec![form.sample],
                kind: classify_insn(base_insn),
            });
            added += 1;
        }
        for _ in 0..MAX_TRIES_PER_FORM {
            if added >= words_per_form {
                break;
            }
            let cand = mutate_word(form.sample, rng);
            if seen.contains(&cand) {
                continue;
            }
            let Ok(insn) = isa::decode(0, cand) else {
                continue;
            };
            if op_tag(insn) != base_tag || !is_testable_dp(insn) || !regs_in_harness(insn) {
                continue;
            }
            seen.insert(cand);
            out.push(InstCase {
                name: format!("{}_{:08x}", form.name, cand),
                words: vec![cand],
                kind: classify_insn(insn),
            });
            added += 1;
        }
    }
    out
}

fn mutate_word(base: u32, rng: &mut Rng) -> u32 {
    let mut w = base;
    let r = rng.next();
    let is_simd_or_fp = matches!((base >> 25) & 0xf, 0x7 | 0xf);
    let mask_lo = |v: u64, allow_zr: bool| -> u32 {
        if is_simd_or_fp {
            (v & 3) as u32
        } else if allow_zr && (v & 0xf) == 15 {
            31
        } else {
            (v & 7) as u32
        }
    };
    let flip = if (r & 1) == 0 {
        (rng.next() as u32) & (rng.next() as u32) & 0xc0ff_fc00
    } else {
        (rng.next() as u32) & (rng.next() as u32) & (rng.next() as u32) & 0xc0ff_fc00
    };
    w ^= flip;
    let rd = mask_lo(r >> 4, true);
    let rn = mask_lo(r >> 8, true);
    w = (w & !0x03ff) | (rn << 5) | rd;
    if (r & 2) != 0 {
        w = (w & !(0x1f << 16)) | (mask_lo(r >> 12, true) << 16);
    }
    if (r & 4) != 0 {
        w = (w & !(0x1f << 10)) | (mask_lo(r >> 16, true) << 10);
    }
    w
}

fn regs_in_harness(insn: Insn) -> bool {
    let eff = isa::probe(0, insn);
    if eff.trace.sp.delta.is_some() || eff.trace.sp.escapes || eff.trace.sp.access.is_some() {
        return false;
    }
    let all = eff.trace.reads | eff.trace.writes;
    if all.contains(PhysReg::SP) {
        return false;
    }
    !(8..31).any(|r| all.contains(PhysReg::Gp(r)))
        && !(4..32).any(|v| all.contains(PhysReg::Vec(v)))
}

fn build_random_inputs(kind: CaseKind, count: usize, rng: &mut Rng) -> Vec<State> {
    let is_fp =
        matches!(kind, CaseKind::FloatArith | CaseKind::FloatExact | CaseKind::SimdFloatArith);
    (0..count)
        .map(|k| State {
            gp: core::array::from_fn(|j| {
                if k < 3 {
                    INT_SPECIAL[((rng.next() as usize) + j) % INT_SPECIAL.len()]
                } else {
                    rng.next()
                }
            }),
            vec: core::array::from_fn(|_| random_vec_input(is_fp, k, rng)),
            nzcv: ((k as u64) & 0xf) << 28,
            mem: [0u8; 64],
        })
        .collect()
}

fn random_vec_input(is_fp: bool, k: usize, rng: &mut Rng) -> [u64; 2] {
    let pick_f64 = |r: &mut Rng| F64_SPECIAL[(r.next() as usize) % F64_SPECIAL.len()];
    let pick_f32 = |r: &mut Rng| u64::from(F32_SPECIAL[(r.next() as usize) % F32_SPECIAL.len()]);
    let pick_f16 = |r: &mut Rng| u64::from(F16_SPECIAL[(r.next() as usize) % F16_SPECIAL.len()]);
    match (is_fp, k) {
        (true, 0) => [pick_f64(rng), pick_f64(rng)],
        (true, 1) => [pick_f32(rng) | (pick_f32(rng) << 32), pick_f32(rng) | (pick_f32(rng) << 32)],
        (true, 2) => [
            pick_f16(rng) | (pick_f16(rng) << 16) | (pick_f16(rng) << 32) | (pick_f16(rng) << 48),
            pick_f16(rng) | (pick_f16(rng) << 16) | (pick_f16(rng) << 32) | (pick_f16(rng) << 48),
        ],
        (true, 3) => core::array::from_fn(|_| (rng.next() & SIMILAR_MASK) | SIMILAR_BASE),
        (_, 0) => [
            INT_SPECIAL[(rng.next() as usize) % INT_SPECIAL.len()],
            INT_SPECIAL[(rng.next() as usize) % INT_SPECIAL.len()],
        ],
        _ => [rng.next(), rng.next()],
    }
}

fn env_u64(key: &str, default: u64) -> u64 {
    std::env::var(key)
        .ok()
        .and_then(|s| {
            s.strip_prefix("0x").map_or_else(|| s.parse().ok(), |h| u64::from_str_radix(h, 16).ok())
        })
        .unwrap_or(default)
}

fn env_usize(key: &str, default: usize) -> usize {
    std::env::var(key).ok().and_then(|s| s.parse().ok()).unwrap_or(default)
}
