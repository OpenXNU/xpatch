#![forbid(unsafe_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const VEC_LIB_H: &str = r#"
#include <stdint.h>
float dot_f32(const float *a, const float *b, int n);
double sum_clamped_f64(const double *a, int n, double lo, double hi);
uint64_t sum_bytes_u64(const uint8_t *buf, int n);
void rgb_to_gray(const uint8_t *rgb, uint8_t *out, int pixels);
void mix_i32(int32_t *dst, const int32_t *a, const int32_t *b, int n);
uint32_t max_u32(const uint32_t *a, int n);
"#;

const VEC_LIB_C: &str = r#"
#include "signatures.h"
#define EXP __attribute__((visibility("default"), noinline))

EXP float dot_f32(const float *a, const float *b, int n) {
    float acc = 0.0f;
    for (int i = 0; i < n; i++) acc += a[i] * b[i];
    return acc;
}

EXP double sum_clamped_f64(const double *a, int n, double lo, double hi) {
    double acc = 0.0;
    for (int i = 0; i < n; i++) {
        double v = a[i];
        if (v < lo) v = lo;
        if (v > hi) v = hi;
        acc += v;
    }
    return acc;
}

EXP uint64_t sum_bytes_u64(const uint8_t *buf, int n) {
    uint64_t acc = 0;
    for (int i = 0; i < n; i++) acc += buf[i];
    return acc;
}

EXP void rgb_to_gray(const uint8_t *rgb, uint8_t *out, int pixels) {
    for (int i = 0; i < pixels; i++) {
        uint32_t r = rgb[i * 3 + 0];
        uint32_t g = rgb[i * 3 + 1];
        uint32_t b = rgb[i * 3 + 2];
        out[i] = (uint8_t)((r * 77u + g * 150u + b * 29u) >> 8);
    }
}

EXP void mix_i32(int32_t *dst, const int32_t *a, const int32_t *b, int n) {
    for (int i = 0; i < n; i++) {
        int32_t x = a[i] ^ b[i];
        int32_t y = (a[i] < b[i]) ? (a[i] * 3 + b[i]) : (b[i] * 5 - a[i]);
        dst[i] = x + y;
    }
}

EXP uint32_t max_u32(const uint32_t *a, int n) {
    uint32_t m = 0;
    for (int i = 0; i < n; i++) if (a[i] > m) m = a[i];
    return m;
}
"#;

const RUNNER_C: &str = r#"
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "signatures.h"

int main(void) {
    enum { N = 131 };
    float fa[N], fb[N];
    double da[N];
    uint8_t bytes[N], rgb[N * 3], gray[N];
    int32_t ia[N], ib[N], idst[N];
    uint32_t ua[N];
    for (int i = 0; i < N; i++) {
        fa[i] = (float)((i % 17) - 8) * 0.25f;
        fb[i] = (float)((i % 13) - 6) * 0.5f;
        da[i] = (double)((i % 29) - 14) * 1.25;
        bytes[i] = (uint8_t)((i * 73 + 19) & 0xff);
        rgb[i * 3 + 0] = (uint8_t)((i * 11 + 3) & 0xff);
        rgb[i * 3 + 1] = (uint8_t)((i * 23 + 7) & 0xff);
        rgb[i * 3 + 2] = (uint8_t)((i * 41 + 13) & 0xff);
        ia[i] = (i * 1009) - 50000;
        ib[i] = ((i * 733) % 90000) - 45000;
        ua[i] = (uint32_t)(i * 2654435761u);
    }
    float d = dot_f32(fa, fb, N);
    double s = sum_clamped_f64(da, N, -5.0, 7.5);
    uint64_t sb = sum_bytes_u64(bytes, N);
    rgb_to_gray(rgb, gray, N);
    mix_i32(idst, ia, ib, N);
    uint32_t mu = max_u32(ua, N);
    uint64_t h = sb ^ mu;
    for (int i = 0; i < N; i++) {
        h = h * 1315423911ull + gray[i] + (uint32_t)idst[i];
    }
    printf("%.6f %.6f %llu\n", (double)d, s, (unsigned long long)h);
    return 0;
}
"#;

#[test]
fn vectorized_c_unoptimized_matches_native() {
    compare_vectorized("-O0");
}

#[test]
fn vectorized_c_optimized_matches_native() {
    compare_vectorized("-O2");
}

fn compare_vectorized(opt: &str) {
    let tmp = tempfile::tempdir().unwrap();
    let pdir = tmp.path().join("patches");
    fs::create_dir_all(&pdir).unwrap();
    fs::write(pdir.join("signatures.h"), VEC_LIB_H).unwrap();
    let lib_c = tmp.path().join("vec_lib.c");
    let run_c = tmp.path().join("runner.c");
    fs::write(&lib_c, VEC_LIB_C).unwrap();
    fs::write(&run_c, RUNNER_C).unwrap();

    let arm_dylib = build_arm64_dylib(tmp.path(), &pdir, &lib_c, opt);
    let xpatch = find_or_build_xpatch();
    let ll = tmp.path().join("lifted.ll");
    let glue = tmp.path().join("glue.c");
    let out = Command::new(&xpatch)
        .args(["ir", "--glue", glue.to_str().unwrap()])
        .args([arm_dylib.to_str().unwrap(), pdir.to_str().unwrap(), ll.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "xpatch ir ({opt}) failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let ll_linux = tmp.path().join("lifted_linux.ll");
    let ir_txt = fs::read_to_string(&ll)
        .unwrap()
        .replace("x86_64-apple-macos13.0.0", "x86_64-unknown-linux-gnu");
    fs::write(&ll_linux, ir_txt).unwrap();

    let nat_bin = tmp.path().join("native");
    let tr_bin = tmp.path().join("translated");
    run_ok(
        Command::new("clang")
            .args([opt, "-I"])
            .arg(&pdir)
            .args([&run_c, &lib_c])
            .args(["-lm", "-o"])
            .arg(&nat_bin),
    );
    run_ok(
        Command::new("clang")
            .args(["-O2", "-Wno-override-module", "-I"])
            .arg(&pdir)
            .args([&run_c, &glue, &ll_linux])
            .args(["-lm", "-o"])
            .arg(&tr_bin),
    );
    let nat_out = run_stdout(&nat_bin);
    let tr_out = run_stdout(&tr_bin);
    assert_eq!(nat_out, tr_out, "vectorized {opt} output mismatch");
}

fn build_arm64_dylib(tmp: &Path, inc: &Path, src: &Path, opt: &str) -> PathBuf {
    let (obj, dylib) = (tmp.join("vec.o"), tmp.join("libvec.dylib"));
    run_ok(
        Command::new("clang")
            .args([
                "-target",
                "arm64-apple-macos13",
                opt,
                "-fvectorize",
                "-fslp-vectorize",
                "-ffreestanding",
                "-fno-stack-protector",
                "-I",
            ])
            .arg(inc)
            .args(["-c", src.to_str().unwrap(), "-o", obj.to_str().unwrap()]),
    );
    run_ok(Command::new("ld64.lld").args([
        "-dylib",
        "-arch",
        "arm64",
        "-platform_version",
        "macos",
        "13.0",
        "13.0",
        "-x",
        "-install_name",
        "libvec.dylib",
        obj.to_str().unwrap(),
        "-o",
        dylib.to_str().unwrap(),
    ]));
    dylib
}

fn find_or_build_xpatch() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
    run_ok(Command::new("cargo").args(["build", "-q", "-p", "xpatch"]).current_dir(root));
    root.join("target/debug/xpatch")
}

fn run_ok(cmd: &mut Command) {
    let out = cmd.output().unwrap();
    assert!(out.status.success(), "{cmd:?} failed:\n{}", String::from_utf8_lossy(&out.stderr));
}

fn run_stdout(bin: &Path) -> String {
    let out = Command::new(bin).output().unwrap();
    assert!(out.status.success(), "{bin:?} failed:\n{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}
