use std::{
    io::{self, IsTerminal, Read, Seek, Write},
    process::{Command, Stdio},
    sync::{Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

use crate::{
    cli::ExecArgs,
    db::Database,
    error::{Error, Result},
    prompt::parse_exec_command,
};

use super::render;

pub fn run(arguments: ExecArgs, database: &mut Database) -> Result<()> {
    let show_progress = arguments.prompt.interactive
        && io::stdin().is_terminal()
        && io::stderr().is_terminal()
        && std::env::var("TERM").as_deref() != Ok("dumb");
    let rendered = render::render(arguments.prompt, database)?;
    let command = rendered
        .exec
        .as_deref()
        .ok_or_else(|| Error::Message(format!("prompt has no exec command: {}", rendered.name)))?;
    let configured_arguments = parse_exec_command(command)?;
    let (program, configured_arguments) = configured_arguments
        .split_first()
        .expect("validated exec command contains a program");

    let mut captured_stderr = if arguments.silent {
        Some(tempfile::tempfile()?)
    } else {
        None
    };
    let stderr = match &captured_stderr {
        Some(file) => Stdio::from(file.try_clone()?),
        None if show_progress => Stdio::piped(),
        None => Stdio::inherit(),
    };

    let mut child = Command::new(program)
        .args(configured_arguments)
        .args(arguments.arguments)
        .stdin(Stdio::piped())
        .stdout(if show_progress {
            Stdio::piped()
        } else {
            Stdio::inherit()
        })
        .stderr(stderr)
        .spawn()
        .map_err(|error| {
            Error::Message(format!("failed to start exec command `{program}`: {error}"))
        })?;

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let mut execute = || {
        let write_result = child
            .stdin
            .take()
            .expect("exec command stdin is piped")
            .write_all(rendered.content.as_bytes());
        let usage_result = database.mark_prompt_used(rendered.id, &rendered.name);
        (child.wait(), write_result, usage_result)
    };
    let (status, write_result, usage_result) = if let Some(stdout) = stdout {
        with_progress(program, stdout, stderr, execute)?
    } else {
        execute()
    };
    let status = status?;

    if !status.success() {
        if let Some(file) = &mut captured_stderr {
            file.rewind()?;
            io::copy(file, &mut io::stderr().lock())?;
        }
        return Err(Error::ExecFailed(status));
    }
    if let Err(error) = write_result {
        return Err(Error::Message(format!(
            "failed to write prompt to exec command: {error}"
        )));
    }
    usage_result
}

// Drain both streams while writing stdin. A child may produce output before reading the prompt.
fn with_progress<T>(
    program: &str,
    stdout: impl Read + Send,
    stderr: Option<impl Read + Send>,
    execute: impl FnOnce() -> T,
) -> io::Result<T> {
    let name = std::path::Path::new(program)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(program);
    let name: String = name.chars().filter(|c| !c.is_control()).take(32).collect();
    let (done, receiver) = mpsc::channel();
    let spinner = thread::spawn(move || animate(&name, receiver, io::stderr()));
    let running = Mutex::new(Some((done, spinner)));
    let stop = || {
        let mut running = running.lock().unwrap();
        if let Some((done, spinner)) = running.take() {
            drop(done);
            spinner.join().unwrap()?;
        }
        Ok(())
    };
    thread::scope(|scope| {
        let out = scope.spawn(|| forward(stdout, io::stdout(), stop));
        let err = stderr.map(|stream| scope.spawn(move || forward(stream, io::stderr(), stop)));
        let result = execute();
        stop()?;
        out.join().unwrap()?;
        if let Some(err) = err {
            err.join().unwrap()?;
        }
        Ok(result)
    })
}

fn forward(
    mut input: impl Read,
    mut output: impl Write,
    stop: impl Fn() -> io::Result<()>,
) -> io::Result<()> {
    let mut buffer = [0; 8192];
    let mut first = true;
    loop {
        let size = input.read(&mut buffer)?;
        if size == 0 {
            return Ok(());
        }
        if first {
            stop()?;
            first = false;
        }
        output.write_all(&buffer[..size])?;
        output.flush()?;
    }
}

fn animate(program: &str, done: mpsc::Receiver<()>, mut output: impl Write) -> io::Result<()> {
    let started = Instant::now();
    let mut delay = Duration::from_millis(300);
    let mut width = 0;
    for frame in "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏".chars().cycle() {
        if done.recv_timeout(delay) != Err(mpsc::RecvTimeoutError::Timeout) {
            break;
        }
        let line = format!(
            "{frame} Running {program}... {:.1}s",
            started.elapsed().as_secs_f32()
        );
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
