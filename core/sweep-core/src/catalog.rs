//! Loading the rules catalog. A catalog only loads if every rule is valid.

use std::{fs, io, path::Path};

use crate::{
    rule::Rule,
    validate::{self, Problem},
};

/// The catalog compiled into this build: `(file name, YAML)`.
const EMBEDDED: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/catalog.rs"));

#[derive(Debug, thiserror::Error)]
pub enum CatalogError {
    #[error("cannot read rules from {path}: {source}")]
    Io { path: String, source: io::Error },
    #[error("the rules catalog has {} problem(s):\n{}", .0.len(), join(.0))]
    Invalid(Vec<Problem>),
}

fn join(problems: &[Problem]) -> String {
    problems.iter().map(|p| format!("  {p}")).collect::<Vec<_>>().join("\n")
}

/// A validated set of rules, sorted by id.
#[derive(Clone, Debug)]
pub struct Catalog {
    rules: Vec<Rule>,
}

impl Catalog {
    /// The catalog shipped with this build.
    pub fn embedded() -> Result<Self, CatalogError> {
        Self::from_sources(EMBEDDED.iter().copied())
    }

    /// Loads every `*.yaml` file in `dir` (not in subfolders).
    pub fn from_dir(dir: &Path) -> Result<Self, CatalogError> {
        let io_error =
            |path: &Path, source| CatalogError::Io { path: path.display().to_string(), source };
        let mut sources = Vec::new();
        for entry in fs::read_dir(dir).map_err(|e| io_error(dir, e))? {
            let path = entry.map_err(|e| io_error(dir, e))?.path();
            if path.extension().is_some_and(|ext| ext == "yaml") {
                let text = fs::read_to_string(&path).map_err(|e| io_error(&path, e))?;
                let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                sources.push((name, text));
            }
        }
        if sources.is_empty() {
            let none = io::Error::new(io::ErrorKind::NotFound, "no .yaml files found");
            return Err(io_error(dir, none));
        }
        Self::from_sources(sources.iter().map(|(name, text)| (name.as_str(), text.as_str())))
    }

    /// Parses and validates `(file name, YAML)` pairs, reporting every problem.
    pub fn from_sources<'a>(
        sources: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Result<Self, CatalogError> {
        let mut rules: Vec<Rule> = Vec::new();
        let mut problems = Vec::new();
        for (file, text) in sources {
            match serde_yaml_ng::from_str::<Rule>(text) {
                Ok(rule) => {
                    problems.extend(validate::rule(file, &rule));
                    if rules.iter().any(|other| other.id == rule.id) {
                        problems.push(Problem::new(file, format!("duplicate id '{}'", rule.id)));
                    }
                    rules.push(rule);
                }
                Err(e) => problems.push(Problem::new(file, e.to_string())),
            }
        }
        if !problems.is_empty() {
            return Err(CatalogError::Invalid(problems));
        }
        rules.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(Self { rules })
    }

    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    pub fn get(&self, id: &str) -> Option<&Rule> {
        self.rules.iter().find(|rule| rule.id == id)
    }

    /// Keeps only the rules `keep` accepts.
    pub fn filtered(mut self, keep: impl FnMut(&Rule) -> bool) -> Self {
        self.rules.retain(keep);
        self
    }
}
