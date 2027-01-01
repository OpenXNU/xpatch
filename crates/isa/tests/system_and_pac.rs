#![forbid(unsafe_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const SYS_H: &str = r#"
#include <stdint.h>
uint64_t read_dczid(void);
uint64_t read_ctr(void);
uint64_t read_counter(void);
uint64_t read_apple_counter(void);
uint64_t read_counter_frequency(void);
uint64_t read_cpu_number(void);
uint64_t roundtrip_nzcv(uint64_t v);
uint64_t roundtrip_dit(void);
void zero_cache_line(void *p);
uint64_t pac_roundtrip(uint64_t ptr, uint64_t mod);
uint64_t pac_generic(uint64_t a, uint64_t b);
uint64_t pac_load_pair(uint64_t *arr);
"#;

const SYS_C: &str = r#"
#include "signatures.h"
#define EXP __attribute__((visibility("default"), noinline))

EXP uint64_t read_dczid(void) {
    uint64_t v;
    __asm__ volatile("mrs %0, dczid_el0" : "=r"(v));
    return v;
}

EXP uint64_t read_ctr(void) {
    uint64_t v;
    __asm__ volatile("mrs %0, ctr_el0" : "=r"(v));
    return v;
}

EXP uint64_t read_counter(void) {
    uint64_t v;
    __asm__ volatile("mrs %0, cntvct_el0" : "=r"(v));
    return v;
}

EXP uint64_t read_apple_counter(void) {
    uint64_t v;
    __asm__ volatile("mrs %0, S3_4_C15_C10_6" : "=r"(v));
    return v;
}

EXP uint64_t read_counter_frequency(void) {
    uint64_t v;
    __asm__ volatile("mrs %0, cntfrq_el0" : "=r"(v));
    return v;
}

EXP uint64_t read_cpu_number(void) {
    uint64_t out;
    __asm__ volatile("mrs %0, tpidr_el0" : "=r"(out));
    return out;
}

EXP uint64_t roundtrip_nzcv(uint64_t v) {
    uint64_t out;
    __asm__ volatile("msr nzcv, %1\n mrs %0, nzcv" : "=r"(out) : "r"(v) : "cc");
    return out;
}

EXP uint64_t roundtrip_dit(void) {
    uint64_t a, b;
    __asm__ volatile("msr dit, #1\n mrs %0, dit\n msr dit, #0\n mrs %1, dit"
                     : "=r"(a), "=r"(b));
    return (a >> 24) | ((b >> 24) << 1);
}

EXP void zero_cache_line(void *p) {
    __asm__ volatile("dc zva, %0" :: "r"(p) : "memory");
}

EXP uint64_t pac_roundtrip(uint64_t ptr, uint64_t mod) {
    uint64_t x = ptr;
    __asm__ volatile(
        "pacia %0, %1\n autia %0, %1\n"
        "pacib %0, %1\n autib %0, %1\n"
        "pacda %0, %1\n autda %0, %1\n"
        "pacdb %0, %1\n autdb %0, %1\n"
        "paciza %0\n xpaci %0\n"
        "pacdza %0\n xpacd %0\n"
        : "+r"(x) : "r"(mod));
    return x;
}

EXP uint64_t pac_generic(uint64_t a, uint64_t b) {
    uint64_t out;
    __asm__ volatile("pacga %0, %1, %2" : "=r"(out) : "r"(a), "r"(b));
    return out;
}

EXP uint64_t pac_load_pair(uint64_t *arr) {
    uint64_t p = (uint64_t)arr;
    uint64_t v0, v1;
    __asm__ volatile(
        "pacdza %0\n"
        "ldraa %1, [%0, #8]\n"
        "ldraa %2, [%0, #16]!\n"
        "pacdzb %0\n"
        "ldrab %0, [%0, #-8]\n"
        : "+r"(p), "=r"(v0), "=r"(v1));
    return v0 + v1 + p;
}
"#;

const RUNNER_C: &str = r#"
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "signatures.h"

uint64_t mach_absolute_time(void) { return 2000000000ULL; }

int main(void) {
    if (read_dczid() != 4) { fprintf(stderr, "dczid mismatch\n"); return 1; }
    if (read_ctr() != 0x8444c004ULL) { fprintf(stderr, "ctr mismatch\n"); return 2; }
    if (read_apple_counter() != read_counter()) { fprintf(stderr, "apple counter mismatch\n"); return 4; }
    if (read_counter() != 2 * read_counter_frequency()) { fprintf(stderr, "counter mismatch\n"); return 3; }
    uint16_t table[8];
    __asm__ volatile("sidt %0" : "=m"(table));
    if (read_cpu_number() != (table[0] & 0xfff)) {
        fprintf(stderr, "cpu number mismatch\n"); return 5;
    }
    if (roundtrip_nzcv(0xf0000000ULL) != 0xf0000000ULL) {
        fprintf(stderr, "nzcv mismatch\n"); return 9;
    }
    if (roundtrip_dit() != 1) { fprintf(stderr, "dit mismatch\n"); return 10; }

    _Alignas(64) uint8_t buf[192];
    memset(buf, 0xaa, sizeof(buf));
    zero_cache_line(buf + 64 + 13);
    for (int i = 0; i < 64; i++) {
        if (buf[i] != 0xaa || buf[128 + i] != 0xaa) {
            fprintf(stderr, "dc zva clobbered neighbor at %d\n", i); return 11;
        }
        if (buf[64 + i] != 0) {
            fprintf(stderr, "dc zva missed byte %d\n", i); return 12;
        }
    }

    if (pac_roundtrip(0x0000123456789abcULL, 0xdeadbeefULL) != 0x0000123456789abcULL) {
        fprintf(stderr, "pac roundtrip mismatch\n"); return 13;
    }
    uint64_t ga = pac_generic(0x12345678ULL, 0x9abcdef0ULL);
    if ((ga & 0xffffffffULL) != 0 || (ga >> 32) == 0) {
        fprintf(stderr, "pacga format mismatch: %016llx\n", (unsigned long long)ga); return 14;
    }
    uint64_t arr[4] = {10, 20, 30, 40};
    if (pac_load_pair(arr) != 20 + 30 + 20) {
        fprintf(stderr, "ldraa/ldrab mismatch\n"); return 15;
    }
    return 0;
}
"#;

#[test]
fn user_sysregs_and_pac_end_to_end() {
    let tmp = tempfile::tempdir().unwrap();
    let pdir = tmp.path().join("patch");
    fs::create_dir(&pdir).unwrap();
    fs::write(pdir.join("signatures.h"), SYS_H).unwrap();
    let src = tmp.path().join("sys.c");
    fs::write(&src, SYS_C).unwrap();
    let dylib = build_arm64_dylib(tmp.path(), &pdir, &src);

    let xpatch = find_or_build_xpatch();
    let ir_path = tmp.path().join("lifted.ll");
    let glue = tmp.path().join("glue.c");
    run_ok(Command::new(&xpatch).args(["ir", "--glue", glue.to_str().unwrap()]).args([
        dylib.to_str().unwrap(),
        pdir.to_str().unwrap(),
        ir_path.to_str().unwrap(),
    ]));

    let run_c = tmp.path().join("runner.c");
    fs::write(&run_c, RUNNER_C).unwrap();
    let ll_linux = tmp.path().join("lifted_linux.ll");
    let ir_txt = fs::read_to_string(&ir_path)
        .unwrap()
        .replace("x86_64-apple-macos13.0.0", "x86_64-unknown-linux-gnu");
    fs::write(&ll_linux, ir_txt).unwrap();

    let bin = tmp.path().join("sys_runner");
    run_ok(
        Command::new("clang")
            .args(["-O2", "-Wno-override-module", "-I"])
            .arg(&pdir)
            .args([&run_c, &glue, &ll_linux])
            .args(["-o"])
            .arg(&bin),
    );
    run_ok(&mut Command::new(&bin));
}

fn build_arm64_dylib(tmp: &Path, inc: &Path, src: &Path) -> PathBuf {
    let (obj, dylib) = (tmp.join("sys.o"), tmp.join("libsys.dylib"));
    run_ok(
        Command::new("clang")
            .args([
                "-target",
                "arm64-apple-macos13",
                "-mcpu=apple-m1",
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
        "libsys.dylib",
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
