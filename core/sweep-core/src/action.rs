//! What Sweep *would* do. This only describes actions; [`crate::Cleaner`] is what
//! moves files, and nothing can run commands yet.

use serde::{Serialize, Serializer, ser::SerializeStruct};

use crate::{GuardedPath, Tier, rule::ActionType, scan::Finding};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActionKind {
    /// Move files to the Trash, with an entry in the undo journal.
    MoveToTrash { paths: Vec<GuardedPath> },
    /// Run the owner tool, e.g. `brew cleanup`. It deletes immediately.
    RunCommand { command: Vec<String>, dry_run_command: Vec<String> },
}

/// When the user gets the disk space back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SpaceReturns {
    /// Files in the Trash still take up space.
    WhenTrashIsEmptied,
    Immediately,
}

impl ActionKind {
    /// Derived from the kind, so a command can never be labelled undoable.
    pub fn undoable(&self) -> bool {
        matches!(self, ActionKind::MoveToTrash { .. })
    }

    pub fn space_returns(&self) -> SpaceReturns {
        match self {
            ActionKind::MoveToTrash { .. } => SpaceReturns::WhenTrashIsEmptied,
            ActionKind::RunCommand { .. } => SpaceReturns::Immediately,
        }
    }
}

/// One step of a cleanup preview.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedAction {
    rule_id: String,
    tier: Tier,
    kind: ActionKind,
}

impl PlannedAction {
    /// The action for a finding. `None` for tiers 3 and 4 and for findings that
    /// are for review only.
    pub fn for_finding(finding: &Finding) -> Option<Self> {
        if !finding.tier.is_actionable() {
            return None;
        }
        let kind = match finding.action {
            ActionType::Trash => ActionKind::MoveToTrash {
                paths: finding.items.iter().map(|item| item.path.clone()).collect(),
            },
            ActionType::NativeCommand => {
                let (command, dry_run_command) = finding.command.clone()?;
                ActionKind::RunCommand { command, dry_run_command }
            }
            ActionType::ReviewOnly | ActionType::OpenUi => return None,
        };
        Some(Self { rule_id: finding.rule_id.clone(), tier: finding.tier, kind })
    }

    pub fn rule_id(&self) -> &str {
        &self.rule_id
    }

    pub fn tier(&self) -> Tier {
        self.tier
    }

    pub fn kind(&self) -> &ActionKind {
        &self.kind
    }
}

impl Serialize for PlannedAction {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut s = serializer.serialize_struct("PlannedAction", 7)?;
        s.serialize_field("rule_id", &self.rule_id)?;
        s.serialize_field("tier", &self.tier)?;
        match &self.kind {
            ActionKind::MoveToTrash { paths } => {
                s.serialize_field("type", "move_to_trash")?;
                s.serialize_field("paths", paths)?;
            }
            ActionKind::RunCommand { command, dry_run_command } => {
                s.serialize_field("type", "run_command")?;
                s.serialize_field("command", command)?;
                s.serialize_field("dry_run_command", dry_run_command)?;
            }
        }
        s.serialize_field("undoable", &self.kind.undoable())?;
        s.serialize_field("space_returns", &self.kind.space_returns())?;
        s.end()
    }
}
