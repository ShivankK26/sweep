//! Questions to other programs, such as `docker system df`. Only to those of `tool.rs`.

use std::{
    io,
    path::{Path, PathBuf},
};

use crate::{GuardedPath, ItemId, Tools, Trash};

/// Answers for other programs. A trait so that tests can use recorded answers.
pub trait Ask {
    /// What the program prints. The first part of `argv` is its name.
    fn ask(&self, argv: &[&str]) -> Result<String, NoAnswer>;
}

/// Why there is no answer. Not what the program said: that can contain anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoAnswer {
    NotInstalled,
    Failed,
}

impl Ask for Tools {
    fn ask(&self, argv: &[&str]) -> Result<String, NoAnswer> {
        let name = argv.first().ok_or(NoAnswer::NotInstalled)?;
        let program = self.who_answers(name).ok_or(NoAnswer::NotInstalled)?;
        let argv: Vec<String> = argv.iter().map(|part| part.to_string()).collect();
        match Tools::ask(self, &program, &argv) {
            Ok(finished) if !finished.truncated => Ok(finished.stdout),
            _ => Err(NoAnswer::Failed),
        }
    }
}

/// The uninstaller and `undust purge` want one, although they do not use it to look. This one
/// refuses everything.
pub struct NoTrash;

impl Trash for NoTrash {
    fn folder(&self) -> PathBuf {
        PathBuf::new()
    }

    fn put(&self, _item: &GuardedPath) -> io::Result<PathBuf> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn holds(&self, _path: &Path) -> bool {
        false
    }

    fn find(&self, _id: &ItemId) -> io::Result<Option<PathBuf>> {
        Ok(None)
    }
}
