use anstyle::{AnsiColor, Style};

use crate::prompt::template;

pub(super) struct Diagnostic {
    pub(super) warning: bool,
    pub(super) message: String,
    pub(super) suggestion: Option<String>,
}

impl Diagnostic {
    pub(super) fn error(message: String) -> Self {
        Self {
            warning: false,
            message,
            suggestion: None,
        }
    }
}

pub(super) fn single_brace_diagnostics(content: &str) -> Vec<Diagnostic> {
    template::single_brace_variables(content)
        .into_iter()
        .map(|(start, expression)| Diagnostic {
            warning: true,
            message: format!(
                "Single-brace variable at {}",
                template::location(content, start, 0)
            ),
            suggestion: Some(format!("{expression}  →  {{{expression}}}")),
        })
        .collect()
}

pub(super) fn print_group(name: &str, issues: &[Diagnostic]) {
    const NAME: Style = AnsiColor::Cyan.on_default().bold();
    const MUTED: Style = Style::new().dimmed();
    anstream::eprintln!("{NAME}{name}{NAME:#}");
    for issue in issues {
        let (label, color) = if issue.warning {
            ("Warning", AnsiColor::Yellow)
        } else {
            ("Error", AnsiColor::Red)
        };
        let style = color.on_default().bold();
        anstream::eprintln!("  {style}{label}{style:#}  {}", issue.message);
        if let Some(suggestion) = &issue.suggestion {
            anstream::eprintln!("           {MUTED}Replace:{MUTED:#} {suggestion}");
        }
    }
    anstream::eprintln!();
}
