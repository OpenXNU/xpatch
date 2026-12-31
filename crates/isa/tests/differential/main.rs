#![forbid(unsafe_code)]

mod classify;
mod cssc;
mod environment;
mod random;
mod runners;
mod structures;

use isa::{CaseKind, TestCase, VarField};
use std::fs;
use std::path::PathBuf;
use std::process::Command;

const SEED: u64 = 0x5850_4154_4348_0011;
const STATE_BYTES: usize = 200;

const INT_EDGES: &[u64] =
    &[0, 1, u64::MAX, 0x7fff_ffff, 0x8000_0000, i64::MAX as u64, i64::MIN as u64, 31, 32, 63, 64];

#[derive(Clone)]
pub struct InstCase {
    pub name: String,
    pub words: Vec<u32>,
    pub kind: CaseKind,
}

#[derive(Clone)]
pub(crate) struct State {
    pub(crate) gp: [u64; 8],
    pub(crate) vec: [[u64; 2]; 4],
    pub(crate) nzcv: u64,
    pub(crate) mem: [u8; 64],
}

impl State {
    pub(crate) fn encode(&self, out: &mut Vec<u8>) {
        for g in self.gp {
            out.extend_from_slice(&g.to_le_bytes());
        }
        for v in self.vec {
            out.extend_from_slice(&v[0].to_le_bytes());
            out.extend_from_slice(&v[1].to_le_bytes());
        }
        out.extend_from_slice(&self.nzcv.to_le_bytes());
        out.extend_from_slice(&self.mem);
    }

    pub(crate) fn decode(b: &[u8]) -> Self {
        let u64_at = |o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap());
        let gp = core::array::from_fn(|i| u64_at(i * 8));
        let vec = core::array::from_fn(|i| [u64_at(64 + i * 16), u64_at(72 + i * 16)]);
        let mut mem = [0u8; 64];
        mem.copy_from_slice(&b[136..200]);
        Self { gp, vec, nzcv: u64_at(128), mem }
    }
}

pub(crate) struct Rng(pub(crate) u64);
impl Rng {
    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
}

#[test]
fn differential_against_qemu_aarch64() {
    eprintln!("differential seed = {SEED:#018x}");
    let mut rng = Rng(SEED);
    let cases = instantiate_cases(&isa::all_cases(), &mut rng);
    assert!(!cases.is_empty());

    let mut records: Vec<(usize, State)> = Vec::new();
    for (idx, tc) in cases.iter().enumerate() {
        for st in build_inputs(tc.kind, &mut rng) {
            records.push((idx, st));
        }
    }
    let mut stdin_bytes = Vec::with_capacity(records.len() * (STATE_BYTES + 8));
    for (idx, st) in &records {
        stdin_bytes.extend_from_slice(&(*idx as u64).to_le_bytes());
        st.encode(&mut stdin_bytes);
    }

    let tmp = make_temp_dir("diff");
    let in_path = tmp.join("inputs.bin");
    fs::write(&in_path, &stdin_bytes).unwrap();
    let arm_bin = runners::build_arm64_runner(&tmp, &cases);
    let x64_bin = runners::build_x64_runner(&tmp, &cases);
    let arm_out = runners::run_arm64(&arm_bin, &in_path);
    let x64_out = runners::run_with_stdin(&mut Command::new(&x64_bin), &in_path);
    let _ = fs::remove_dir_all(&tmp);

    assert_eq!(arm_out.len(), records.len() * STATE_BYTES);
    assert_eq!(x64_out.len(), records.len() * STATE_BYTES);
    for (i, (cidx, _)) in records.iter().enumerate() {
        let a = State::decode(&arm_out[i * STATE_BYTES..(i + 1) * STATE_BYTES]);
        let b = State::decode(&x64_out[i * STATE_BYTES..(i + 1) * STATE_BYTES]);
        compare_states(&cases[*cidx], i, &a, &b);
    }
}

fn instantiate_cases(raw: &[&TestCase], rng: &mut Rng) -> Vec<InstCase> {
    let mut out = Vec::new();
    for tc in raw {
        out.push(InstCase { name: tc.name.to_string(), words: tc.words.to_vec(), kind: tc.kind });
        if tc.words.len() != 1 || tc.vary.is_empty() {
            continue;
        }
        let eq_word = apply_fields(tc.words[0], tc.vary, |f| match f {
            VarField::Gp { .. } => 2,
            VarField::Vec { .. } => 1,
            VarField::Imm { width, .. } => ((1u32 << width) - 1) & 0x5,
            VarField::Cond { .. } => (rng.next() % 14) as u32,
        });
        out.push(InstCase {
            name: format!("{}_eqreg", tc.name),
            words: vec![eq_word],
            kind: tc.kind,
        });
        let zr_word = apply_fields(tc.words[0], tc.vary, |f| match f {
            VarField::Gp { allow_zr: true, .. } => 31,
            VarField::Gp { .. } => (rng.next() % 8) as u32,
            VarField::Vec { .. } => (rng.next() % 4) as u32,
            VarField::Imm { width, .. } => (rng.next() as u32) & ((1u32 << width) - 1),
            VarField::Cond { .. } => (rng.next() % 14) as u32,
        });
        out.push(InstCase { name: format!("{}_zr", tc.name), words: vec![zr_word], kind: tc.kind });
        let rnd_word = apply_fields(tc.words[0], tc.vary, |f| match f {
            VarField::Gp { allow_zr, .. } => {
                let r = (rng.next() % 9) as u32;
                if r == 8 && allow_zr { 31 } else { r % 8 }
            }
            VarField::Vec { .. } => (rng.next() % 4) as u32,
            VarField::Imm { width, .. } => (rng.next() as u32) & ((1u32 << width) - 1),
            VarField::Cond { .. } => (rng.next() % 14) as u32,
        });
        out.push(InstCase {
            name: format!("{}_rnd", tc.name),
            words: vec![rnd_word],
            kind: tc.kind,
        });
    }
    out
}

fn apply_fields(mut word: u32, fields: &[VarField], mut pick: impl FnMut(VarField) -> u32) -> u32 {
    for &f in fields {
        let (shift, width) = match f {
            VarField::Gp { shift, .. } | VarField::Vec { shift } => (shift, 5u8),
            VarField::Imm { shift, width } => (shift, width),
            VarField::Cond { shift } => (shift, 4u8),
        };
        let mask = ((1u32 << width) - 1) << shift;
        let val = pick(f) & ((1u32 << width) - 1);
        word = (word & !mask) | (val << shift);
    }
    word
}

fn build_inputs(kind: CaseKind, rng: &mut Rng) -> Vec<State> {
    (0..12usize)
        .map(|k| State {
            gp: core::array::from_fn(|j| {
                if k < 6 { INT_EDGES[(k * 3 + j) % INT_EDGES.len()] } else { rng.next() }
            }),
            vec: core::array::from_fn(|j| build_vec_lane(kind, k, j, rng)),
            nzcv: ((k as u64) & 0xf) << 28,
            mem: core::array::from_fn(|m| (rng.next() ^ (m as u64)) as u8),
        })
        .collect()
}

fn build_vec_lane(kind: CaseKind, k: usize, j: usize, rng: &mut Rng) -> [u64; 2] {
    let f64_e = [
        0.0f64.to_bits(),
        (-0.0f64).to_bits(),
        1.5f64.to_bits(),
        (-42.25f64).to_bits(),
        f64::INFINITY.to_bits(),
        f64::NEG_INFINITY.to_bits(),
        f64::NAN.to_bits(),
        1e20f64.to_bits(),
    ];
    let f32_e = [
        0.0f32.to_bits(),
        (-0.0f32).to_bits(),
        3.25f32.to_bits(),
        (-7.5f32).to_bits(),
        f32::INFINITY.to_bits(),
        f32::NAN.to_bits(),
    ];
    match kind {
        CaseKind::FloatExact | CaseKind::FloatArith if k < 8 => {
            [f64_e[(k + j) % f64_e.len()], u64::from(f32_e[(k + j) % f32_e.len()])]
        }
        CaseKind::FloatExact | CaseKind::FloatArith if k < 10 => {
            [u64::from(f32_e[(k + j) % f32_e.len()]), f64_e[(k + j) % f64_e.len()]]
        }
        CaseKind::SimdInt | CaseKind::SimdFloatArith if k < 4 => {
            let s0 = f32_e[(k + j) % f32_e.len()];
            let s1 = f32_e[(k + j + 1) % f32_e.len()];
            [u64::from(s0) | (u64::from(s1) << 32), INT_EDGES[(k + j) % INT_EDGES.len()]]
        }
        _ => [rng.next(), rng.next()],
    }
}

pub(crate) fn compare_states(tc: &InstCase, rec: usize, arm: &State, x64: &State) {
    assert_eq!(arm.gp, x64.gp, "GP mismatch on {} (input #{rec})", tc.name);
    assert_eq!(arm.mem, x64.mem, "MEM mismatch on {} (input #{rec})", tc.name);
    assert_eq!(
        arm.nzcv, x64.nzcv,
        "NZCV mismatch on {} (input #{rec}): arm={:#x} x64={:#x}",
        tc.name, arm.nzcv, x64.nzcv
    );
    for r in 0..4 {
        let ok = match tc.kind {
            CaseKind::FloatArith => eq_fp_arith(arm.vec[r], x64.vec[r]),
            CaseKind::SimdFloatArith => eq_simd_fp_arith(arm.vec[r], x64.vec[r]),
            _ => arm.vec[r] == x64.vec[r],
        };
        assert!(
            ok,
            "VEC v{r} mismatch on {} (#{rec}): arm={:016x?} x64={:016x?}",
            tc.name, arm.vec[r], x64.vec[r]
        );
    }
}

fn is_f16_qnan(bits: u16) -> bool {
    (bits & 0x7e00) == 0x7e00
}

fn is_f32_qnan(bits: u32) -> bool {
    (bits & 0x7fc0_0000) == 0x7fc0_0000
}

fn is_f64_qnan(bits: u64) -> bool {
    (bits & 0x7ff8_0000_0000_0000) == 0x7ff8_0000_0000_0000
}

pub(crate) fn eq_fp_arith(a: [u64; 2], b: [u64; 2]) -> bool {
    a == b
        || (a[1] == b[1]
            && ((is_f64_qnan(a[0]) && is_f64_qnan(b[0]))
                || (is_f32_qnan(a[0] as u32)
                    && is_f32_qnan(b[0] as u32)
                    && (a[0] >> 32) == (b[0] >> 32))
                || (is_f16_qnan(a[0] as u16)
                    && is_f16_qnan(b[0] as u16)
                    && (a[0] >> 16) == (b[0] >> 16))))
}

pub(crate) fn eq_simd_fp_arith(a: [u64; 2], b: [u64; 2]) -> bool {
    (0..2).all(|h| {
        a[h] == b[h]
            || (is_f64_qnan(a[h]) && is_f64_qnan(b[h]))
            || (0..2).all(|l| {
                let x = (a[h] >> (l * 32)) as u32;
                let y = (b[h] >> (l * 32)) as u32;
                x == y || (is_f32_qnan(x) && is_f32_qnan(y))
            })
            || (0..4).all(|l| {
                let x = (a[h] >> (l * 16)) as u16;
                let y = (b[h] >> (l * 16)) as u16;
                x == y || (is_f16_qnan(x) && is_f16_qnan(y))
            })
    })
}

pub(crate) fn make_temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("xpatch-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}
