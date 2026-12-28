use std::{
    io::{self, IsTerminal, Write},
    sync::{Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

use crate::error::Result;

pub(super) fn run<T>(label: impl Into<String>, work: impl FnOnce() -> Result<T>) -> Result<T> {
    if !enabled() {
        return work();
    }

    let progress = Progress::start(label.into());
    let result = work();
    let stopped = progress.stop();
    let value = result?;
    stopped?;
    Ok(value)
}

pub(super) fn enabled() -> bool {
    io::stderr().is_terminal() && std::env::var("TERM").as_deref() != Ok("dumb")
}

struct Worker {
    done: mpsc::Sender<()>,
    thread: thread::JoinHandle<io::Result<()>>,
}

pub(super) struct Progress(Mutex<Option<Worker>>);

impl Progress {
    pub(super) fn start(label: String) -> Self {
        let (done, receiver) = mpsc::channel();
        let thread = thread::spawn(move || animate(&label, receiver, io::stderr()));
        Self(Mutex::new(Some(Worker { done, thread })))
    }

    // Both output streams must wait for the last frame to clear before writing.
    pub(super) fn stop(&self) -> io::Result<()> {
        let mut running = self.0.lock().unwrap();
        if let Some(worker) = running.take() {
            drop(worker.done);
            worker.thread.join().unwrap()?;
        }
        Ok(())
    }
}

fn animate(label: &str, done: mpsc::Receiver<()>, mut output: impl Write) -> io::Result<()> {
    let started = Instant::now();
    let mut delay = Duration::from_millis(300);
    let mut width = 0;
    for frame in "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏".chars().cycle() {
        if done.recv_timeout(delay) != Err(mpsc::RecvTimeoutError::Timeout) {
            break;
        }
        let line = format!("{frame} {label}... {:.1}s", started.elapsed().as_secs_f32());
        width = line.chars().count();
        write!(output, "\r{line}")?;
        output.flush()?;
        delay = Duration::from_millis(100);
    }
    if width > 0 {
        write!(output, "\r{:width$}\r", "")?;
        output.flush()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completed_work_leaves_the_terminal_untouched() {
        let (done, receiver) = mpsc::channel();
        drop(done);
        let mut output = Vec::new();
        animate("Working", receiver, &mut output).unwrap();
        assert!(output.is_empty());
    }
}
