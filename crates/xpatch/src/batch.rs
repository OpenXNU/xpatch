use crate::build::{self, BuildOpts};
use crate::jobs::Budget;
use crate::libraries::Libraries;
use anyhow::{Context, Result, anyhow, bail};
use std::cmp::Reverse;
use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Instant;

/// How much code is translated at the same time. The memory that is needed depends on it.
const MAX_CODE_BYTES: u64 = 6 << 20;
/// Small libraries also need some memory.
const MIN_CODE_BYTES: u64 = 1 << 20;

/// Translates programs and libraries to the same paths in another directory.
pub fn cmd_build_libraries(
    libraries: &Libraries,
    names: &[PathBuf],
    patch_dir: &Path,
    out_dir: &Path,
    opts: &BuildOpts,
) -> Result<()> {
    libraries.remember_methods()?;
    // Files that cannot be read fail later, without stopping the others.
    let size = |name: &PathBuf| libraries.code_bytes(name).unwrap_or_default();
    let mut queue: Vec<_> = names.iter().map(|name| (size(name), name)).collect();
    // The cores have work until the end if the small ones come last.
    queue.sort_by_key(|&(bytes, _)| Reverse(bytes));
    let memory = Budget::new(MAX_CODE_BYTES);
    let (next, failed) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let work = || {
        while let Some(&(bytes, name)) = queue.get(next.fetch_add(1, Ordering::Relaxed)) {
            let _memory = memory.take(bytes.max(MIN_CODE_BYTES));
            let start = Instant::now();
            let build = || build_library(libraries, name, patch_dir, out_dir, opts);
            let result = catch_unwind(AssertUnwindSafe(build));
            let seconds = start.elapsed().as_secs_f32();
            match result.unwrap_or_else(|_| Err(anyhow!("xpatch crashed"))) {
                Ok(()) => println!("{}: {seconds:.1} s", name.display()),
                Err(error) => {
                    failed.fetch_add(1, Ordering::Relaxed);
                    println!("error: {}: {error:#}", name.display());
                }
            }
        }
    };
    thread::scope(|scope| {
        for _ in 0..opts.runner.threads.min(queue.len()) {
            scope.spawn(work);
        }
    });
    match failed.into_inner() {
        0 => Ok(()),
        failed => bail!("{failed} of {} libraries were not translated", names.len()),
    }
}

fn build_library(
    libraries: &Libraries,
    name: &Path,
    patch_dir: &Path,
    out_dir: &Path,
    opts: &BuildOpts,
) -> Result<()> {
    let out = out_dir.join(name.strip_prefix("/").unwrap_or(name));
    let directory = out.parent().context("invalid library filename")?;
    fs::create_dir_all(directory).with_context(|| format!("create {}", directory.display()))?;
    build::cmd_build(libraries, name, patch_dir, &out, opts)
}
