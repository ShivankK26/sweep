//! Path patterns used by rules: `~`, `{a,b}` and per-component globs.

use std::path::{Path, PathBuf};

use globset::{GlobBuilder, GlobMatcher, GlobSet, GlobSetBuilder};

/// Replaces a leading `~` with `home`.
pub fn expand_home(pattern: &str, home: &Path) -> PathBuf {
    match pattern.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None if pattern == "~" => home.to_path_buf(),
        None => PathBuf::from(pattern),
    }
}

/// Expands `{a,b}` into separate patterns. Alternatives may contain `/`.
/// Returns `None` for unbalanced or nested braces.
pub fn expand_braces(pattern: &str) -> Option<Vec<String>> {
    let Some(open) = pattern.find('{') else {
        return (!pattern.contains('}')).then(|| vec![pattern.to_string()]);
    };
    let close = open + pattern[open..].find('}')?;
    let (before, body, after) =
        (&pattern[..open], &pattern[open + 1..close], &pattern[close + 1..]);
    if before.contains('}') || body.contains('{') {
        return None;
    }
    let tails = expand_braces(after)?;
    Some(
        body.split(',')
            .flat_map(|option| tails.iter().map(move |tail| format!("{before}{option}{tail}")))
            .collect(),
    )
}

pub fn is_glob(component: &str) -> bool {
    component.contains(['*', '?', '['])
}

/// Compiles one path component. macOS file names ignore case.
pub fn component_glob(component: &str) -> Result<GlobMatcher, globset::Error> {
    Ok(GlobBuilder::new(component)
        .literal_separator(true)
        .case_insensitive(true)
        .build()?
        .compile_matcher())
}

/// A set of whole-path globs such as a rule's `never_touch`.
#[derive(Debug, Default)]
pub struct PathSet(GlobSet);

impl PathSet {
    pub fn new(patterns: &[String], home: &Path) -> Result<Self, globset::Error> {
        let mut set = GlobSetBuilder::new();
        for pattern in patterns {
            // The home folder is a literal, even if its name has glob characters.
            let full = match pattern.strip_prefix("~/") {
                Some(rest) => format!("{}/{rest}", globset::escape(&home.to_string_lossy())),
                None => pattern.clone(),
            };
            set.add(
                GlobBuilder::new(&full).literal_separator(true).case_insensitive(true).build()?,
            );
        }
        Ok(Self(set.build()?))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn matches(&self, path: &Path) -> bool {
        self.0.is_match(path)
    }

    /// Whether `path` or one of its parents matches.
    pub fn covers(&self, path: &Path) -> bool {
        !self.0.is_empty() && path.ancestors().any(|p| self.0.is_match(p))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn braces_expand_to_every_combination() {
        assert_eq!(expand_braces("a/b").unwrap(), ["a/b"]);
        assert_eq!(expand_braces("{a,b/c}/{x,y}").unwrap(), ["a/x", "a/y", "b/c/x", "b/c/y"]);
        for broken in ["{a", "a}", "{a,{b,c}}", "}{", "{a}}"] {
            assert_eq!(expand_braces(broken), None, "{broken}");
        }
    }

    #[test]
    fn a_path_set_covers_contents_and_treats_home_literally() {
        let home = Path::new("/Users/[alex]*");
        let set = PathSet::new(&["~/Keep".into(), "**/Login Data*".into()], home).unwrap();
        assert!(set.covers(Path::new("/Users/[alex]*/keep/inner/file")));
        assert!(set.covers(Path::new("/x/y/Login Data-journal")));
        assert!(!set.covers(Path::new("/Users/alex1/Keep")));
        assert!(!set.covers(Path::new("/Users/[alex]*/Keeper")));
    }
}
