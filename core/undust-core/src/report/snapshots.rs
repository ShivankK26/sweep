//! Snapshots of the disk. Undust lists them and has no command that deletes one.

use super::{Draft, Finding, NoAnswer, Part, Reporter, Section};
use crate::Tier;

const TIME_MACHINE: &str = "com.apple.TimeMachine.";
const UPDATE: &str = "com.apple.os.update-";

pub fn look(reporter: &Reporter, draft: &mut Draft) {
    let answer = match reporter.ask.ask(&["tmutil", "listlocalsnapshots", "/"]) {
        Ok(answer) => answer,
        Err(NoAnswer::NotInstalled) => {
            return draft.skipped(Section::Snapshots, "This Mac has no 'tmutil'");
        }
        Err(NoAnswer::Failed) => {
            return draft
                .skipped(Section::Snapshots, "macOS did not say which snapshots there are");
        }
    };
    let Snapshots { time_machine, updates, others } = Snapshots::parse(&answer);
    let mut add = |id: &str, title: &str, tier, reason: &str, names: Vec<String>| {
        if names.is_empty() {
            return;
        }
        let count = names.len() as u64;
        let parts = names.into_iter().map(|name| Part { name, bytes: None }).collect();
        let mut finding =
            Finding::new(Section::Snapshots, id, title, tier).because(reason).with_parts(parts);
        finding.items = count;
        draft.findings.push(finding);
    };
    add(
        "time_machine",
        "Local Time Machine snapshots",
        Tier::Personal,
        "They hold what was deleted lately, so that space is not free yet. macOS removes them \
         by itself after a day, or when it needs the space.",
        time_machine,
    );
    add(
        "macos_updates",
        "Snapshots of macOS updates",
        Tier::Keep,
        "They belong to the system, and macOS removes them itself. Never delete one.",
        updates,
    );
    add(
        "others",
        "Snapshots of other programs",
        Tier::Keep,
        "A backup program made them. Only that program should remove them.",
        others,
    );
    if draft.findings.iter().any(|finding| finding.section == Section::Snapshots) {
        draft.remark(
            Section::Snapshots,
            "macOS does not say how large a snapshot is. What it could free by itself is \
             'purgeable'",
        );
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Snapshots {
    /// When they were made.
    time_machine: Vec<String>,
    updates: Vec<String>,
    others: Vec<String>,
}

impl Snapshots {
    fn parse(answer: &str) -> Self {
        let mut all = Self::default();
        // The first line says which disk it is about.
        let names = answer.lines().map(str::trim).filter(|line| {
            !line.is_empty() && !line.ends_with(':') && !line.contains(char::is_whitespace)
        });
        for name in names {
            if let Some(date) = name.strip_prefix(TIME_MACHINE) {
                all.time_machine.push(date.trim_end_matches(".local").into());
            } else if name.starts_with(UPDATE) {
                all.updates.push(name.into());
            } else {
                all.others.push(name.into());
            }
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_machine_is_told_apart_from_updates() {
        let answer = "Snapshots for disk /:\n\
             com.apple.TimeMachine.2026-12-27-101112.local\n\
             com.apple.os.update-0123ABCD\n\
             com.apple.os.update-MSUPrepareUpdate\n\
             com.example.backup.7\n";
        let found = Snapshots::parse(answer);
        assert_eq!(found.time_machine, ["2026-12-27-101112"]);
        assert_eq!(found.updates.len(), 2);
        assert_eq!(found.others, ["com.example.backup.7"]);
        for nothing in ["", "Snapshots for disk /:\n", "No local snapshots here\n"] {
            assert_eq!(Snapshots::parse(nothing), Snapshots::default());
        }
    }
}
