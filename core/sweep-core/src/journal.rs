//! The undo journal's format, documented in `docs/UNDO-JOURNAL.md`.
//!
//! Nothing reads or writes a journal file yet: Phase 0 has no actions to record.

use serde::{Deserialize, Serialize};

use crate::Tier;

pub const JOURNAL_VERSION: u32 = 1;

/// One line of the journal (JSON Lines).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "RawEntry", into = "RawEntry")]
pub struct Entry {
    /// Unique per entry; undo entries refer to it.
    pub id: String,
    pub at_unix_ms: u64,
    pub rule_id: String,
    pub tier: Tier,
    pub event: Event,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Event {
    /// Written *before* the move, so a crash never leaves an unrecorded change.
    TrashIntent {
        original_path: String,
        allocated_bytes: u64,
    },
    /// The move succeeded. `trashed_path` is where the Trash put the item.
    Trashed {
        intent_id: String,
        original_path: String,
        trashed_path: String,
        allocated_bytes: u64,
    },
    TrashFailed {
        intent_id: String,
        error: String,
    },
    /// An owner command ran. Never undoable.
    CommandRan {
        command: Vec<String>,
        exit_code: Option<i32>,
        freed_bytes: Option<u64>,
    },
    /// A `trashed` entry was put back.
    Restored {
        trashed_id: String,
    },
}

impl Event {
    pub fn undoable(&self) -> bool {
        matches!(self, Event::Trashed { .. })
    }
}

/// What is on disk: `Entry` plus the two fields derived from it. Reading checks
/// them, so an edited or newer journal is refused instead of misread.
#[derive(Serialize, Deserialize)]
struct RawEntry {
    v: u32,
    id: String,
    at_unix_ms: u64,
    rule_id: String,
    tier: Tier,
    undoable: bool,
    event: Event,
}

impl From<Entry> for RawEntry {
    fn from(entry: Entry) -> Self {
        Self {
            v: JOURNAL_VERSION,
            undoable: entry.event.undoable(),
            id: entry.id,
            at_unix_ms: entry.at_unix_ms,
            rule_id: entry.rule_id,
            tier: entry.tier,
            event: entry.event,
        }
    }
}

impl TryFrom<RawEntry> for Entry {
    type Error = String;

    fn try_from(raw: RawEntry) -> Result<Self, String> {
        if raw.v != JOURNAL_VERSION {
            return Err(format!("unsupported journal version {}", raw.v));
        }
        if raw.undoable != raw.event.undoable() {
            return Err(format!("entry {} has the wrong 'undoable' value", raw.id));
        }
        Ok(Self {
            id: raw.id,
            at_unix_ms: raw.at_unix_ms,
            rule_id: raw.rule_id,
            tier: raw.tier,
            event: raw.event,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(event: Event) -> Entry {
        Entry {
            id: "e2".into(),
            at_unix_ms: 1_800_000_000_000,
            rule_id: "xcode.derived_data".into(),
            tier: Tier::Safest,
            event,
        }
    }

    #[test]
    fn a_trash_move_round_trips_in_the_documented_format() {
        let entry = entry(Event::Trashed {
            intent_id: "e1".into(),
            original_path: "/Users/alex/a".into(),
            trashed_path: "/Users/alex/.Trash/a".into(),
            allocated_bytes: 4096,
        });
        let line = serde_json::to_string(&entry).unwrap();
        // The same line is the example in docs/UNDO-JOURNAL.md.
        assert_eq!(
            line,
            r#"{"v":1,"id":"e2","at_unix_ms":1800000000000,"rule_id":"xcode.derived_data","tier":1,"undoable":true,"event":{"type":"trashed","intent_id":"e1","original_path":"/Users/alex/a","trashed_path":"/Users/alex/.Trash/a","allocated_bytes":4096}}"#
        );
        assert!(include_str!("../../../docs/UNDO-JOURNAL.md").contains(&line));
        assert_eq!(serde_json::from_str::<Entry>(&line).unwrap(), entry);
    }

    #[test]
    fn a_command_is_never_undoable() {
        let command = entry(Event::CommandRan {
            command: vec!["brew".into(), "cleanup".into()],
            exit_code: Some(0),
            freed_bytes: None,
        });
        let line = serde_json::to_string(&command).unwrap();
        assert!(line.contains(r#""undoable":false"#));
        let forged = line.replace(r#""undoable":false"#, r#""undoable":true"#);
        assert!(serde_json::from_str::<Entry>(&forged).is_err());
    }

    #[test]
    fn other_versions_are_refused() {
        let line = serde_json::to_string(&entry(Event::Restored { trashed_id: "e1".into() }));
        assert!(
            serde_json::from_str::<Entry>(&line.unwrap().replace("\"v\":1", "\"v\":2")).is_err()
        );
    }
}
