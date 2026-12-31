use crate::build::{self, BuildOpts};
use crate::libraries::Libraries;
use anyhow::{Context, Result, bail, ensure};
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

/// The signature is only valid for the original files.
const SIGNATURE_DIRECTORY: &str = "_CodeSignature";

/// Where an app keeps its own libraries.
pub fn library_directory(bundle: &Path, out: &Path) -> PathBuf {
    if bundle.join("Contents").is_dir() {
        out.join("Contents/Frameworks")
    } else {
        out.to_path_buf()
    }
}

/// Copies an app and translates all programs and libraries in it.
pub fn cmd_build(
    libraries: &Libraries,
    bundle: &Path,
    patch_dir: &Path,
    out: &Path,
    opts: &BuildOpts,
) -> Result<()> {
    ensure!(!out.exists(), "{} already exists", out.display());
    let mut code = Vec::new();
    copy(bundle, out, &mut code)?;
    ensure!(!code.is_empty(), "there is no arm64 code in {}", bundle.display());
    let mut failed = 0;
    for (from, to) in &code {
        if let Err(error) = build::cmd_build(libraries, from, patch_dir, to, opts) {
            failed += 1;
            eprintln!("error: {}: {error:#}", from.display());
        }
    }
    if failed > 0 {
        bail!("{failed} of {} files were not translated", code.len());
    }
    Ok(())
}

/// Leaves out the files with arm64 code, and adds them to `code` with their new places.
fn copy(from: &Path, to: &Path, code: &mut Vec<(PathBuf, PathBuf)>) -> Result<()> {
    fs::create_dir_all(to).with_context(|| format!("create {}", to.display()))?;
    let entries = fs::read_dir(from).with_context(|| format!("read {}", from.display()))?;
    for entry in entries {
        let entry = entry.with_context(|| format!("read {}", from.display()))?;
        let (path, new_path) = (entry.path(), to.join(entry.file_name()));
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            symlink(fs::read_link(&path)?, &new_path)
                .with_context(|| format!("create {}", new_path.display()))?;
        } else if kind.is_dir() {
            if entry.file_name() != SIGNATURE_DIRECTORY {
                copy(&path, &new_path, code)?;
            }
        } else if macho::has_arm64_code(&fs::read(&path)?) {
            code.push((path, new_path));
        } else {
            fs::copy(&path, &new_path).with_context(|| format!("copy {}", path.display()))?;
        }
    }
    Ok(())
}
