//! The history of cleanups, and putting back parts of it, in fake home folders.
#![allow(clippy::disallowed_methods)]

use std::{
    fs,
    path::{Path, PathBuf},
};

use undust_core::{
    FolderTrash, History, ItemId, ItemStatus, Journal, PathGuard, Session, Tier, Trash, UndoError,
    UndoOutcome, UndoTarget,
    journal::Event,
    preview_undo, sessions,
    undo::{Undone, undo},
};

struct Home {
    _tmp: tempfile::TempDir,
    guard: PathGuard,
    trash: FolderTrash,
}

impl Home {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("home/cache")).unwrap();
        let guard = PathGuard::for_home(&tmp.path().join("home")).unwrap();
        let trash = FolderTrash::new(guard.home());
        fs::create_dir_all(trash.folder()).unwrap();
        Self { _tmp: tmp, guard, trash }
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.guard.home().join(relative)
    }

    fn trashed(&self, name: &str) -> PathBuf {
        self.trash.folder().join(name)
    }

    fn append(&self, run: &str, rule: &str, event: Event) -> String {
        let mut journal = Journal::open(self.guard.home()).unwrap();
        journal.append(run, rule, Tier::Safest, event).unwrap()
    }

    /// Records a move of `~/cache/<name>`, which is 1000 bytes large.
    fn add(&self, run: &str, name: &str) -> String {
        self.add_from(run, name, &self.path("cache").join(name))
    }

    fn add_from(&self, run: &str, name: &str, original: &Path) -> String {
        let trashed = self.trashed(name);
        fs::write(&trashed, name).unwrap();
        let event = Event::Trashed {
            intent_id: format!("intent-{name}"),
            original_path: original.display().to_string(),
            trashed_path: trashed.display().to_string(),
            allocated_bytes: 1000,
            item: ItemId::at(&trashed).unwrap(),
        };
        self.append(run, "t.files", event)
    }

    fn add_command(&self, run: &str, freed_bytes: Option<u64>) -> String {
        let command = vec!["brew".into(), "cleanup".into()];
        let intent_id = "intent-brew".into();
        let event =
            Event::CommandRan { intent_id, command, exit_code: Some(0), freed_bytes, error: None };
        self.append(run, "t.command", event)
    }

    fn history(&self) -> History {
        History::read(self.guard.home()).unwrap()
    }

    fn sessions(&self) -> Vec<Session> {
        sessions(&self.guard, &self.trash, &self.history())
    }

    /// The status of each item of the only session.
    fn statuses(&self) -> Vec<ItemStatus> {
        let mut sessions = self.sessions();
        assert_eq!(sessions.len(), 1);
        sessions.remove(0).items.into_iter().map(|item| item.status).collect()
    }

    fn preview(&self, target: &UndoTarget) -> Result<Vec<Undone>, UndoError> {
        preview_undo(&self.guard, &self.trash, &self.history(), target)
    }

    fn undo(&self, target: &UndoTarget) -> Result<Vec<Undone>, UndoError> {
        let mut journal = Journal::open(self.guard.home()).unwrap();
        undo(&self.guard, &self.trash, &mut journal, target)
    }

    /// Both must refuse, for the same reason, and change nothing.
    #[track_caller]
    fn refusal(&self, target: &UndoTarget) -> UndoError {
        let before = self.history().entries().to_vec();
        let error = self.preview(target).unwrap_err();
        assert_eq!(error.to_string(), self.undo(target).unwrap_err().to_string());
        assert_eq!(self.history().entries(), before);
        error
    }
}

fn whole(id: &str) -> UndoTarget {
    UndoTarget::Id(id.into())
}

fn items(session: &str, ids: &[&str]) -> UndoTarget {
    let ids = ids.iter().map(|id| id.to_string()).collect();
    UndoTarget::Items { session: Some(session.into()), ids }
}

fn outcomes(done: &[Undone]) -> Vec<&UndoOutcome> {
    done.iter().map(|item| &item.outcome).collect()
}

#[test]
fn sessions_are_listed_newest_first_with_their_totals() {
    let home = Home::new();
    assert!(home.sessions().is_empty());
    assert!(!home.path("Library").exists(), "looking creates no journal");

    let first = home.add("r1", "a");
    home.add("r1", "b");
    home.add_command("r1", None);
    std::thread::sleep(std::time::Duration::from_millis(5));
    home.add_command("r2", Some(700));
    // Belongs to the first cleanup, so it does not make it newer.
    home.undo(&whole(&first)).unwrap();
    let error = "no".into();
    home.append("r3", "t.files", Event::TrashFailed { intent_id: "x".into(), error });

    let journal = fs::read(home.path("Library/Application Support/Undust/journal.jsonl")).unwrap();
    let sessions = home.sessions();
    let ids: Vec<_> = sessions.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["r2", "r1"], "r3 did nothing");
    assert_eq!((sessions[0].items.len(), sessions[0].freed_bytes()), (0, Some(700)));

    let session = &sessions[1];
    assert_eq!(session.rule_ids, ["t.files", "t.command"]);
    assert_eq!((session.items.len(), session.commands.len()), (2, 1));
    assert_eq!((session.allocated_bytes, session.freed_bytes()), (2000, None));
    assert_eq!((session.restorable_items, session.restorable_bytes), (1, 1000));
    assert_eq!(session.items[0].status, ItemStatus::Restored);
    assert_eq!(session.items[1].status, ItemStatus::InTrash);
    let after = fs::read(home.path("Library/Application Support/Undust/journal.jsonl")).unwrap();
    assert_eq!(journal, after, "looking writes nothing");
}

#[test]
fn an_item_that_left_the_trash_is_gone_or_back() {
    let home = Home::new();
    for name in ["emptied", "moved", "dragged-back", "replaced"] {
        home.add("r1", name);
    }
    fs::remove_file(home.trashed("emptied")).unwrap();
    fs::rename(home.trashed("moved"), home.path("moved")).unwrap();
    fs::rename(home.trashed("dragged-back"), home.path("cache/dragged-back")).unwrap();
    fs::rename(home.trashed("replaced"), home.path("kept")).unwrap();
    fs::write(home.trashed("replaced"), "unrelated").unwrap();

    use ItemStatus::*;
    assert_eq!(home.statuses(), [Gone, Gone, Restored, Gone]);
    let done = home.undo(&whole("r1")).unwrap();
    use UndoOutcome as O;
    assert_eq!(outcomes(&done), [&O::Replaced, &O::WasBack, &O::Gone, &O::Gone]);
    assert_eq!(fs::read_to_string(home.trashed("replaced")).unwrap(), "unrelated");
    assert_eq!(home.statuses(), [Gone, Gone, Restored, Gone]);
}

#[test]
fn a_taken_place_blocks_the_item_until_it_is_free() {
    let home = Home::new();
    home.add("r1", "a");
    home.add_from("r1", "b", &home.path("missing/b"));
    fs::write(home.path("cache/a"), "newer").unwrap();

    let statuses = home.statuses();
    let blocked = |status: &ItemStatus, why| matches!(status, ItemStatus::Blocked(text) if text.contains(why));
    assert!(blocked(&statuses[0], "old place") && blocked(&statuses[1], "folder"), "{statuses:?}");
    assert_eq!(home.sessions()[0].restorable_items, 0);
    for done in [home.preview(&whole("r1")).unwrap(), home.undo(&whole("r1")).unwrap()] {
        assert_eq!(outcomes(&done), [&UndoOutcome::FolderMissing, &UndoOutcome::PlaceTaken]);
    }
    assert_eq!(fs::read_to_string(home.path("cache/a")).unwrap(), "newer");
    assert_eq!(fs::read_to_string(home.trashed("a")).unwrap(), "a");

    // A link that leads nowhere is something, too.
    fs::remove_file(home.path("cache/a")).unwrap();
    std::os::unix::fs::symlink("/nowhere", home.path("cache/a")).unwrap();
    assert!(blocked(&home.statuses()[0], "old place"));
    assert_eq!(home.undo(&whole("r1")).unwrap()[1].outcome, UndoOutcome::PlaceTaken);
    fs::remove_file(home.path("cache/a")).unwrap();

    assert_eq!(home.statuses()[0], ItemStatus::InTrash);
    assert_eq!(home.undo(&whole("r1")).unwrap()[1].outcome, UndoOutcome::Restored);
    assert_eq!(fs::read_to_string(home.path("cache/a")).unwrap(), "a");
}

#[test]
fn only_the_selected_items_are_put_back() {
    let home = Home::new();
    let [a, b, c] = ["a", "b", "c"].map(|name| home.add("r1", name));
    let other = home.add("r2", "other");
    let there = |name: &str| home.path("cache").join(name).exists();

    let target = items("r1", &[&a, &c, &a]);
    let preview = home.preview(&target).unwrap();
    assert_eq!(outcomes(&preview), [&UndoOutcome::Ready, &UndoOutcome::Ready]);
    assert!(!there("a") && !there("c"), "a preview moves nothing");
    let done = home.undo(&target).unwrap();
    let ids = |done: &[Undone]| done.iter().map(|item| item.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&done), ids(&preview));
    assert!(done.iter().all(|item| item.outcome == UndoOutcome::Restored));
    assert!(there("a") && !there("b") && there("c") && !there("other"));

    // One wrong id, and nothing moves.
    let is = |error: UndoError, text: &str| assert!(error.to_string().contains(text), "{error}");
    is(home.refusal(&items("r1", &[&b, &other])), "has no item");
    is(home.refusal(&items("r1", &[&b, "nope"])), "has no item");
    is(home.refusal(&items("r1", &[&b, "r1"])), "has no item");
    is(home.refusal(&items("r1", &[&b, &a])), "undone already");
    is(home.refusal(&items("r1", &[])), "nothing to undo");
    is(home.refusal(&items("nope", &[&b])), "no entry 'nope'");
    assert!(!there("b") && !there("other"));

    let last = |id: &str| UndoTarget::Items { session: None, ids: vec![id.into()] };
    is(home.refusal(&last(&b)), "'r2' has no item");
    home.undo(&last(&other)).unwrap();
    assert!(!there("b") && there("other"));
}

#[test]
fn commands_are_listed_but_never_undone() {
    let home = Home::new();
    let command = home.add_command("r1", Some(5));
    for target in [whole("r1"), whole(&command), items("r1", &[&command])] {
        assert!(matches!(home.refusal(&target), UndoError::NotUndoable(_)), "{target:?}");
    }
    assert!(matches!(home.refusal(&UndoTarget::Last), UndoError::NothingToUndo));

    // In a mixed cleanup, only the files come back.
    let file = home.add("r2", "a");
    let command = home.add_command("r2", Some(5));
    assert!(matches!(home.refusal(&items("r2", &[&file, &command])), UndoError::NotUndoable(_)));
    assert_eq!(home.undo(&whole("r2")).unwrap().len(), 1);
    assert!(home.path("cache/a").exists());
}

/// Anyone who can write the journal could put any path into it.
#[test]
fn places_the_guard_protects_are_never_restored_to() {
    let outside = [
        "/System/Library/x",
        "/usr/bin/x",
        "/etc/x",
        "/Users/somebody-else/x",
        "/home/somebody-else/x",
        "relative/x",
    ];
    let inside = ["Documents/x", ".ssh/x", "Library/Keychains/x", "cache/../.ssh/x", "Library"];
    let home = Home::new();
    for folder in ["Documents", ".ssh", "Library/Keychains"] {
        fs::create_dir_all(home.path(folder)).unwrap();
    }
    let outside = outside.iter().map(PathBuf::from);
    let targets: Vec<PathBuf> = outside.chain(inside.iter().map(|path| home.path(path))).collect();
    let mut ids = Vec::new();
    for (n, original) in targets.iter().enumerate() {
        ids.push(home.add_from("r1", &format!("item{n}"), original));
    }

    let statuses = home.statuses();
    assert!(statuses.iter().all(|s| matches!(s, ItemStatus::Blocked(_))), "{statuses:?}");
    assert_eq!(home.sessions()[0].restorable_items, 0);
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    for target in [whole("r1"), items("r1", &ids)] {
        for done in [home.preview(&target).unwrap(), home.undo(&target).unwrap()] {
            assert_eq!(done.len(), targets.len());
            for item in done {
                assert!(matches!(item.outcome, UndoOutcome::Refused(_)), "{item:?}");
            }
        }
    }
    for (n, original) in targets.iter().enumerate() {
        assert!(home.trashed(&format!("item{n}")).exists(), "{}", original.display());
    }
    assert_eq!(fs::read_dir(home.path(".ssh")).unwrap().count(), 0);
}

#[test]
fn only_items_in_the_trash_are_moved() {
    let home = Home::new();
    let secret = home.path("secret");
    fs::write(&secret, "secret").unwrap();
    let escape = home.trash.folder().join("../../../../secret");
    for trashed in [&secret, &escape] {
        let event = Event::Trashed {
            intent_id: "i".into(),
            original_path: home.path("cache/stolen").display().to_string(),
            trashed_path: trashed.display().to_string(),
            allocated_bytes: 1,
            item: ItemId::at(&secret).unwrap(),
        };
        home.append("r1", "t.files", event);
    }
    assert!(home.statuses().iter().all(|s| matches!(s, ItemStatus::Blocked(_))));
    for done in [home.preview(&whole("r1")).unwrap(), home.undo(&whole("r1")).unwrap()] {
        assert!(done.iter().all(|item| matches!(item.outcome, UndoOutcome::Refused(_))));
    }
    assert!(secret.exists() && !home.path("cache/stolen").exists());
}

/// Undust was stopped after the move and before its record. The history finds the
/// item without writing anything, and the id it shows also works.
#[test]
fn an_interrupted_move_is_listed_and_can_be_selected() {
    let home = Home::new();
    let item = |name: &str| {
        fs::write(home.trashed(name), name).unwrap();
        ItemId::at(&home.trashed(name)).unwrap()
    };
    if item("probe").created_unix_ms.is_none() {
        return; // this file system cannot tell items apart
    }
    let intend = |name: &str| {
        let original_path = home.path("cache").join(name).display().to_string();
        let item = item(name);
        home.append("r1", "t.files", Event::TrashIntent { original_path, allocated_bytes: 7, item })
    };
    let (a, _b) = (intend("a"), intend("b"));
    let command = vec!["brew".into()];
    let (program, version) = ("/brew".into(), "1".into());
    home.append("r1", "t.command", Event::CommandIntent { command, program, version });

    let session = home.sessions().remove(0);
    assert_eq!(
        (session.items[0].id.as_str(), &session.items[0].status),
        (&*a, &ItemStatus::InTrash)
    );
    assert_eq!(session.restorable_items, 2);
    assert!(session.commands[0].error.as_ref().unwrap().contains("interrupted"));
    assert_eq!(home.history().entries().len(), 3);

    let target = items("r1", &[&a]);
    assert_eq!(outcomes(&home.preview(&target).unwrap()), [&UndoOutcome::Ready]);
    assert_eq!(outcomes(&home.undo(&target).unwrap()), [&UndoOutcome::Restored]);
    assert_eq!(home.statuses(), [ItemStatus::Restored, ItemStatus::InTrash]);
    assert!(home.path("cache/a").exists() && !home.path("cache/b").exists());
}
