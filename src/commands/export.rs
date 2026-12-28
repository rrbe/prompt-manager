use std::{fs, io::Write};

use tempfile::NamedTempFile;

use crate::{
    cli::ExportArgs,
    db::Database,
    error::{Error, Result},
    prompt::{markdown, validate_name},
};

use super::{output::write_stdout, progress};

pub fn run(arguments: ExportArgs, database: &mut Database) -> Result<()> {
    if arguments.all {
        return progress::run("Exporting prompts", |progress| {
            export_all(arguments, database, progress)
        });
    }

    let name = arguments
        .target
        .to_str()
        .ok_or_else(|| Error::Message("prompt name is not valid UTF-8".into()))?;
    validate_name(name)?;
    let prompt = database.get_prompt(name)?;
    let markdown = markdown::export(&prompt.document)?;
    write_stdout(&markdown)
}

fn export_all(
    arguments: ExportArgs,
    database: &mut Database,
    progress: &progress::Progress,
) -> Result<()> {
    fs::create_dir_all(&arguments.target)?;
    let names = database.list_prompt_names()?;
    let total = names.len();
    progress.set_count(0, total);
    for (index, name) in names.into_iter().enumerate() {
        let prompt = database.get_prompt(&name)?;
        let markdown = markdown::export(&prompt.document)?;
        let destination = arguments.target.join(format!("{name}.md"));
        let directory = destination
            .parent()
            .expect("export destination always has a parent");
        fs::create_dir_all(directory)?;
        atomic_write(directory, &destination, &markdown)?;
        progress.set_count(index + 1, total);
    }
    Ok(())
}

fn atomic_write(
    directory: &std::path::Path,
    destination: &std::path::Path,
    value: &str,
) -> Result<()> {
    let mut temporary = NamedTempFile::new_in(directory)?;
    temporary.write_all(value.as_bytes())?;
    temporary.flush()?;
    temporary
        .persist(destination)
        .map_err(|error| Error::Io(error.error))?;
    Ok(())
}
