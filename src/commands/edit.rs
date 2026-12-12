use crate::{
    cli::NameArgs,
    db::Database,
    editor,
    error::Result,
    prompt::{markdown, validate_name},
};

pub fn run(arguments: NameArgs, database: &mut Database) -> Result<()> {
    validate_name(&arguments.name)?;
    let prompt = database.get_prompt(&arguments.name)?;
    let initial = markdown::export_for_editor(&prompt.document)?;
    let document = editor::edit_until_valid(&initial, markdown::parse_editor)?;
    super::warn_single_brace_variables(&document.name, &document.content);
    database.update_prompt(&arguments.name, &document)
}
