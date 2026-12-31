#![forbid(unsafe_code)]

#[path = "../support/mod.rs"]
mod support;

use std::process::Command;
use support::{XPATCH, build_arm64, run, source};

#[test]
fn swift_calls_and_metadata() {
    for opt in ["-O0", "-O2", "-Oz"] {
        let tmp = tempfile::tempdir().unwrap();
        let path = |name: &str| tmp.path().join(name);
        let patches = source("swift/patches");
        build_arm64(&[source("swift/lib.c")], &patches, opt, &path("arm64.dylib"));
        run(Command::new(XPATCH).arg("build").args([
            &path("arm64.dylib"),
            &patches,
            &path("x86_64.dylib"),
        ]));
        run(Command::new("clang")
            .args(["-O1", "-rdynamic", "-I"])
            .args([&source("support"), &source("swift/main.c")])
            .arg("-o")
            .arg(path("main")));
        run(Command::new(path("main")).arg(path("x86_64.dylib")));
    }
}
