use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

use super::template::{ParsedTemplate, location};
use crate::error::{Error, Result};

pub(crate) fn expand(
    name: &str,
    content: String,
    load: impl FnMut(&str) -> Result<Option<String>>,
) -> Result<Rc<ParsedTemplate>> {
    let mut resolver = Resolver::new(load);
    let source = Rc::new(ParsedTemplate::parse(content));
    let template = resolver
        .visit(name, source, &mut Mode::Render)?
        .expect("rendering stops on the first unresolved reference");
    template.validate()?;
    Ok(template)
}

pub(crate) struct CheckedPrompt {
    pub template: Rc<ParsedTemplate>,
    pub errors: Vec<String>,
}

pub(crate) fn check(
    names: &[String],
    load: impl FnMut(&str) -> Result<Option<String>>,
) -> Result<HashMap<String, CheckedPrompt>> {
    let mut resolver = Resolver::new(load);
    let mut expanded_errors = HashMap::new();
    for name in names {
        let source = resolver
            .source(name)?
            .ok_or_else(|| Error::PromptNotFound(name.clone()))?;
        let mut mode = Mode::Lint {
            cycle: None,
            failed: HashSet::new(),
        };
        if let Some(expanded) = resolver.visit(name, source.clone(), &mut mode)? {
            if expanded.source != source.source
                && let Err(error) = expanded.validate()
            {
                expanded_errors.insert(name, format!("Expanded content: {error}"));
            }
        } else if let Mode::Lint {
            cycle: Some(message),
            ..
        } = mode
        {
            expanded_errors.insert(name, message);
        }
    }

    // All branches have been visited. Report each missing reference at its source.
    let mut checked = HashMap::new();
    for (name, source) in &resolver.sources {
        let Some(template) = source else { continue };
        let mut errors = Vec::new();
        for reference in &template.compositions {
            if resolver.sources[&reference.name].is_none() {
                let position = location(&template.source, reference.start, 0);
                errors.push(format!("Prompt not found: {} ({position})", reference.name));
            }
        }
        if let Some(error) = expanded_errors.remove(name) {
            errors.push(error);
        }
        checked.insert(
            name.clone(),
            CheckedPrompt {
                template: template.clone(),
                errors,
            },
        );
    }
    Ok(checked)
}

enum Mode {
    Render,
    Lint {
        cycle: Option<String>,
        // A cycle's path depends on the root being checked.
        failed: HashSet<String>,
    },
}

struct Resolver<F> {
    load: F,
    sources: HashMap<String, Option<Rc<ParsedTemplate>>>,
    expanded: HashMap<String, Rc<ParsedTemplate>>,
    stack: Vec<String>,
}

impl<F: FnMut(&str) -> Result<Option<String>>> Resolver<F> {
    fn new(load: F) -> Self {
        Self {
            load,
            sources: HashMap::new(),
            expanded: HashMap::new(),
            stack: Vec::new(),
        }
    }

    fn source(&mut self, name: &str) -> Result<Option<Rc<ParsedTemplate>>> {
        if let Some(source) = self.sources.get(name) {
            return Ok(source.clone());
        }
        let source = (self.load)(name)?.map(|body| Rc::new(ParsedTemplate::parse(body)));
        self.sources.insert(name.to_owned(), source.clone());
        Ok(source)
    }

    fn visit(
        &mut self,
        name: &str,
        template: Rc<ParsedTemplate>,
        mode: &mut Mode,
    ) -> Result<Option<Rc<ParsedTemplate>>> {
        if template.compositions.is_empty() {
            return Ok(Some(template));
        }
        if let Some(expanded) = self.expanded.get(name) {
            return Ok(Some(expanded.clone()));
        }
        if let Mode::Lint { failed, .. } = mode
            && failed.contains(name)
        {
            return Ok(None);
        }

        self.stack.push(name.to_owned());
        let mut output = String::with_capacity(template.source.len());
        let mut cursor = 0;
        let mut complete = true;
        for reference in &template.compositions {
            if let Some(start) = self.stack.iter().position(|item| item == &reference.name) {
                let cycle = self.stack[start..].join(" -> ");
                let message = format!("prompt composition cycle: {cycle} -> {}", reference.name);
                match mode {
                    Mode::Render => return Err(Error::Message(message)),
                    Mode::Lint { cycle, .. } => {
                        cycle.get_or_insert(message);
                    }
                }
                complete = false;
                continue;
            }
            let Some(child) = self.source(&reference.name)? else {
                if matches!(mode, Mode::Render) {
                    return Err(Error::PromptNotFound(reference.name.clone()));
                }
                complete = false;
                continue;
            };
            if let Some(expanded) = self.visit(&reference.name, child, mode)? {
                output.push_str(&template.source[cursor..reference.start]);
                output.push_str(&expanded.source);
                cursor = reference.end;
            } else {
                complete = false;
            }
        }
        self.stack.pop();
        if !complete {
            if let Mode::Lint { failed, .. } = mode {
                failed.insert(name.to_owned());
            }
            return Ok(None);
        }
        output.push_str(&template.source[cursor..]);
        let expanded = Rc::new(ParsedTemplate::parse(output));
        self.expanded.insert(name.to_owned(), expanded.clone());
        Ok(Some(expanded))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_shared_sources_at_each_occurrence_with_one_load() {
        let mut loaded = Vec::new();
        let template = expand(
            "root",
            "{{x}} {{prompt:middle}} {{prompt:middle}} {{prompt:leaf}}".into(),
            |name| {
                loaded.push(name.to_owned());
                Ok(Some(match name {
                    "middle" => "[{{prompt:leaf}}]".into(),
                    "leaf" => "{{x=default}}".into(),
                    _ => unreachable!(),
                }))
            },
        )
        .unwrap();
        assert_eq!(loaded, ["middle", "leaf"]);
        assert_eq!(
            template.render(&HashMap::new()).unwrap(),
            "default [default] [default] default"
        );
    }

    #[test]
    fn checks_shared_failures_once_and_reports_cycles_from_each_root() {
        let mut loaded = Vec::new();
        let checked = check(&["a".into(), "b".into()], |name| {
            loaded.push(name.to_owned());
            Ok(match name {
                "a" => Some("{{prompt:b}} {{prompt:b}}".into()),
                "b" => Some("{{prompt:missing}} {{prompt:a}}".into()),
                _ => None,
            })
        })
        .unwrap();
        assert_eq!(loaded, ["a", "b", "missing"]);
        assert_eq!(
            checked["a"].errors,
            ["prompt composition cycle: a -> b -> a"]
        );
        assert_eq!(
            checked["b"].errors,
            [
                "Prompt not found: missing (line 1, column 1)",
                "prompt composition cycle: b -> a -> b",
            ]
        );
    }
}
