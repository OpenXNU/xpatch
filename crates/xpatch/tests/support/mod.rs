use std::path::{Path, PathBuf};
use std::process::Command;

pub const XPATCH: &str = env!("CARGO_BIN_EXE_xpatch");
/// The auto-vectorizer uses instructions that are not translated yet.
const ARM64_FLAGS: [&str; 6] = [
    "-target",
    "arm64-apple-macos13",
    "-ffreestanding",
    "-fno-stack-protector",
    "-fno-vectorize",
    "-fno-slp-vectorize",
];

pub fn run(cmd: &mut Command) {
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "{cmd:?}: {}\n{}{}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

pub fn source(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join(name)
}

pub fn compiler(source: &Path) -> Command {
    let extension = source.extension().and_then(|extension| extension.to_str());
    let mut cmd = Command::new(if extension == Some("cpp") { "clang++" } else { "clang" });
    if extension == Some("m") {
        cmd.args(["-fobjc-runtime=macosx-13", "-fobjc-exceptions"]);
    }
    cmd.args(["-ffp-contract=off", "-fexceptions", "-I"]);
    cmd.arg(self::source("../../patch/api")).arg("-I");
    cmd
}

pub fn build_arm64(sources: &[PathBuf], patches: &Path, opt: &str, out: &Path) {
    let mut objects = Vec::new();
    for (i, source) in sources.iter().enumerate() {
        if source.extension().is_some_and(|extension| extension == "tbd") {
            objects.push(source.clone());
            continue;
        }
        let object = out.with_extension(format!("{i}.o"));
        run(compiler(source)
            .args([patches, source])
            .arg(opt)
            .args(ARM64_FLAGS)
            .arg("-c")
            .arg("-o")
            .arg(&object));
        objects.push(object);
    }
    run(Command::new("ld64.lld")
        .args(["-dylib", "-arch", "arm64", "-platform_version", "macos", "13.0", "13.0"])
        .args(["-undefined", "dynamic_lookup", "-install_name", "libtest.dylib"])
        .args(objects)
        .arg("-o")
        .arg(out));
}
