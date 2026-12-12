use std::collections::HashMap;

use crate::error::{Error, Result};

pub struct Variable {
    pub name: String,
    pub default: Option<String>,
}

struct Placeholder {
    start: usize,
    end: usize,
    variable: usize,
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) struct Composition {
    pub start: usize,
    pub end: usize,
    pub name: String,
}

pub struct ParsedTemplate {
    pub(super) source: String,
    pub(crate) compositions: Vec<Composition>,
    variables: Vec<Variable>,
    placeholders: Vec<Placeholder>,
    syntax_error: Option<(usize, String)>,
}

pub fn is_valid_variable_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return false;
    }
    bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

enum ExpressionKind<'a> {
    Variable {
        name: &'a str,
        default: Option<&'a str>,
    },
    Composition(&'a str),
    Invalid,
    Unclosed,
}

struct Expression<'a> {
    start: usize,
    end: usize,
    kind: ExpressionKind<'a>,
}

fn expressions(template: &str) -> impl Iterator<Item = Expression<'_>> {
    let mut cursor = 0;
    std::iter::from_fn(move || {
        let start = cursor + template[cursor..].find("{{")?;
        let value_start = start + 2;
        let Some(relative_close) = template[value_start..].find("}}") else {
            cursor = template.len();
            return Some(Expression {
                start,
                end: cursor,
                kind: ExpressionKind::Unclosed,
            });
        };
        let close = value_start + relative_close;
        let candidate = template[value_start..close].trim();
        let kind = if let Some((name, default)) = variable_expression(candidate) {
            ExpressionKind::Variable { name, default }
        } else if let Some(name) = composition_name(candidate) {
            ExpressionKind::Composition(name)
        } else {
            ExpressionKind::Invalid
        };
        // Keep discovering valid expressions nested inside malformed input for lint.
        cursor = if matches!(kind, ExpressionKind::Invalid) {
            value_start
        } else {
            close + 2
        };
        Some(Expression {
            start,
            end: close + 2,
            kind,
        })
    })
}

impl ParsedTemplate {
    // Keep the first syntax error and continue discovering references for lint.
    pub fn parse(source: impl Into<String>) -> Self {
        let source = source.into();
        let mut indices = HashMap::new();
        let mut variables = Vec::new();
        let mut placeholders = Vec::new();
        let mut compositions = Vec::new();
        let mut syntax_error = None;
        for Expression { start, end, kind } in expressions(&source) {
            match kind {
                ExpressionKind::Variable { name, default } => {
                    let variable = *indices.entry(name).or_insert_with(|| {
                        variables.push(Variable {
                            name: name.to_owned(),
                            default: None,
                        });
                        variables.len() - 1
                    });
                    if let Some(default) = default {
                        let existing = variables[variable]
                            .default
                            .get_or_insert_with(|| default.to_owned());
                        if existing != default && syntax_error.is_none() {
                            syntax_error = Some((
                                start,
                                format!("conflicting defaults for variable `{name}`"),
                            ));
                        }
                    }
                    placeholders.push(Placeholder {
                        start,
                        end,
                        variable,
                    });
                }
                ExpressionKind::Composition(name) => {
                    compositions.push(Composition {
                        start,
                        end,
                        name: name.to_owned(),
                    });
                }
                ExpressionKind::Invalid => {
                    syntax_error.get_or_insert_with(|| {
                        (
                            start,
                            format!("invalid expression `{}`", &source[start..end]),
                        )
                    });
                }
                ExpressionKind::Unclosed => {
                    syntax_error.get_or_insert_with(|| (start, "unclosed `{{`".to_owned()));
                }
            }
        }
        Self {
            source,
            variables,
            placeholders,
            compositions,
            syntax_error,
        }
    }

    pub fn validate(&self) -> Result<()> {
        self.validate_with_line_offset(0)
    }

    pub(super) fn validate_with_line_offset(&self, line_offset: usize) -> Result<()> {
        if let Some((position, message)) = &self.syntax_error {
            let location = location(&self.source, *position, line_offset);
            return Err(Error::Message(format!(
                "invalid template syntax at {location}: {message}"
            )));
        }
        Ok(())
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn variables(&self) -> &[Variable] {
        &self.variables
    }

    pub fn render(&self, values: &HashMap<String, String>) -> Result<String> {
        self.validate()?;
        let mut output = String::with_capacity(self.source.len());
        let mut cursor = 0;
        for placeholder in &self.placeholders {
            let variable = &self.variables[placeholder.variable];
            let value = values
                .get(&variable.name)
                .or(variable.default.as_ref())
                .ok_or_else(|| Error::MissingVariable(variable.name.clone()))?;
            output.push_str(&self.source[cursor..placeholder.start]);
            output.push_str(value);
            cursor = placeholder.end;
        }
        output.push_str(&self.source[cursor..]);
        Ok(output)
    }
}

pub fn single_brace_variables(template: &str) -> Vec<(usize, &str)> {
    let mut result = Vec::new();
    let mut cursor = 0;
    while let Some(relative_open) = template[cursor..].find('{') {
        let open = cursor + relative_open;
        if template[open..].starts_with("{{") {
            let Some(close) = template[open + 2..].find("}}") else {
                break;
            };
            cursor = open + 2 + close + 2;
            continue;
        }
        let Some(relative_close) = template[open + 1..].find('}') else {
            break;
        };
        let close = open + 1 + relative_close;
        let candidate = &template[open + 1..close];
        if candidate.contains('{') {
            cursor = open + 1;
            continue;
        }
        if variable_expression(candidate.trim()).is_some() {
            result.push((open, &template[open..=close]));
        }
        cursor = close + 1;
    }
    result
}

fn variable_expression(candidate: &str) -> Option<(&str, Option<&str>)> {
    let (name, default) = match candidate.split_once('=') {
        Some((name, default)) => (name.trim(), Some(default.trim())),
        None => (candidate, None),
    };

    if !is_valid_variable_name(name) || default.is_some_and(|value| value.contains("{{")) {
        return None;
    }

    Some((name, default))
}

fn composition_name(candidate: &str) -> Option<&str> {
    candidate
        .strip_prefix("prompt:")
        .filter(|name| super::validate_name(name).is_ok())
}

pub(crate) fn location(template: &str, position: usize, line_offset: usize) -> String {
    let prefix = &template[..position];
    let line = line_offset + prefix.bytes().filter(|byte| *byte == b'\n').count() + 1;
    let column = prefix
        .rsplit_once('\n')
        .map_or(prefix, |(_, line)| line)
        .chars()
        .count()
        + 1;
    format!("line {line}, column {column}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(entries: &[(&str, &str)]) -> HashMap<String, String> {
        entries
            .iter()
            .map(|(key, value)| ((*key).into(), (*value).into()))
            .collect()
    }

    #[test]
    fn discovers_references_after_and_inside_invalid_expressions() {
        let source = "前言 {{bad!}} {{broken {{prompt:shared}} {{value=ok}} {{";
        let template = ParsedTemplate::parse(source);
        assert!(template.validate().is_err());
        let references = &template.compositions;
        assert_eq!(references.len(), 1);
        assert_eq!(references[0].name, "shared");
        assert_eq!(
            &source[references[0].start..references[0].end],
            "{{prompt:shared}}"
        );
        let variables = template.variables();
        assert_eq!(variables.len(), 1);
        assert_eq!(variables[0].name, "value");
        assert_eq!(variables[0].default.as_deref(), Some("ok"));
        assert_eq!(
            &source[template.placeholders[0].start..template.placeholders[0].end],
            "{{value=ok}}"
        );
    }

    #[test]
    fn detects_and_renders_variables() {
        let template = "Language: {{ language }}\n\n{{input}}";
        assert_eq!(
            ParsedTemplate::parse(template)
                .render(&values(&[("language", "rust"), ("input", "fn main() {}")]))
                .unwrap(),
            "Language: rust\n\nfn main() {}"
        );
    }

    #[test]
    fn reports_the_first_missing_variable() {
        let error = ParsedTemplate::parse("{{first}} {{second}}")
            .render(&HashMap::new())
            .unwrap_err();
        assert!(matches!(error, Error::MissingVariable(name) if name == "first"));
    }

    #[test]
    fn rejects_invalid_template_expressions() {
        for template in [
            "{{ daily report content }}",
            "{{1bad}}",
            "{{prompt:invalid name}}",
            "{{language:-rust}}",
            "{{value={{other}}",
            "{{value",
        ] {
            assert!(
                ParsedTemplate::parse(template).validate().is_err(),
                "{template} should be invalid"
            );
        }
        assert_eq!(
            ParsedTemplate::parse("line one\n{{ invalid name }}")
                .validate()
                .unwrap_err()
                .to_string(),
            "invalid template syntax at line 2, column 1: invalid expression `{{ invalid name }}`"
        );
    }

    #[test]
    fn uses_consistent_defaults_for_missing_variables() {
        assert_eq!(
            ParsedTemplate::parse("{{language=rust}}/{{language}}/{{query=a=b}}")
                .render(&HashMap::new())
                .unwrap(),
            "rust/rust/a=b"
        );
    }

    #[test]
    fn explicit_values_override_defaults_including_with_an_empty_value() {
        assert_eq!(
            ParsedTemplate::parse("{{language=rust}}")
                .render(&values(&[("language", "go")]))
                .unwrap(),
            "go"
        );
        assert_eq!(
            ParsedTemplate::parse("{{language=rust}}")
                .render(&values(&[("language", "")]))
                .unwrap(),
            ""
        );
    }

    #[test]
    fn rejects_conflicting_defaults_for_the_same_variable() {
        let error = ParsedTemplate::parse("{{language=rust}}\n{{ language = go }}")
            .validate()
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "invalid template syntax at line 2, column 1: conflicting defaults for variable `language`"
        );
    }

    #[test]
    fn allows_whitespace_around_expression_names() {
        ParsedTemplate::parse("{{ daily_report_content }} {{ prompt:shared.rules }}")
            .validate()
            .unwrap();
        assert_eq!(
            ParsedTemplate::parse("Report: {{ daily_report_content }}")
                .render(&values(&[("daily_report_content", "done")]))
                .unwrap(),
            "Report: done"
        );
    }

    #[test]
    fn supports_repeated_variables() {
        assert_eq!(
            ParsedTemplate::parse("{{x}}/{{x}}")
                .render(&values(&[("x", "a")]))
                .unwrap(),
            "a/a"
        );
    }

    #[test]
    fn leaves_single_braces_unchanged() {
        let template = "{value} and JSON: {\"outer\": {\"key\": true}}";
        assert_eq!(
            ParsedTemplate::parse(template)
                .render(&HashMap::new())
                .unwrap(),
            template
        );
    }

    #[test]
    fn detects_single_brace_variables_without_flagging_templates_or_json() {
        assert_eq!(
            single_brace_variables(
                "中文 { project=ezze-server } { image } {{ env=dev }} {{value={literal}}} {\"outer\": {\"key\": true}} { not a variable }"
            ),
            vec![(7, "{ project=ezze-server }"), (31, "{ image }")]
        );
    }

    #[test]
    fn detects_prompt_composition_references_separately() {
        assert_eq!(
            ParsedTemplate::parse("before {{ prompt:shared.rules }} after").compositions,
            vec![Composition {
                start: 7,
                end: 32,
                name: "shared.rules".into(),
            }]
        );
        assert!(
            ParsedTemplate::parse("{{prompt:shared.rules}}")
                .variables()
                .is_empty()
        );
        assert!(
            ParsedTemplate::parse("{{prompt:invalid name}}")
                .compositions
                .is_empty()
        );
    }
}
