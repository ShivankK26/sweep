//! What git knows about artifacts. Without an answer nothing moves.

use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    rc::Rc,
};

use super::{Stays, kinds::KINDS};
use crate::{Tools, guard::fold};

/// Asks once for each project.
pub(super) struct Git<'a> {
    tools: &'a Tools,
    /// The repository that each folder is in.
    folders: HashMap<PathBuf, Option<PathBuf>>,
    answers: HashMap<PathBuf, Rc<Result<Listed, String>>>,
    /// Whether all work in a folder is somewhere else, see [`Tools::ask_git_saved`].
    saved: HashMap<PathBuf, Result<Option<String>, String>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Known {
    /// Neither tracked nor ignored.
    New,
    Tracked,
}

/// Artifacts in which git tracks files, or sees new ones.
#[derive(Default)]
struct Listed {
    /// By folded path within the folder that git was asked about.
    paths: HashMap<String, Known>,
    /// Those with letters outside of ASCII, by depth and name. macOS and git can write the
    /// same letter in different ways, so for these a similar place counts.
    similar: HashMap<(usize, String), Known>,
}

impl<'a> Git<'a> {
    pub fn new(tools: &'a Tools) -> Self {
        Self { tools, folders: HashMap::new(), answers: HashMap::new(), saved: HashMap::new() }
    }

    /// Whether git speaks against moving `artifact`, which is in `project`. `Ok` also if
    /// there is no repository.
    pub fn check(
        &mut self,
        artifact: &Path,
        project: &Path,
        is_generic: bool,
    ) -> Result<(), Stays> {
        let unknown = |why: &str| Stays::GitUnknown(why.into());
        let folder = artifact.parent().ok_or_else(|| unknown("it is in no folder"))?;
        let Some(repository) = self.repository(folder) else { return Ok(()) };
        // Some people have their whole home folder in git, and most of it is none of our
        // business.
        let scope = if project.starts_with(&repository) && artifact.starts_with(project) {
            project
        } else {
            &repository
        };
        let listed = self.listed(scope);
        let listed = listed.as_ref().as_ref().map_err(|why| unknown(why))?;
        let inside = artifact.strip_prefix(scope).ok().and_then(Path::to_str);
        match listed.find(inside.ok_or_else(|| unknown("its path is not valid text"))?) {
            Some(Known::Tracked) => return Err(Stays::GitTracks),
            Some(Known::New) if is_generic => return Err(Stays::GitDoesNotIgnore),
            _ => {}
        }
        // Nothing of a project goes while work in it exists only on this Mac.
        match self.saved(scope) {
            Ok(None) => Ok(()),
            Ok(Some(why)) => Err(Stays::NotSaved(why)),
            Err(why) => Err(Stays::SavedUnknown(why)),
        }
    }

    fn saved(&mut self, scope: &Path) -> Result<Option<String>, String> {
        if let Some(known) = self.saved.get(scope) {
            return known.clone();
        }
        let program = self.tools.find("git").into_iter().next();
        let saved = match program {
            Some(program) => self.tools.ask_git_saved(&program, scope),
            None => Err("git is not installed".into()),
        };
        self.saved.insert(scope.into(), saved.clone());
        saved
    }

    fn repository(&mut self, folder: &Path) -> Option<PathBuf> {
        if let Some(known) = self.folders.get(folder) {
            return known.clone();
        }
        let found = match folder.join(".git").symlink_metadata() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                folder.parent().and_then(|parent| self.repository(parent))
            }
            // If it cannot be read, git has to say what is there.
            _ => Some(folder.into()),
        };
        self.folders.insert(folder.into(), found.clone());
        found
    }

    fn listed(&mut self, scope: &Path) -> Rc<Result<Listed, String>> {
        if let Some(known) = self.answers.get(scope) {
            return known.clone();
        }
        let listed = Rc::new(self.ask(scope));
        self.answers.insert(scope.into(), listed.clone());
        listed
    }

    fn ask(&self, scope: &Path) -> Result<Listed, String> {
        let program = self.tools.find("git").into_iter().next().ok_or("git is not installed")?;
        let names: Vec<&str> = KINDS.iter().map(|kind| kind.name).collect();
        let answer = self.tools.ask_git(&program, scope, &names)?;
        if answer.truncated {
            return Err("git lists too many files".into());
        }
        Listed::parse(&answer.stdout).ok_or_else(|| "git gave an unexpected answer".into())
    }
}

impl Listed {
    /// Reads `H path` and `? path`, each with a zero at the end.
    fn parse(answer: &str) -> Option<Self> {
        let mut listed = Self::default();
        for line in answer.split_terminator('\0') {
            let (tag, path) = line.split_once(' ')?;
            // All other tags are about tracked files, such as one with a conflict.
            let known = if tag == "?" { Known::New } else { Known::Tracked };
            let mut above = String::new();
            for (depth, name) in path.split('/').enumerate() {
                let folded = fold(name);
                if depth > 0 {
                    above.push('/');
                }
                above.push_str(&folded);
                if !KINDS.iter().any(|kind| fold(kind.name) == folded) {
                    continue;
                }
                let note = |known_before: &mut Known| *known_before = known.max(*known_before);
                listed.paths.entry(above.clone()).and_modify(note).or_insert(known);
                if !path.is_ascii() {
                    listed.similar.entry((depth, folded)).and_modify(note).or_insert(known);
                }
            }
        }
        Some(listed)
    }

    /// `artifact` is the path within the folder that git was asked about.
    fn find(&self, artifact: &str) -> Option<Known> {
        let exact = self.paths.get(&fold(artifact)).copied();
        if artifact.is_ascii() {
            return exact;
        }
        let names: Vec<&str> = artifact.split('/').collect();
        let similar = self.similar.get(&(names.len() - 1, fold(names.last()?)));
        exact.max(similar.copied())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_read_without_guessing() {
        let listed = Listed::parse(
            "H Sub/Build/f\0? new/build/\0? b/build/more\0H b/build/tracked\0H build\0S x/dist/a/b\0",
        )
        .unwrap();
        for (path, known) in [
            ("sub/build", Some(Known::Tracked)),
            ("new/build", Some(Known::New)),
            ("b/build", Some(Known::Tracked)),
            ("build", Some(Known::Tracked)),
            ("x/dist", Some(Known::Tracked)),
            ("other/build", None),
            ("x/dist/a/build", None),
        ] {
            assert_eq!(listed.find(path), known, "{path}");
        }
        assert!(Listed::parse("nonsense\0").is_none());
        assert!(Listed::parse("").unwrap().paths.is_empty());
    }

    #[test]
    fn letters_can_be_written_in_two_ways() {
        let listed = Listed::parse("H caf\u{e9}/build/f\0H a/dist/\u{e9}\0").unwrap();
        assert_eq!(listed.find("cafe\u{301}/build"), Some(Known::Tracked));
        assert_eq!(listed.find("caf\u{e9}/build"), Some(Known::Tracked));
        assert_eq!(listed.find("cafe\u{301}/x/build"), None);
        assert_eq!(listed.find("b/dist"), None, "nothing to confuse here");
    }
}
