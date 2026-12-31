use crate::support::{XPATCH, build_arm64, run, source};
use std::path::Path;
use std::process::Command;

#[test]
fn unexported_function_can_be_declared() {
    let tmp = tempfile::tempdir().unwrap();
    let path = |name: &str| tmp.path().join(name);
    let sources = source("calls/unexported");
    build_arm64(&[sources.join("lib.c")], &sources, "-O2", &path("arm64.dylib"));
    run(Command::new("clang")
        .args(["-rdynamic", "-I"])
        .arg(source("support"))
        .arg(sources.join("main.c"))
        .arg("-o")
        .arg(path("main")));

    let include = format!("#include \"{}\"\n", sources.join("types.h").display());
    let warning = build(tmp.path(), &include);
    let line = warning.lines().find(|line| line.contains("has several floating-point")).unwrap();
    let name = line.split_whitespace().nth(1).unwrap();
    assert!(!Command::new(path("main")).arg(path("x86_64.dylib")).status().unwrap().success());

    let warning = build(tmp.path(), &format!("{include}vector {name}(vector a, vector b);\n"));
    assert!(!warning.contains(name));
    run(Command::new(path("main")).arg(path("x86_64.dylib")));
}

fn build(dir: &Path, signatures: &str) -> String {
    let header = dir.join("signatures.h");
    std::fs::write(&header, signatures).unwrap();
    let args = [&dir.join("arm64.dylib"), dir, &dir.join("x86_64.dylib")];
    let output =
        Command::new(XPATCH).args(["build", "--header"]).arg(&header).args(args).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stderr).unwrap()
}
