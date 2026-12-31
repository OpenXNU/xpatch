#![forbid(unsafe_code)]

#[path = "../support/native.rs"]
mod native;
#[path = "../support/mod.rs"]
mod support;
mod unexported;

use native::build_native;
use std::process::Command;
use support::{XPATCH, build_arm64, run, source};

#[test]
fn calls_unoptimized() {
    compare_with_native("-O0");
}

#[test]
fn calls_optimized_for_size() {
    compare_with_native("-Oz");
}

#[test]
fn calls_optimized() {
    compare_with_native("-O2");
}

fn compare_with_native(opt: &str) {
    let tmp = tempfile::tempdir().unwrap();
    let path = |name: &str| tmp.path().join(name);
    let sources = ["lib.c", "thread_vars.c", "pointers.c", "arm64e.c", "fenv.c"]
        .map(|name| source(&format!("calls/{name}")));
    let patches = source("calls/patches");
    let stub = source("calls/main.tbd");
    let sources_and_stub: Vec<_> = sources.iter().cloned().chain([stub]).collect();
    build_arm64(&sources_and_stub, &patches, opt, &path("arm64.dylib"));
    build_native(&sources, &patches, &path("native.so"));
    run(Command::new(XPATCH).arg("build").args([
        &path("arm64.dylib"),
        &patches,
        &path("x86_64.dylib"),
    ]));
    run(Command::new("clang")
        .args(["-O1", "-rdynamic", "-I"])
        .arg(source("support"))
        .arg("-I")
        .arg(source("../../patch/api"))
        .arg("-I")
        .args([&patches, &source("calls/main.c"), &source("calls/main_pointers.c")])
        .arg("-o")
        .arg(path("main"))
        .args(["-Wl,--no-as-needed", "-lm"]));
    run(Command::new(path("main"))
        .args([path("x86_64.dylib"), path("native.so")])
        .current_dir(tmp.path()));
}
