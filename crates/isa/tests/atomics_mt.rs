#![forbid(unsafe_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const ATOMIC_H: &str = r#"
#include <stdint.h>
int64_t lse_add(int64_t *p, int64_t d);
uint64_t lse_or(uint64_t *p, uint64_t m);
uint64_t lse_xor(uint64_t *p, uint64_t m);
uint64_t lse_andnot(uint64_t *p, uint64_t m);
int32_t lse_swap(int32_t *p, int32_t v);
int64_t lse_smax(int64_t *p, int64_t v);
int64_t lse_cas_inc(int64_t *p);
void lse_casp_inc(uint64_t *pair16);
int64_t excl_inc(int64_t *p);
void excl_pair_inc(uint64_t *pair16);
"#;

const ATOMIC_C: &str = r#"
#include "signatures.h"
#define EXP __attribute__((visibility("default"), noinline))

EXP int64_t lse_add(int64_t *p, int64_t d) {
    return __atomic_fetch_add(p, d, __ATOMIC_ACQ_REL);
}

EXP uint64_t lse_or(uint64_t *p, uint64_t m) {
    return __atomic_fetch_or(p, m, __ATOMIC_ACQ_REL);
}

EXP uint64_t lse_xor(uint64_t *p, uint64_t m) {
    return __atomic_fetch_xor(p, m, __ATOMIC_ACQ_REL);
}

EXP uint64_t lse_andnot(uint64_t *p, uint64_t m) {
    uint64_t old;
    __asm__ volatile("ldclral %1, %0, [%2]" : "=&r"(old) : "r"(m), "r"(p) : "memory");
    return old;
}

EXP int32_t lse_swap(int32_t *p, int32_t v) {
    return __atomic_exchange_n(p, v, __ATOMIC_ACQ_REL);
}

EXP int64_t lse_smax(int64_t *p, int64_t v) {
    int64_t old;
    __asm__ volatile("ldsmaxal %1, %0, [%2]" : "=&r"(old) : "r"(v), "r"(p) : "memory");
    return old;
}

EXP int64_t lse_cas_inc(int64_t *p) {
    int64_t old = __atomic_load_n(p, __ATOMIC_ACQUIRE);
    while (!__atomic_compare_exchange_n(p, &old, old + 1, 0, __ATOMIC_ACQ_REL, __ATOMIC_ACQUIRE)) {}
    return old;
}

EXP void lse_casp_inc(uint64_t *pair16) {
    for (;;) {
        register uint64_t o0 __asm__("x2") = __atomic_load_n(&pair16[0], __ATOMIC_ACQUIRE);
        register uint64_t o1 __asm__("x3") = __atomic_load_n(&pair16[1], __ATOMIC_ACQUIRE);
        uint64_t want0 = o0;
        uint64_t want1 = o1;
        register uint64_t n0 __asm__("x4") = o0 + 1;
        register uint64_t n1 __asm__("x5") = o1 + 3;
        __asm__ volatile("caspal x2, x3, x4, x5, [%2]"
                         : "+r"(o0), "+r"(o1)
                         : "r"(pair16), "r"(n0), "r"(n1)
                         : "memory");
        if (o0 == want0 && o1 == want1) return;
    }
}

EXP int64_t excl_inc(int64_t *p) {
    int64_t old;
    uint32_t status;
    __asm__ volatile(
        "1:\n"
        "ldaxr %0, [%2]\n"
        "add %0, %0, #1\n"
        "stlxr %w1, %0, [%2]\n"
        "cbnz %w1, 1b\n"
        : "=&r"(old), "=&r"(status)
        : "r"(p)
        : "memory");
    return old;
}

EXP void excl_pair_inc(uint64_t *pair16) {
    uint64_t a, b;
    uint32_t status;
    __asm__ volatile(
        "1:\n"
        "ldaxp %0, %1, [%3]\n"
        "add %0, %0, #1\n"
        "add %1, %1, #2\n"
        "stlxp %w2, %0, %1, [%3]\n"
        "cbnz %w2, 1b\n"
        : "=&r"(a), "=&r"(b), "=&r"(status)
        : "r"(pair16)
        : "memory");
}
"#;

const RUNNER_C: &str = r#"
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include "signatures.h"

enum { THREADS = 4, ITERS = 25000 };

struct state {
    int64_t add_ctr;
    int64_t cas_ctr;
    int64_t excl_ctr;
    int64_t max_val;
    int32_t spinlock;
    int64_t locked_ctr;
    uint64_t or_bits;
    uint64_t xor_bits;
    uint64_t clr_bits;
    _Alignas(16) uint64_t casp_pair[2];
    _Alignas(16) uint64_t excl_pair[2];
};

struct arg { struct state *st; int tid; };

static void *worker(void *p) {
    struct arg *a = p;
    struct state *st = a->st;
    int tid = a->tid;
    lse_or(&st->or_bits, 1ULL << (tid * 7));
    lse_andnot(&st->clr_bits, 1ULL << (tid * 5));
    for (int i = 0; i < ITERS; i++) {
        lse_add(&st->add_ctr, 1);
        lse_cas_inc(&st->cas_ctr);
        excl_inc(&st->excl_ctr);
        lse_smax(&st->max_val, (int64_t)(tid * ITERS + i));
        lse_xor(&st->xor_bits, 0x55aaULL);
        while (lse_swap(&st->spinlock, 1) != 0) {}
        st->locked_ctr++;
        lse_swap(&st->spinlock, 0);
        lse_casp_inc(st->casp_pair);
        excl_pair_inc(st->excl_pair);
    }
    return NULL;
}

int main(void) {
    struct state st = {0};
    st.max_val = -100;
    st.clr_bits = ~0ULL;
    pthread_t th[THREADS];
    struct arg args[THREADS];
    for (int i = 0; i < THREADS; i++) {
        args[i].st = &st;
        args[i].tid = i;
        if (pthread_create(&th[i], NULL, worker, &args[i]) != 0) return 1;
    }
    for (int i = 0; i < THREADS; i++) pthread_join(th[i], NULL);
    int64_t want = (int64_t)THREADS * ITERS;
    if (st.add_ctr != want) { fprintf(stderr, "add=%lld\n", (long long)st.add_ctr); return 2; }
    if (st.cas_ctr != want) { fprintf(stderr, "cas=%lld\n", (long long)st.cas_ctr); return 3; }
    if (st.excl_ctr != want) { fprintf(stderr, "excl=%lld\n", (long long)st.excl_ctr); return 4; }
    if (st.max_val != want - 1) { fprintf(stderr, "max=%lld\n", (long long)st.max_val); return 5; }
    if (st.locked_ctr != want) { fprintf(stderr, "lock=%lld\n", (long long)st.locked_ctr); return 6; }
    uint64_t want_or = (1ULL << 0) | (1ULL << 7) | (1ULL << 14) | (1ULL << 21);
    if (st.or_bits != want_or) { fprintf(stderr, "or=%llx\n", (unsigned long long)st.or_bits); return 7; }
    if (st.xor_bits != 0) { fprintf(stderr, "xor=%llx\n", (unsigned long long)st.xor_bits); return 8; }
    uint64_t want_clr = ~((1ULL << 0) | (1ULL << 5) | (1ULL << 10) | (1ULL << 15));
    if (st.clr_bits != want_clr) { fprintf(stderr, "clr=%llx\n", (unsigned long long)st.clr_bits); return 9; }
    if (st.casp_pair[0] != (uint64_t)want || st.casp_pair[1] != (uint64_t)(want * 3)) {
        fprintf(stderr, "casp=(%llu,%llu)\n", (unsigned long long)st.casp_pair[0], (unsigned long long)st.casp_pair[1]);
        return 10;
    }
    if (st.excl_pair[0] != (uint64_t)want || st.excl_pair[1] != (uint64_t)(want * 2)) {
        fprintf(stderr, "excl_pair=(%llu,%llu)\n", (unsigned long long)st.excl_pair[0], (unsigned long long)st.excl_pair[1]);
        return 11;
    }
    return 0;
}
"#;

#[test]
fn multithreaded_lse_and_exclusive_atomics() {
    let tmp = tempfile::tempdir().unwrap();
    let pdir = tmp.path().join("patches");
    fs::create_dir_all(&pdir).unwrap();
    fs::write(pdir.join("signatures.h"), ATOMIC_H).unwrap();
    let lib_c = tmp.path().join("atomics.c");
    let run_c = tmp.path().join("runner.c");
    fs::write(&lib_c, ATOMIC_C).unwrap();
    fs::write(&run_c, RUNNER_C).unwrap();

    let arm_dylib = build_arm64_dylib(tmp.path(), &pdir, &lib_c);
    let xpatch = find_or_build_xpatch();
    let ll = tmp.path().join("lifted.ll");
    let glue = tmp.path().join("glue.c");
    let out = Command::new(&xpatch)
        .args(["ir", "--glue", glue.to_str().unwrap()])
        .args([arm_dylib.to_str().unwrap(), pdir.to_str().unwrap(), ll.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "xpatch ir failed:\n{}", String::from_utf8_lossy(&out.stderr));

    let ll_linux = tmp.path().join("lifted_linux.ll");
    let ir_txt = fs::read_to_string(&ll)
        .unwrap()
        .replace("x86_64-apple-macos13.0.0", "x86_64-unknown-linux-gnu");
    fs::write(&ll_linux, ir_txt).unwrap();

    let bin = tmp.path().join("atomics_mt");
    run_ok(
        Command::new("clang")
            .args(["-O2", "-pthread", "-Wno-override-module", "-I"])
            .arg(&pdir)
            .args([&run_c, &glue, &ll_linux])
            .args(["-o"])
            .arg(&bin),
    );
    run_ok(&mut Command::new(&bin));
}

fn build_arm64_dylib(tmp: &Path, inc: &Path, src: &Path) -> PathBuf {
    let (obj, dylib) = (tmp.join("atomics.o"), tmp.join("libatomics.dylib"));
    run_ok(
        Command::new("clang")
            .args([
                "-target",
                "arm64-apple-macos13",
                "-march=armv8.1-a",
                "-O2",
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
        "libatomics.dylib",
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
