#![forbid(unsafe_code)]

#[path = "support/mod.rs"]
mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use support::{XPATCH, build_arm64, run};

const SAMPLE_LIB_C: &str = r#"
#include <stdint.h>
#define EXPORT __attribute__((visibility("default"), noinline))
EXPORT int64_t add_pair(int64_t a, int64_t b) { return a + b; }
EXPORT int64_t scale_val(int64_t x) { return x * 3 + 1; }
EXPORT int64_t atomic_inc(int64_t *p, int64_t delta) {
    return __atomic_fetch_add(p, delta, __ATOMIC_ACQ_REL);
}
"#;

const HARNESS_C: &str = r#"
#include <fcntl.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>

enum { SIZE = 1 << 20 };
struct lib { unsigned char *file, *base; };
static uint32_t u32(const unsigned char *p) { uint32_t v; memcpy(&v, p, 4); return v; }
static uint64_t u64(const unsigned char *p) { uint64_t v; memcpy(&v, p, 8); return v; }

static struct lib load(const char *path) {
    struct lib l = { calloc(1, SIZE), NULL };
    int fd = open(path, O_RDONLY);
    if (fd < 0 || read(fd, l.file, SIZE) <= 0) exit(2);
    close(fd);
    l.base = mmap(NULL, SIZE, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    for (int prot = 0; prot < 2; prot++) {
        const unsigned char *c = l.file + 32;
        for (uint32_t i = 0; i < u32(l.file + 16); i++, c += u32(c + 4)) {
            if (u32(c) != 0x19) continue;
            if (!prot) memcpy(l.base + u64(c + 24), l.file + u64(c + 40), u64(c + 48));
            else if (u64(c + 32)) mprotect(l.base + u64(c + 24), u64(c + 32), u32(c + 60) & 7);
        }
    }
    return l;
}

static void *sym(struct lib l, const char *want) {
    const unsigned char *c = l.file + 32;
    for (uint32_t i = 0; i < u32(l.file + 16); i++, c += u32(c + 4)) {
        if (u32(c) != 0x2) continue;
        for (uint32_t s = 0; s < u32(c + 12); s++) {
            const unsigned char *e = l.file + u32(c + 8) + 16 * s;
            if ((e[4] & 1) && !strcmp((char *)l.file + u32(c + 16) + u32(e), want))
                return l.base + u64(e + 8);
        }
    }
    return NULL;
}

struct work { int64_t (*inc)(int64_t *, int64_t); int64_t *ctr; };
static void *worker(void *arg) {
    struct work *w = arg;
    for (int i = 0; i < 50000; i++) w->inc(w->ctr, 1);
    return NULL;
}

int main(int argc, char **argv) {
    if (argc != 2) return 1;
    struct lib l = load(argv[1]);
    int64_t (*add_pair)(int64_t, int64_t) = sym(l, "_add_pair");
    int64_t (*scale_val)(int64_t) = sym(l, "_scale_val");
    int64_t (*atomic_inc)(int64_t *, int64_t) = sym(l, "_atomic_inc");
    if (!add_pair || !scale_val || !atomic_inc) return 3;
    if (add_pair(10, 20) != 130) return 4;
    if (scale_val(7) != 44) return 5;
    int64_t ctr = 0;
    struct work w = { atomic_inc, &ctr };
    pthread_t th[4];
    for (int i = 0; i < 4; i++) pthread_create(&th[i], NULL, worker, &w);
    for (int i = 0; i < 4; i++) pthread_join(th[i], NULL);
    if (ctr != 200000) { fprintf(stderr, "ctr=%lld\n", (long long)ctr); return 6; }
    return 0;
}
"#;

#[test]
fn end_to_end_c_rust_patches_and_threaded_atomics() {
    let directory = tempfile::tempdir().unwrap();
    let tmp = directory.path();
    let lib_arm = build_arm64_sample(tmp);
    let list_out = run_xpatch(&["list", lib_arm.to_str().unwrap()]);
    let fp_add = find_fp(&list_out, "add_pair");
    let fp_scale = find_fp(&list_out, "scale_val");

    let pdir = tmp.join("patches");
    fs::create_dir_all(&pdir).unwrap();
    write_sample_patches(&pdir, &fp_add, &fp_scale);
    fs::write(
        pdir.join("signatures.h"),
        "#include <stdint.h>\nint64_t atomic_inc(int64_t *p, int64_t delta);\n\
         int64_t scale_val(int64_t x);\n",
    )
    .unwrap();

    let lib_x64 = tmp.join("libsample.x64.dylib");
    run_xpatch(&[
        "build",
        lib_arm.to_str().unwrap(),
        pdir.to_str().unwrap(),
        lib_x64.to_str().unwrap(),
    ]);

    let harness_c = tmp.join("harness.c");
    let harness = tmp.join("harness");
    fs::write(&harness_c, HARNESS_C).unwrap();
    let st = Command::new("cc")
        .args(["-O2", "-pthread"])
        .arg(&harness_c)
        .arg("-o")
        .arg(&harness)
        .status()
        .unwrap();
    assert!(st.success(), "compile harness");
    let st = Command::new(&harness).arg(&lib_x64).status().unwrap();
    assert!(st.success(), "end-to-end harness failed with {st}");
}

#[test]
fn rejects_broken_libraries() {
    assert!(macho::Image::parse(&[]).is_err());
    assert!(macho::Image::parse(&[0u8; 64]).is_err());
    let mut bad_hdr = vec![0u8; 64];
    bad_hdr[0..4].copy_from_slice(&0xfeed_facfu32.to_le_bytes());
    assert!(macho::Image::parse(&bad_hdr).is_err());
}

#[test]
fn reads_arm64_from_universal_files() {
    let tmp = tempfile::tempdir().unwrap();
    let path = |name: &str| tmp.path().join(name);
    let code = path("code.c");
    fs::write(&code, "long answer(void) { return 42; }").unwrap();
    build_arm64(std::slice::from_ref(&code), tmp.path(), "-O1", &path("arm64.dylib"));
    run(Command::new("clang")
        .args(["-target", "x86_64-apple-macos13", "-c"])
        .arg(&code)
        .arg("-o")
        .arg(path("x86_64.o")));
    run(Command::new("llvm-lipo")
        .arg("-create")
        .args([path("x86_64.o"), path("arm64.dylib")])
        .arg("-output")
        .arg(path("universal")));
    let alone = macho::Image::parse(&fs::read(path("arm64.dylib")).unwrap()).unwrap();
    let image = macho::Image::parse(&fs::read(path("universal")).unwrap()).unwrap();
    assert_eq!(image.exports, alone.exports);
}

#[test]
fn exported_numbers_keep_their_value() {
    let directory = tempfile::tempdir().unwrap();
    let tmp = directory.path();
    let patches = tmp.join("patches");
    fs::create_dir_all(&patches).unwrap();
    fs::write(patches.join("signatures.h"), "long seven(void);\n").unwrap();
    let library = build_arm64_library(
        tmp,
        "__asm__(\".globl _number\\n_number = 0x80000004ffffffff\");\n\
         long seven(void) { return 7; }",
    );
    let output = tmp.join("out.dylib");
    run(Command::new(XPATCH).arg("build").args([&library, &patches, &output]));
    let trie = Command::new("llvm-objdump")
        .args(["--macho", "--exports-trie"])
        .arg(&output)
        .output()
        .unwrap();
    let trie = String::from_utf8_lossy(&trie.stdout);
    assert!(trie.contains("0x80000004FFFFFFFF  _number [absolute]"), "{trie}");
}

#[test]
fn unsupported_instructions_become_traps_on_request() {
    let directory = tempfile::tempdir().unwrap();
    let tmp = directory.path();
    let patches = tmp.join("patches");
    fs::create_dir_all(&patches).unwrap();
    fs::write(
        patches.join("signatures.h"),
        "void matrix(void);\nlong flags(void);\nlong seven(void);\n",
    )
    .unwrap();
    let library = build_arm64_library(
        tmp,
        "void matrix(void) { __asm__(\".long 0x00201000\"); }\n\
         long flags(void) { long v; __asm__(\"sqadd s0, s0, s0\\n mrs %0, fpsr\" : \"=r\"(v)); return v; }\n\
         long seven(void) { return 7; }",
    );
    let output = tmp.join("out.dylib");
    let build = |flags: &[&str]| {
        Command::new(XPATCH)
            .arg("build")
            .args(flags)
            .args([&library, &patches, &output])
            .output()
            .unwrap()
    };
    let stopped = build(&[]);
    assert!(!stopped.status.success());
    assert!(String::from_utf8_lossy(&stopped.stderr).contains("fpsr.QC is not supported"));
    let built = build(&["--trap-unsupported"]);
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    assert!(String::from_utf8_lossy(&built.stderr).contains("fpsr.QC is not supported"));
    let scan = run_xpatch(&["scan", library.to_str().unwrap()]);
    assert!(scan.contains(" 2 unsupported"), "{scan}");
}

#[test]
fn patch_info_comes_from_the_compiler() {
    let directory = tempfile::tempdir().unwrap();
    let tmp = directory.path();
    let (work, dir) = (tmp.join("work"), tmp.join("patches"));
    fs::create_dir_all(&work).unwrap();
    fs::create_dir_all(&dir).unwrap();
    let compiler = patch::Compiler::new(&work, &dir).unwrap();
    let load = |source: &str| {
        fs::write(dir.join("f.c"), format!("#include \"xpatch.h\"\n{source}\n")).unwrap();
        patch::patches_of(&compiler, "lib.dylib")
    };

    let patches = load(
        "// PATCH(\"lib.dylib\", \"old\", \"1\");\n\
         PATCH(\"lib.dylib\",\n      \"f\",\n      \"00000000000000ab\", \"cd\");\n\
         /* original_f(1) is not needed */ int f(int x) { return x; }",
    )
    .unwrap();
    assert_eq!(patches["f"].hashes, [0xab, 0xcd]);
    assert!(!patches["f"].calls_original);

    let patches = load(
        "PATCH(\"lib.dylib\", \"f\", \"ab\");\n\
         int original_f(int x);\nint f(int x) { return original_f(x); }",
    )
    .unwrap();
    assert!(patches["f"].calls_original);

    for bad in [
        "PATCH(\"lib.dylib\", \"f\", \"not computed\");",
        "PATCH(\"lib.dylib\", \"f\", \"\");",
        "int f(int x);",
    ] {
        assert!(load(bad).is_err(), "accepted {bad}");
    }
}

fn build_arm64_sample(tmp: &Path) -> PathBuf {
    build_arm64_library(tmp, SAMPLE_LIB_C)
}

fn build_arm64_library(tmp: &Path, source: &str) -> PathBuf {
    let src = tmp.join("sample.c");
    let obj = tmp.join("sample.o");
    let dylib = tmp.join("libsample.dylib");
    fs::write(&src, source).unwrap();
    let st = Command::new("clang")
        .args([
            "-target",
            "arm64-apple-macos13",
            "-O2",
            "-ffreestanding",
            "-fno-stack-protector",
            "-march=armv8.1-a",
            "-c",
        ])
        .arg(&src)
        .arg("-o")
        .arg(&obj)
        .status()
        .unwrap();
    assert!(st.success(), "compile arm64 sample");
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
            "-install_name",
            "libsample.dylib",
        ])
        .arg(&obj)
        .arg("-o")
        .arg(&dylib)
        .status()
        .unwrap();
    assert!(st.success(), "link arm64 sample");
    dylib
}

fn write_sample_patches(pdir: &Path, fp_add: &str, fp_scale: &str) {
    let c_patch = format!(
        "#include \"xpatch.h\"\n\
         PATCH(\"libsample.dylib\", \"add_pair\", \"{fp_add}\");\n\
         long original_add_pair(long a, long b);\n\
         long add_pair(long a, long b) {{ return original_add_pair(a, b) + 100; }}\n"
    );
    let rs_patch = [
        "#![no_std]",
        &format!("xpatch::patch!(\"libsample.dylib\", \"scale_val\", \"{fp_scale}\");"),
        "type Value = i64;",
        "unsafe extern \"C\" { fn original_scale_val(x: Value) -> Value; }",
        "#[unsafe(no_mangle)]",
        "pub extern \"C\" fn scale_val(x: Value) -> Value { unsafe { original_scale_val(x) * 2 } }",
    ]
    .join("\n");
    fs::write(pdir.join("add_pair.c"), c_patch).unwrap();
    fs::write(pdir.join("scale_val.rs"), rs_patch).unwrap();
}

fn run_xpatch(args: &[&str]) -> String {
    let bin = XPATCH;
    let out = Command::new(bin).args(args).output().unwrap();
    assert!(
        out.status.success(),
        "xpatch {:?} failed:\n{}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn find_fp(list_out: &str, name: &str) -> String {
    for line in list_out.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 3 && parts[2] == name {
            return parts[1].to_string();
        }
    }
    panic!("symbol {name} not found in:\n{list_out}");
}
