#![forbid(unsafe_code)]

#[path = "../support/native.rs"]
mod native;
#[path = "../support/mod.rs"]
mod support;

use native::build_native;
use std::fs;
use std::process::Command;
use support::{XPATCH, build_arm64, run, source};

#[test]
fn exceptions_unoptimized() {
    compare_with_native("-O0");
}

#[test]
fn exceptions_optimized_for_size() {
    compare_with_native("-Oz");
}

#[test]
fn exceptions_optimized() {
    compare_with_native("-O2");
}

/// The unwinder of Linux can't read Mach-O files, so this links the translated code as ELF.
fn compare_with_native(opt: &str) {
    let tmp = tempfile::tempdir().unwrap();
    let path = |name: &str| tmp.path().join(name);
    let sources = ["lib.cpp", "mixed.cpp", "cleanup.c", "objects.m"];
    let sources = sources.map(|name| source("exceptions").join(name));
    let patches = source("exceptions/patches");
    build_arm64(&sources, &patches, opt, &path("arm64.dylib"));
    build_native(&sources, &patches, &path("native.so"));
    run(Command::new(XPATCH).args(["ir", "--glue"]).args([
        &path("glue.c"),
        &path("arm64.dylib"),
        &patches,
        &path("lib.ll"),
    ]));
    let ir = fs::read_to_string(path("lib.ll")).unwrap();
    let ir = ir.replace("x86_64-apple-macos13.0.0", "x86_64-unknown-linux-gnu");
    fs::write(path("lib.ll"), ir).unwrap();
    run(Command::new("clang")
        .args(["-O2", "-shared", "-fPIC", "-fexceptions", "-Wno-override-module", "-I"])
        .arg(&patches)
        .arg("-I")
        .args([&source("../../patch/api"), &path("glue.c"), &path("lib.ll")])
        .arg("-o")
        .arg(path("translated.so"))
        .args(["-Wl,-Bsymbolic", "-lstdc++"]));
    run(Command::new("clang++")
        .args(["-O1", "-std=c++14", "-rdynamic"])
        .args([source("exceptions/main.cpp"), source("exceptions/throwers.cpp")])
        .arg("-o")
        .arg(path("main")));
    run(Command::new(path("main")).args([path("translated.so"), path("native.so")]));
}
