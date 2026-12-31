#![forbid(unsafe_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const REVIEW_HEADER_H: &str = r#"
#include <stdatomic.h>
#include <stdint.h>
typedef struct { long a, b; } pair;
typedef float v4 __attribute__((vector_size(16)));
pair two(long x);
v4 vec(v4 a, v4 b);
void wait_flag(atomic_int *f);
int dekker(atomic_int *a, atomic_int *b);
double callsin(double x);
long deep_rec(long n);
long stack_args(long x);
double sin(double x);
"#;

const REVIEW_LIB_C: &str = r#"
#include "signatures.h"
#define EXPORT __attribute__((visibility("default"), noinline))

EXPORT pair two(long x) { return (pair){ x + 1, x * 3 }; }
EXPORT v4 vec(v4 a, v4 b) { return a + b; }
EXPORT void wait_flag(atomic_int *f) { while (!atomic_load_explicit(f, memory_order_relaxed)); }
EXPORT int dekker(atomic_int *a, atomic_int *b) { atomic_store(a, 1); return atomic_load(b); }
EXPORT double callsin(double x) { return sin(x + x); }
EXPORT long deep_rec(long n) {
    volatile long buf[4];
    buf[0] = n;
    if (n <= 0) return buf[0];
    return deep_rec(n - 1) + 1;
}

static __attribute__((noinline)) long ten(long a, long b, long c, long d, long e, long f, long g,
                                          long h, long i, long j) {
    double s = sin((double)(a - 2));
    return a + b + c + d + e + f + g + h + 3 * i + 7 * j + (long)s;
}
EXPORT long stack_args(long x) { return ten(x, 1, 1, 1, 1, 1, 1, 1, x * 11, x * 13); }
"#;

const RUNNER_C: &str = r#"
#include <math.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/wait.h>
#include <unistd.h>
#include "signatures.h"

static void *setter(void *arg) {
    atomic_int *f = arg;
    usleep(15000);
    atomic_store_explicit(f, 1, memory_order_relaxed);
    return NULL;
}

int main(void) {
    pair p = two(10);
    if (p.a != 11 || p.b != 30) { fprintf(stderr, "two: %ld %ld\n", p.a, p.b); return 2; }

    v4 va = { 1.0f, 2.5f, -3.0f, 4.25f };
    v4 vb = { 10.0f, 0.5f, 3.0f, 0.75f };
    v4 vc = vec(va, vb);
    if (vc[0] != 11.0f || vc[1] != 3.0f || vc[2] != 0.0f || vc[3] != 5.0f) return 3;

    atomic_int flag = 0;
    pthread_t th;
    pthread_create(&th, NULL, setter, &flag);
    wait_flag(&flag);
    pthread_join(th, NULL);

    atomic_int a = 0, b = 7;
    if (dekker(&a, &b) != 7 || atomic_load(&a) != 1) return 4;

    double s = callsin(0.5);
    if (fabs(s - sin(1.0)) > 1e-12) { fprintf(stderr, "callsin: %.15f\n", s); return 5; }

    if (stack_args(2) != 257) { fprintf(stderr, "stack_args\n"); return 8; }
    if (deep_rec(5000) != 5000) return 6;

    pid_t pid = fork();
    if (pid == 0) {
        volatile long r = deep_rec(10000000);
        _exit((int)r);
    }
    int status = 0;
    waitpid(pid, &status, 0);
    if (!WIFSIGNALED(status)) { fprintf(stderr, "expected stack overflow signal\n"); return 7; }
    return 0;
}
"#;

#[test]
fn optimized_library() {
    check_library("-O2");
}

#[test]
fn unoptimized_library() {
    check_library("-O0");
}

fn check_library(opt: &str) {
    let tmp = make_temp_dir(&format!("rev{opt}"));
    let pdir = tmp.join("patches");
    fs::create_dir_all(&pdir).unwrap();
    let hdr = pdir.join("signatures.h");
    fs::write(&hdr, REVIEW_HEADER_H).unwrap();
    let lib_arm = build_arm64_review_lib(&tmp, &pdir, opt);

    let bin = env!("CARGO_BIN_EXE_xpatch");
    let ir_path = tmp.join("review.ll");
    let glue_path = tmp.join("glue.c");
    let ok = Command::new(bin)
        .args(["ir", "--glue", glue_path.to_str().unwrap()])
        .args([lib_arm.to_str().unwrap(), pdir.to_str().unwrap(), ir_path.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(ok.status.success(), "ir failed: {}", String::from_utf8_lossy(&ok.stderr));
    let ir_text = fs::read_to_string(&ir_path).unwrap();
    assert!(
        ir_text.contains("store atomic volatile") && ir_text.contains("seq_cst"),
        "dekker stlr must lower to seq_cst"
    );
    assert!(ir_text.contains("load volatile"), "wait_flag load must be volatile");

    run_review_runner(&tmp, &pdir, &ir_text, &glue_path);
    let _ = fs::remove_dir_all(&tmp);
}

fn run_review_runner(tmp: &Path, pdir: &Path, ir_text: &str, glue_path: &Path) {
    let linux_ll = tmp.join("review_linux.ll");
    let patched_ir = ir_text.replace("x86_64-apple-macos13.0.0", "x86_64-unknown-linux-gnu");
    fs::write(&linux_ll, patched_ir).unwrap();
    let runner_c = tmp.join("runner.c");
    let runner = tmp.join("runner");
    fs::write(&runner_c, RUNNER_C).unwrap();
    let st = Command::new("clang")
        .args(["-O2", "-Wno-override-module", "-pthread", "-I"])
        .arg(pdir)
        .args([runner_c.as_os_str(), glue_path.as_os_str(), linux_ll.as_os_str()])
        .args(["-lm", "-o"])
        .arg(&runner)
        .status()
        .unwrap();
    assert!(st.success(), "compile review regression runner");
    let st = Command::new(&runner).status().unwrap();
    assert!(st.success(), "review regressions runner failed with {st}");
}

fn build_arm64_review_lib(tmp: &Path, inc_dir: &Path, opt: &str) -> PathBuf {
    let src = tmp.join("review.c");
    let obj = tmp.join("review.o");
    let dylib = tmp.join("libreview.dylib");
    fs::write(&src, REVIEW_LIB_C).unwrap();
    let st = Command::new("clang")
        .args([
            "-target",
            "arm64-apple-macos13",
            opt,
            "-ffreestanding",
            "-fno-stack-protector",
            "-I",
        ])
        .arg(inc_dir)
        .arg("-c")
        .arg(&src)
        .arg("-o")
        .arg(&obj)
        .status()
        .unwrap();
    assert!(st.success(), "compile arm64 review lib");
    let st = Command::new("ld64.lld")
        .args([
            "-dylib",
            "-arch",
            "arm64",
            "-platform_version",
            "macos",
            "13.0",
            "13.0",
            "-x",
            "-undefined",
            "dynamic_lookup",
            "-install_name",
            "libreview.dylib",
        ])
        .arg(&obj)
        .arg("-o")
        .arg(&dylib)
        .status()
        .unwrap();
    assert!(st.success(), "link arm64 review lib");
    dylib
}

fn make_temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("xpatch-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}
