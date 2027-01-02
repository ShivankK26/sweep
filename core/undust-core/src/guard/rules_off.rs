//! Rules turned off on this Mac, the kill switch that works without a network: if a rule
//! turns out to be wrong, `undust rules disable <id>` stops it at once, before a fixed
//! release ships the rule with `disabled` set. Undust never asks a server which rules to
//! run.
//!
//! The list is a text file in Undust's own folder, one rule id per line. Nothing of a rule
//! on it moves or runs: the scan withholds its items, and every move and every owner
//! command asks the guard again. A list that cannot be read stops every rule.

use std::{collections::BTreeSet, io, path::Path};

use crate::{disk, journal};

/// In the folder of the journal, which the guard protects.
pub(crate) const FILE: &str = "rules-off.txt";

const HEADER: &str = "# Rules that Undust must not use on this Mac, one id per line.\n\
    # Change it with: undust rules disable <id> / undust rules enable <id>\n";

/// What the guard knows about the list.
#[derive(Clone, Debug, Default)]
pub(crate) enum RulesOff {
    #[default]
    None,
    List(BTreeSet<String>),
    Unreadable(String),
}

impl RulesOff {
    pub(crate) fn read(home: &Path) -> Self {
        match read(home) {
            Ok(ids) if ids.is_empty() => RulesOff::None,
            Ok(ids) => RulesOff::List(ids),
            Err(e) => RulesOff::Unreadable(e.to_string()),
        }
    }
}

/// The ids on the list, sorted.
pub fn read(home: &Path) -> io::Result<BTreeSet<String>> {
    let path = home.join(journal::FOLDER).join(FILE);
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(BTreeSet::new()),
        Err(e) => return Err(e),
    };
    let ids = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'));
    Ok(ids.map(String::from).collect())
}

/// Adds or removes `id`. Returns whether the list changed. The caller checks that the
/// rule exists.
pub fn set(home: &Path, id: &str, off: bool) -> io::Result<bool> {
    if id.is_empty() || id.chars().any(|c| c.is_whitespace() || c == '#') {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a rule id"));
    }
    let mut ids = read(home)?;
    let changed = if off { ids.insert(id.to_string()) } else { ids.remove(id) };
    if changed {
        let mut text = HEADER.to_string();
        for id in &ids {
            text.push_str(id);
            text.push('\n');
        }
        disk::save_note(&home.join(journal::FOLDER), FILE, text.as_bytes())?;
    }
    Ok(changed)
}
