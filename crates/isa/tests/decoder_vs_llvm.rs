#![forbid(unsafe_code)]

use core::fmt::Write as _;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write as _;
use std::process::{Command, Stdio};

const SEED: u64 = 0x4445_434f_4445_0011;
const MUTATIONS_PER_FORM: usize = 20;
const RANDOM_SAMPLES: usize = 4_000;

const REFUSED_MNEMONICS: &[&str] = &[
    "at", "dc", "dcps1", "dcps2", "dcps3", "drps", "eret", "eretaa", "eretab", "hlt", "hvc", "ic",
    "mrs", "msr", "smc", "svc", "sys", "sysl", "tlbi",
];

#[test]
fn decoder_agrees_with_llvm_mc_both_ways() {
    eprintln!("decoder_vs_llvm seed = {SEED:#018x}");
    let words = sample_words();
    let llvm_valid = disassemble_batch(&words);
    assert!(!llvm_valid.is_empty(), "llvm-mc accepted zero instructions");

    let mut extra: Vec<u32> = Vec::new();
    let mut missing: BTreeMap<String, (u32, String)> = BTreeMap::new();
    for &w in &words {
        let dec_ok = isa::decode(0x1000, w).is_ok();
        match (dec_ok, llvm_valid.get(&w)) {
            (true, Some(_)) | (false, None) => {}
            (true, None) => extra.push(w),
            (false, Some(asm)) => {
                let mnem = asm.split_whitespace().next().unwrap_or("");
                if !REFUSED_MNEMONICS.contains(&mnem) {
                    missing.entry(mnem.to_string()).or_insert((w, asm.clone()));
                }
            }
        }
    }
    assert!(
        extra.is_empty(),
        "decoder accepted {} words llvm-mc rejected, first 10: {:08x?}",
        extra.len(),
        &extra[..extra.len().min(10)]
    );
    assert!(
        missing.is_empty(),
        "decoder missed {} non-refused apple-m1 mnemonics:\n{}",
        missing.len(),
        missing
            .iter()
            .map(|(m, (w, a))| format!("  {m}: {w:#010x} ({a})"))
            .collect::<Vec<_>>()
            .join("\n")
    );
}

fn sample_words() -> Vec<u32> {
    let mut seen: HashSet<u32> = HashSet::with_capacity(48_000);
    for tc in isa::all_cases() {
        seen.extend(tc.words.iter().copied());
    }
    let mut rng = SEED;
    for form in isa::coverage::forms() {
        seen.insert(form.sample);
        for _ in 0..MUTATIONS_PER_FORM {
            let r1 = next_u32(&mut rng);
            let r2 = next_u32(&mut rng);
            let w = if (r1 & 1) == 0 {
                (form.sample & 0xffe0_0000) | (r2 & 0x001f_ffff)
            } else {
                let flipped = form.sample ^ (r1 & r2 & 0x41ff_fc00);
                (flipped & !0x03ff) | (next_u32(&mut rng) & 0x03ff)
            };
            seen.insert(w);
        }
    }
    for _ in 0..RANDOM_SAMPLES {
        seen.insert(next_u32(&mut rng));
    }
    let mut out: Vec<u32> = seen.into_iter().collect();
    out.sort_unstable();
    out
}

fn next_u32(state: &mut u64) -> u32 {
    *state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    (*state >> 32) as u32
}

fn disassemble_batch(words: &[u32]) -> HashMap<u32, String> {
    let mut hex = String::with_capacity(words.len() * 20);
    for &w in words {
        let b = w.to_le_bytes();
        let _ = writeln!(hex, "0x{:02x} 0x{:02x} 0x{:02x} 0x{:02x}", b[0], b[1], b[2], b[3]);
    }
    let mut child = Command::new(find_llvm_mc())
        .args([
            "--disassemble",
            "--triple=aarch64-apple-macos13",
            "-mcpu=apple-m1",
            "-mattr=+bf16,+i8mm,+cssc,+mte",
            "--show-encoding",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn llvm-mc");
    let mut stdin = child.stdin.take().unwrap();
    let writer = std::thread::spawn(move || {
        stdin.write_all(hex.as_bytes()).unwrap();
    });
    let out = child.wait_with_output().unwrap();
    writer.join().unwrap();

    let mut valid = HashMap::with_capacity(words.len() / 2);
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let Some((asm_part, enc_part)) = line.split_once("encoding: [") else {
            continue;
        };
        let Some(bytes_str) = enc_part.split(']').next() else {
            continue;
        };
        let mut raw = [0u8; 4];
        let mut ok = true;
        for (slot, tok) in raw.iter_mut().zip(bytes_str.split(',')) {
            match u8::from_str_radix(tok.trim().trim_start_matches("0x"), 16) {
                Ok(b) => *slot = b,
                Err(_) => ok = false,
            }
        }
        if ok {
            let word = u32::from_le_bytes(raw);
            let asm = asm_part.split(';').next().unwrap_or("").trim().to_string();
            valid.insert(word, asm);
        }
    }
    valid
}

#[test]
fn decoder_rejects_invalid_and_privileged_words() {
    let rejected: &[(u32, &str)] = &[
        (0x0000_0000, "udf #0"),
        (0xffff_ffff, "all ones"),
        (0xd400_0001, "svc #0"),
        (0xd440_0000, "hlt #0"),
        (0xd518_0000, "msr privileged"),
        (0xd538_1000, "mrs sctlr_el1"),
        (0xd538_2000, "mrs ttbr0_el1"),
        (0xd538_4240, "mrs currentel"),
        (0xd53b_4220, "mrs daif"),
        (0xd51b_00e0, "msr dczid_el0 (read-only)"),
        (0xd51b_d060, "msr tpidrro_el0 (read-only)"),
    ];
    for &(word, label) in rejected {
        let err = isa::decode(0x2000, word).unwrap_err();
        assert_eq!(err.addr, 0x2000, "{label}: error must report address");
        assert_eq!(err.word, word, "{label}: error must report raw word");
    }
}

#[test]
fn decoder_refuses_sme_and_apple_amx_with_specific_messages() {
    let sme_words: &[(u32, &str)] = &[
        (0xd503_477f, "smstart"),
        (0xd503_467f, "smstop"),
        (0xd503_437f, "smstart sm"),
        (0xd503_457f, "smstart za"),
        (0x04bf_5820, "rdsvl x0, #1"),
        (0xc008_00ff, "zero {za}"),
        (0x8081_2000, "fmopa za0.s"),
        (0xa081_2000, "smopa za0.s"),
        (0xc080_0000, "mova za0h.s"),
        (0xe09f_0000, "ld1w za0h.s"),
        (0xe0bf_0000, "st1w za0h.s"),
        (0xd53b_4240, "mrs svcr"),
        (0xd53b_d0a0, "mrs tpidr2_el0"),
    ];
    for &(word, label) in sme_words {
        let err = isa::decode(0x3000, word).unwrap_err();
        assert!(
            err.reason.contains("SME"),
            "{label}: expected SME error message, got: {}",
            err.reason
        );
    }
    let amx_words: &[(u32, &str)] = &[
        (0x0020_1000, "amx ldx"),
        (0x0020_1020, "amx ldy"),
        (0x0020_1140, "amx fma64"),
        (0x0020_1220, "amx set"),
        (0x0020_1221, "amx clr"),
        (0x0020_12c0, "amx genlut"),
    ];
    for &(word, label) in amx_words {
        let err = isa::decode(0x4000, word).unwrap_err();
        assert!(
            err.reason.contains("Apple AMX"),
            "{label}: expected Apple AMX error message, got: {}",
            err.reason
        );
    }
}

fn find_llvm_mc() -> String {
    for cand in ["llvm-mc", "llvm-mc-21"] {
        if Command::new(cand).arg("--version").output().is_ok() {
            return cand.to_string();
        }
    }
    panic!("llvm-mc not installed");
}
