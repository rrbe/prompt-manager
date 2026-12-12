use std::collections::BTreeMap;

use anstyle::{AnsiColor, Style};

use crate::{
    cli::LintArgs,
    db::Database,
    error::{Error, Result},
    prompt::{composition, validate_name},
};

use super::diagnostics::{Diagnostic, print_group, single_brace_diagnostics};

pub fn run(arguments: LintArgs, database: &Database) -> Result<()> {
    let names = if arguments.all {
        database.list_prompt_names()?
    } else {
        let name = arguments.name.expect("clap requires a name or --all");
        validate_name(&name)?;
        vec![name]
    };
    let checked = composition::check(&names, |name| database.prompt_content(name))?;
    let count = checked.len();
    let mut diagnostics = BTreeMap::new();
    for (name, prompt) in checked {
        let mut issues = Vec::new();
        if let Err(error) = prompt.template.validate() {
            issues.push(Diagnostic::error(error.to_string()));
        }
        let content = prompt.template.source();
        if content.trim().is_empty() {
            issues.push(Diagnostic {
                warning: true,
                message: "Content is empty".into(),
                suggestion: None,
            });
        }
        issues.extend(single_brace_diagnostics(content));
        issues.extend(prompt.errors.into_iter().map(Diagnostic::error));
        if !issues.is_empty() {
            diagnostics.insert(name, issues);
        }
    }
    let warnings = diagnostics
        .values()
        .flatten()
        .filter(|issue| issue.warning)
        .count();
    let errors = diagnostics.values().map(Vec::len).sum::<usize>() - warnings;
    print_report(&diagnostics, count, errors, warnings);
    if errors > 0 {
        return Err(Error::LintFailed);
    }
    Ok(())
}

fn print_report(
    diagnostics: &BTreeMap<String, Vec<Diagnostic>>,
    checked: usize,
    errors: usize,
    warnings: usize,
) {
    const MUTED: Style = Style::new().dimmed();
    anstream::eprintln!();
    for (name, issues) in diagnostics {
        print_group(name, issues);
    }
    let status = if errors > 0 {
        AnsiColor::Red
    } else if warnings > 0 {
        AnsiColor::Yellow
    } else {
        AnsiColor::Green
    }
    .on_default()
    .bold();
    let prompts = if checked == 1 { "prompt" } else { "prompts" };
    let error_label = if errors == 1 { "error" } else { "errors" };
    let warning_label = if warnings == 1 { "warning" } else { "warnings" };
    anstream::eprintln!(
        "{MUTED}Checked {checked} {prompts}{MUTED:#} · {status}{errors} {error_label} · {warnings} {warning_label}{status:#}"
    );
    anstream::eprintln!();
}
