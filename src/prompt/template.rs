use std::collections::HashMap;

use crate::error::{Error, Result};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Placeholder {
    pub start: usize,
    pub end: usize,
    pub name: String,
    pub default: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Composition {
    pub start: usize,
    pub end: usize,
    pub name: String,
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

pub fn validate(template: &str) -> Result<()> {
    validate_with_line_offset(template, 0)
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

pub(crate) fn validate_with_line_offset(template: &str, line_offset: usize) -> Result<()> {
    let mut defaults = HashMap::new();
    for expression in expressions(template) {
        let message = match expression.kind {
            ExpressionKind::Variable {
                name,
                default: Some(default),
            } => {
                if let Some(existing) = defaults.insert(name, default)
                    && existing != default
                {
                    Some(format!("conflicting defaults for variable `{name}`"))
                } else {
                    None
                }
            }
            ExpressionKind::Variable { default: None, .. } | ExpressionKind::Composition(_) => None,
            ExpressionKind::Invalid => Some(format!(
                "invalid expression `{}`",
                &template[expression.start..expression.end]
            )),
            ExpressionKind::Unclosed => Some("unclosed `{{`".to_owned()),
        };
        if let Some(message) = message {
            return Err(syntax_error(
                template,
                expression.start,
                line_offset,
                &message,
            ));
        }
    }
    Ok(())
}

pub fn placeholders(template: &str) -> Vec<Placeholder> {
    expressions(template)
        .filter_map(|expression| {
            if let ExpressionKind::Variable { name, default } = expression.kind {
                Some(Placeholder {
                    start: expression.start,
                    end: expression.end,
                    name: name.to_owned(),
                    default: default.map(str::to_owned),
                })
            } else {
                None
            }
        })
        .collect()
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

pub fn compositions(template: &str) -> Vec<Composition> {
    expressions(template)
        .filter_map(|expression| {
            if let ExpressionKind::Composition(name) = expression.kind {
                Some(Composition {
                    start: expression.start,
                    end: expression.end,
                    name: name.to_owned(),
                })
            } else {
                None
            }
        })
        .collect()
}

pub fn render(template: &str, values: &HashMap<String, String>) -> Result<String> {
    validate(template)?;
    let placeholders = placeholders(template);
    let defaults: HashMap<&str, &str> = placeholders
        .iter()
        .filter_map(|placeholder| {
            placeholder
                .default
                .as_deref()
                .map(|default| (placeholder.name.as_str(), default))
        })
        .collect();
    for placeholder in &placeholders {
        if !values.contains_key(&placeholder.name)
            && !defaults.contains_key(placeholder.name.as_str())
        {
            return Err(Error::MissingVariable(placeholder.name.clone()));
        }
    }

    let extra_capacity: usize = placeholders
        .iter()
        .filter_map(|placeholder| {
            values
                .get(&placeholder.name)
                .map(String::as_str)
                .or_else(|| defaults.get(placeholder.name.as_str()).copied())
        })
        .map(str::len)
        .sum();
    let mut output = String::with_capacity(template.len() + extra_capacity);
    let mut cursor = 0;
    for placeholder in &placeholders {
        output.push_str(&template[cursor..placeholder.start]);
        let value = values
            .get(&placeholder.name)
            .map(String::as_str)
            .or_else(|| defaults.get(placeholder.name.as_str()).copied())
            .expect("all placeholder values were checked before rendering");
        output.push_str(value);
        cursor = placeholder.end;
    }
    output.push_str(&template[cursor..]);
    Ok(output)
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

fn syntax_error(template: &str, position: usize, line_offset: usize, message: &str) -> Error {
    let location = location(template, position, line_offset);
    Error::Message(format!("invalid template syntax at {location}: {message}"))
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
        assert!(validate(source).is_err());
        let references = compositions(source);
        assert_eq!(references.len(), 1);
        assert_eq!(references[0].name, "shared");
        assert_eq!(
            &source[references[0].start..references[0].end],
            "{{prompt:shared}}"
        );
        let variables = placeholders(source);
        assert_eq!(variables.len(), 1);
        assert_eq!(variables[0].name, "value");
        assert_eq!(variables[0].default.as_deref(), Some("ok"));
        assert_eq!(
            &source[variables[0].start..variables[0].end],
            "{{value=ok}}"
        );
    }

    #[test]
    fn detects_and_renders_variables() {
        let template = "Language: {{ language }}\n\n{{input}}";
        assert_eq!(
            render(
                template,
                &values(&[("language", "rust"), ("input", "fn main() {}")])
            )
            .unwrap(),
            "Language: rust\n\nfn main() {}"
        );
    }

    #[test]
    fn reports_the_first_missing_variable() {
        let error = render("{{first}} {{second}}", &HashMap::new()).unwrap_err();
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
            assert!(validate(template).is_err(), "{template} should be invalid");
        }
        assert_eq!(
            validate("line one\n{{ invalid name }}")
                .unwrap_err()
                .to_string(),
            "invalid template syntax at line 2, column 1: invalid expression `{{ invalid name }}`"
        );
    }

    #[test]
    fn uses_consistent_defaults_for_missing_variables() {
        assert_eq!(
            render(
                "{{language=rust}}/{{language}}/{{query=a=b}}",
                &HashMap::new()
            )
            .unwrap(),
            "rust/rust/a=b"
        );
    }

    #[test]
    fn explicit_values_override_defaults_including_with_an_empty_value() {
        assert_eq!(
            render("{{language=rust}}", &values(&[("language", "go")])).unwrap(),
            "go"
        );
        assert_eq!(
            render("{{language=rust}}", &values(&[("language", "")])).unwrap(),
            ""
        );
    }

    #[test]
    fn rejects_conflicting_defaults_for_the_same_variable() {
        let error = validate("{{language=rust}}\n{{ language = go }}").unwrap_err();
        assert_eq!(
            error.to_string(),
            "invalid template syntax at line 2, column 1: conflicting defaults for variable `language`"
        );
    }

    #[test]
    fn allows_whitespace_around_expression_names() {
        validate("{{ daily_report_content }} {{ prompt:shared.rules }}").unwrap();
        assert_eq!(
            render(
                "Report: {{ daily_report_content }}",
                &values(&[("daily_report_content", "done")])
            )
            .unwrap(),
            "Report: done"
        );
    }

    #[test]
    fn supports_repeated_variables() {
        assert_eq!(
            render("{{x}}/{{x}}", &values(&[("x", "a")])).unwrap(),
            "a/a"
        );
    }

    #[test]
    fn leaves_single_braces_unchanged() {
        let template = "{value} and JSON: {\"outer\": {\"key\": true}}";
        assert_eq!(render(template, &HashMap::new()).unwrap(), template);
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
            compositions("before {{ prompt:shared.rules }} after"),
            vec![Composition {
                start: 7,
                end: 32,
                name: "shared.rules".into(),
            }]
        );
        assert!(placeholders("{{prompt:shared.rules}}").is_empty());
        assert!(compositions("{{prompt:invalid name}}").is_empty());
    }
}
