use std::{
    io::{self, IsTerminal, Write},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

use crate::error::Result;

pub(super) fn run<T>(
    label: impl Into<String>,
    work: impl FnOnce(&Progress) -> Result<T>,
) -> Result<T> {
    let progress = Progress::start(label.into());
    let result = work(&progress);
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

#[derive(Default)]
struct Count(Mutex<Option<(usize, usize)>>);

impl Count {
    fn status(&self, elapsed: Duration) -> String {
        match *self.0.lock().unwrap() {
            Some((completed, total)) => format!("{completed}/{total}"),
            None => format!("{:.1}s", elapsed.as_secs_f32()),
        }
    }
}

pub(super) struct Progress {
    worker: Mutex<Option<Worker>>,
    count: Arc<Count>,
}

impl Progress {
    pub(super) fn start(label: String) -> Self {
        let count = Arc::<Count>::default();
        let worker = enabled().then(|| {
            let (done, receiver) = mpsc::channel();
            let count = Arc::clone(&count);
            let thread = thread::spawn(move || animate(&label, &count, receiver, io::stderr()));
            Worker { done, thread }
        });
        Self {
            worker: Mutex::new(worker),
            count,
        }
    }

    pub(super) fn set_count(&self, completed: usize, total: usize) {
        *self.count.0.lock().unwrap() = Some((completed, total));
    }

    // Both output streams must wait for the last frame to clear before writing.
    pub(super) fn stop(&self) -> io::Result<()> {
        let mut running = self.worker.lock().unwrap();
        if let Some(worker) = running.take() {
            drop(worker.done);
            worker.thread.join().unwrap()?;
        }
        Ok(())
    }
}

fn animate(
    label: &str,
    count: &Count,
    done: mpsc::Receiver<()>,
    mut output: impl Write,
) -> io::Result<()> {
    let started = Instant::now();
    let mut delay = Duration::from_millis(300);
    let mut width: usize = 0;
    for frame in "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏".chars().cycle() {
        if done.recv_timeout(delay) != Err(mpsc::RecvTimeoutError::Timeout) {
            break;
        }
        let line = format!("{frame} {label}... {}", count.status(started.elapsed()));
        let padding = width.saturating_sub(line.chars().count());
        width = line.chars().count();
        write!(output, "\r{line}{:padding$}", "")?;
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
    fn status_uses_completed_items_when_the_total_is_known() {
        let progress = Progress::start("Exporting prompts".into());
        let elapsed = Duration::from_millis(1200);
        assert_eq!(progress.count.status(elapsed), "1.2s");
        progress.set_count(0, 356);
        assert_eq!(progress.count.status(elapsed), "0/356");
        progress.set_count(128, 356);
        assert_eq!(progress.count.status(elapsed), "128/356");
        progress.stop().unwrap();
    }

    #[test]
    fn completed_work_leaves_the_terminal_untouched() {
        let (done, receiver) = mpsc::channel();
        drop(done);
        let mut output = Vec::new();
        animate("Working", &Count::default(), receiver, &mut output).unwrap();
        assert!(output.is_empty());
    }
}
