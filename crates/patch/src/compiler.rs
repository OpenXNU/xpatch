use crate::PatchError;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const X86_64_TARGET: &str = "x86_64-apple-macos13";
pub const MACOS_VERSION: &str = "13.0";
pub(crate) const ARM64_TARGET: &str = "arm64-apple-macos13";
const RUST_TARGET: &str = "x86_64-apple-darwin";
const PATCH_H: &str = include_str!("../api/xpatch.h");
const PATCH_CXX_H: &str = include_str!("../api/xpatch_cxx.h");
const PATCH_OBJC_H: &str = include_str!("../api/xpatch_objc.h");
const PATCH_RS: &str = include_str!("../api/xpatch.rs");

pub struct Compiler {
    pub clang: String,
    pub tmp: PathBuf,
    pub patch_dir: PathBuf,
}

impl Compiler {
    pub fn new(tmp: &Path, patch_dir: &Path) -> Result<Self, PatchError> {
        write(&tmp.join("xpatch.h"), PATCH_H)?;
        write(&tmp.join("xpatch_cxx.h"), PATCH_CXX_H)?;
        write(&tmp.join("xpatch_objc.h"), PATCH_OBJC_H)?;
        Ok(Self {
            clang: find_tool("clang")?,
            tmp: tmp.to_path_buf(),
            patch_dir: patch_dir.to_path_buf(),
        })
    }

    #[must_use]
    pub fn clang(&self, target: &str) -> Command {
        let mut cmd = Command::new(&self.clang);
        cmd.args(["-target", target, "-ffreestanding", "-fno-stack-protector"]);
        cmd.arg("-I").arg(&self.tmp).arg("-I").arg(&self.patch_dir);
        cmd
    }

    pub fn rustc(&self) -> Result<Command, PatchError> {
        let rustc = find_tool("rustc")?;
        let api = self.tmp.join("libxpatch.rlib");
        if !api.exists() {
            let source = self.tmp.join("xpatch.rs");
            write(&source, PATCH_RS)?;
            let mut cmd = Command::new(&rustc);
            cmd.args(["--edition=2024", "--target", RUST_TARGET, "--crate-type=rlib"]);
            run(cmd.arg(&source).arg("-o").arg(&api))?;
        }
        let mut cmd = Command::new(rustc);
        cmd.args(["--edition=2024", "--target", RUST_TARGET, "--crate-type=lib"]);
        cmd.args(["--crate-name=function_patch", "-Cpanic=abort"]);
        cmd.args(["--check-cfg=cfg(xpatch_info)", "--extern"]);
        cmd.arg(format!("xpatch={}", api.display()));
        Ok(cmd)
    }
}

pub fn find_tool(name: &str) -> Result<String, PatchError> {
    [name.to_string(), format!("{name}-21")]
        .into_iter()
        .find(|tool| Command::new(tool).arg("--version").output().is_ok())
        .ok_or_else(|| PatchError::new(name, "not installed"))
}

pub fn run(cmd: &mut Command) -> Result<Vec<u8>, PatchError> {
    run_with_input(cmd, "")
}

/// The command reads the text from its standard input.
pub fn run_with_input(cmd: &mut Command, input: &str) -> Result<Vec<u8>, PatchError> {
    let program = PathBuf::from(cmd.get_program());
    let error = |e: io::Error| PatchError::new(&program, e.to_string());
    cmd.env("MACOSX_DEPLOYMENT_TARGET", MACOS_VERSION);
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(error)?;
    if let Some(mut stdin) = child.stdin.take() {
        // A command that fails does not read everything, and its message tells why.
        let _ = stdin.write_all(input.as_bytes());
    }
    let out = child.wait_with_output().map_err(error)?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        Err(PatchError::new(program, String::from_utf8_lossy(&out.stderr).trim()))
    }
}

pub(crate) fn read(path: &Path) -> Result<Vec<u8>, PatchError> {
    fs::read(path).map_err(|e| PatchError::new(path, e.to_string()))
}

pub(crate) fn write(path: &Path, text: &str) -> Result<(), PatchError> {
    fs::write(path, text).map_err(|e| PatchError::new(path, e.to_string()))
}
