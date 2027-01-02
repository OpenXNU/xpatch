use anyhow::Result;
use patch::compiler::{run, run_with_input};
use std::iter;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Condvar, Mutex, PoisonError};
use std::thread;

/// A command and the file that it writes.
pub struct Job<'a> {
    pub cmd: Command,
    pub out: PathBuf,
    pub input: Option<Input<'a>>,
}

/// Makes the text that the command reads, when it starts.
pub type Input<'a> = Box<dyn FnOnce() -> Result<String> + Send + 'a>;

impl Job<'_> {
    fn run(mut self) -> Result<()> {
        match self.input {
            Some(text) => run_with_input(&mut self.cmd, &text()?)?,
            None => run(&mut self.cmd)?,
        };
        Ok(())
    }
}

/// Something that several threads share, like memory or processor cores.
pub struct Budget {
    total: u64,
    state: Mutex<Queue>,
    returned: Condvar,
}

/// Who comes first gets its share first, otherwise large shares would wait for all small ones.
struct Queue {
    free: u64,
    last_ticket: u64,
    next: u64,
}

pub struct Share<'a> {
    budget: &'a Budget,
    amount: u64,
}

impl Budget {
    pub fn new(total: u64) -> Self {
        let state = Mutex::new(Queue { free: total, last_ticket: 0, next: 0 });
        Self { total, state, returned: Condvar::new() }
    }

    /// Waits until there is enough. A share that is larger than the whole budget gets all of it.
    pub fn take(&self, amount: u64) -> Share<'_> {
        let amount = amount.min(self.total);
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let ticket = state.last_ticket;
        state.last_ticket += 1;
        let waits = |state: &mut Queue| state.next != ticket || state.free < amount;
        let state = self.returned.wait_while(state, waits);
        let mut state = state.unwrap_or_else(PoisonError::into_inner);
        state.free -= amount;
        state.next += 1;
        self.returned.notify_all();
        Share { budget: self, amount }
    }
}

impl Drop for Share<'_> {
    fn drop(&mut self) {
        let state = self.budget.state.lock();
        state.unwrap_or_else(PoisonError::into_inner).free += self.amount;
        self.budget.returned.notify_all();
    }
}

/// Runs commands at the same time, even if several libraries are translated.
pub struct Runner {
    pub threads: usize,
    cores: Budget,
}

impl Runner {
    pub fn new(threads: usize) -> Self {
        Self { threads, cores: Budget::new(threads as u64) }
    }

    /// Returns the files of the commands in the order of `jobs`.
    pub fn run_all(&self, jobs: Vec<Job<'_>>) -> Result<Vec<PathBuf>> {
        let outputs = jobs.iter().map(|job| job.out.clone()).collect();
        let workers = self.threads.min(jobs.len());
        let queue = Mutex::new(jobs.into_iter());
        let next = || queue.lock().ok()?.next();
        let work = || {
            iter::from_fn(next).try_for_each(|job| {
                let _core = self.cores.take(1);
                job.run()
            })
        };
        thread::scope(|scope| {
            let workers: Vec<_> = (0..workers).map(|_| scope.spawn(work)).collect();
            workers.into_iter().try_for_each(|worker| match worker.join() {
                Ok(result) => result,
                Err(panic) => std::panic::resume_unwind(panic),
            })
        })?;
        Ok(outputs)
    }
}
