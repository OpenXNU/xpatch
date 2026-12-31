use anyhow::Result;
use patch::compiler::run;
use std::iter;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;
use std::thread;

/// A command and the file that it writes.
pub struct Job {
    pub cmd: Command,
    pub out: PathBuf,
}

/// Runs up to `threads` commands at the same time. Returns their files in the order of `jobs`.
pub fn run_all(jobs: Vec<Job>, threads: usize) -> Result<Vec<PathBuf>> {
    let outputs = jobs.iter().map(|job| job.out.clone()).collect();
    let queue = Mutex::new(jobs.into_iter());
    let next = || queue.lock().ok()?.next();
    let work = || iter::from_fn(next).try_for_each(|mut job| run(&mut job.cmd).map(drop));
    thread::scope(|scope| {
        let workers: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
        workers.into_iter().try_for_each(|worker| match worker.join() {
            Ok(result) => result,
            Err(panic) => std::panic::resume_unwind(panic),
        })
    })?;
    Ok(outputs)
}
