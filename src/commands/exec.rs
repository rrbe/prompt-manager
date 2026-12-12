use std::{
    io::{self, Seek, Write},
    process::{Command, Stdio},
};

use crate::{
    cli::ExecArgs,
    db::Database,
    error::{Error, Result},
    prompt::parse_exec_command,
};

use super::render;

pub fn run(arguments: ExecArgs, database: &mut Database) -> Result<()> {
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
        None => Stdio::inherit(),
    };

    let mut child = Command::new(program)
        .args(configured_arguments)
        .args(arguments.arguments)
        .stdin(Stdio::piped())
        .stderr(stderr)
        .spawn()
        .map_err(|error| {
            Error::Message(format!("failed to start exec command `{program}`: {error}"))
        })?;

    let write_result = child
        .stdin
        .take()
        .expect("exec command stdin is piped")
        .write_all(rendered.content.as_bytes());
    let usage_result = database.mark_prompt_used(rendered.id, &rendered.name);
    let status = child.wait()?;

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
