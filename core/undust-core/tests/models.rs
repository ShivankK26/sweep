//! AI models: finding them one by one and removing the ones the user picked, in fake
//! home folders and with a fake Ollama.
#![allow(clippy::disallowed_methods)]

use std::{
    cell::RefCell,
    collections::BTreeMap,
    fs, io,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime},
};

use undust_core::{
    Catalog, CleanReport, Cleaner, Commands, FolderTrash, FullDiskAccess, InUseProbe, Journal,
    ModelError, ModelLibrary, OpenPath, PathGuard, RemovalPlan, ScanOptions, Selection, SkipReason,
    SmartScan, Tier, Tools, UndoTarget,
    models::{Model, ModelKind, ModelStore, Removal},
    undo,
};

#[derive(Default)]
struct Machine {
    running: RefCell<Vec<String>>,
    open: RefCell<Vec<PathBuf>>,
}

impl InUseProbe for Machine {
    fn running_processes(&self) -> io::Result<Vec<String>> {
        Ok(self.running.borrow().clone())
    }

    fn open_paths(&self) -> io::Result<Vec<OpenPath>> {
        let open = self.open.borrow();
        Ok(open.iter().map(|path| OpenPath { process: "x".into(), path: path.clone() }).collect())
    }
}

const LM: &str = ".lmstudio/models/org/Tiny-GGUF";
const HUB: &str = ".cache/huggingface/hub";
const MODELS: &str = ".ollama/models";
const HOST: &str = "registry.ollama.ai/library";
/// Larger than a block of any file system.
const SIZE: usize = 200_000;

/// A checksum made of one digit.
fn sum(digit: char) -> String {
    digit.to_string().repeat(64)
}

struct Home {
    tmp: tempfile::TempDir,
    guard: PathGuard,
    trash: FolderTrash,
    tools: Tools,
    machine: Machine,
    catalog: Catalog,
}

impl Home {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        for dir in ["home", "bin", "outside"] {
            fs::create_dir(tmp.path().join(dir)).unwrap();
        }
        let guard = PathGuard::for_home(&tmp.path().join("home")).unwrap();
        let bin = tmp.path().canonicalize().unwrap().join("bin");
        Self {
            trash: FolderTrash::new(guard.home()),
            tools: Tools::in_dirs(guard.home(), [bin]),
            machine: Machine::default(),
            catalog: Catalog::embedded().unwrap(),
            guard,
            tmp,
        }
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.guard.home().join(relative)
    }

    fn write(&self, file: &str, contents: impl AsRef<[u8]>) {
        let path = self.path(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, contents).unwrap();
        fs::File::open(path).unwrap().sync_all().unwrap();
    }

    fn link(&self, target: &str, link: &str) {
        fs::create_dir_all(self.path(link).parent().unwrap()).unwrap();
        symlink(target, self.path(link)).unwrap();
    }

    fn blob(&self, digit: char, size: usize) {
        self.write(&format!("{MODELS}/blobs/sha256-{}", sum(digit)), vec![digit as u8; size]);
    }

    /// Writes the list of a model that has these files.
    fn ollama_model(&self, list: &str, digits: &str) {
        let mut layers = digits.chars().map(|digit| {
            format!(r#"{{"mediaType": "x", "digest": "sha256:{}", "size": 1}}"#, sum(digit))
        });
        let config = layers.next().unwrap();
        let layers: Vec<_> = layers.collect();
        let text = format!(
            r#"{{"schemaVersion": 2, "config": {config}, "layers": [{}]}}"#,
            layers.join(", ")
        );
        self.write(&format!("{MODELS}/{list}"), text);
    }

    /// Two models that share a file, and an `ollama` that knows them.
    fn with_ollama() -> Self {
        let home = Self::new();
        for (digit, size) in [('1', 1), ('2', 2 * SIZE), ('3', 1), ('4', SIZE), ('5', SIZE)] {
            home.blob(digit, size);
        }
        home.ollama_model(&format!("manifests/{HOST}/big/latest"), "125");
        home.ollama_model(&format!("manifests/{HOST}/small/1b"), "345");
        home.write(".ollama/id_ed25519", "secret");
        home.ollama("");
        home
    }

    /// Installs a fake `ollama`. Earlier branches win.
    fn ollama(&self, branches: &str) {
        let blob = |digit| format!("$HOME/{MODELS}/blobs/sha256-{}", sum(digit));
        let script = format!(
            r##"#!/bin/sh
echo "$*" >> '{log}'
case "$*" in
{branches}
  --version) echo "ollama version is 0.40.26" ;;
  ps) echo "NAME ID SIZE" ;;
  "show --modelfile big:latest") printf '# FROM big:latest\n\nFROM %s\nTEMPLATE x\n' "{two}" ;;
  "show --modelfile small:1b") printf 'FROM %s\n' "{four}" ;;
  "rm big:latest") rm "$HOME/{MODELS}/manifests/{HOST}/big/latest" "{one}" "{two}" ;;
  "rm small:1b") rm "$HOME/{MODELS}/manifests/{HOST}/small/1b" "{three}" "{four}" ;;
  *) echo "unknown: $*" >&2; exit 64 ;;
esac
"##,
            log = self.tmp.path().join("calls").display(),
            one = blob('1'),
            two = blob('2'),
            three = blob('3'),
            four = blob('4'),
        );
        // Written by another program: a file this one had open for writing could not be
        // started while another test starts something.
        let written = Command::new("sh")
            .args(["-c", r#"rm -f "$2"; printf %s "$1" > "$2" && chmod 755 "$2""#, "sh", &script])
            .arg(self.tmp.path().join("bin/ollama"))
            .status();
        assert!(written.unwrap().success());
    }

    fn calls(&self) -> Vec<String> {
        let log = fs::read_to_string(self.tmp.path().join("calls")).unwrap_or_default();
        log.lines().map(String::from).collect()
    }

    fn options(&self) -> ScanOptions {
        let mut options = ScanOptions::new(self.guard.home());
        options.tools = self.tools.clone();
        options.full_disk_access = FullDiskAccess::Granted;
        options
    }

    fn library(&self) -> ModelLibrary {
        ModelLibrary::scan(&self.catalog, &self.options(), &self.machine).unwrap()
    }

    fn cleaner(&self) -> Cleaner<'_> {
        Cleaner {
            catalog: &self.catalog,
            guard: &self.guard,
            probe: &self.machine,
            trash: &self.trash,
            tools: &self.tools,
        }
    }

    fn plan(&self, library: &ModelLibrary, ids: &[&str]) -> RemovalPlan {
        let ids: Vec<String> = ids.iter().map(|id| id.to_string()).collect();
        self.cleaner().plan_models(library, &ids).unwrap()
    }

    fn remove(&self, plan: &RemovalPlan) -> CleanReport {
        let mut journal = Journal::open(self.guard.home()).unwrap();
        self.cleaner().remove_models(plan, &mut journal, Commands::Allowed).unwrap()
    }

    fn undo(&self, report: &CleanReport) {
        let mut journal = Journal::open(self.guard.home()).unwrap();
        let target = UndoTarget::Id(report.run_id.clone());
        let done = undo(&self.guard, &self.trash, &mut journal, &target).unwrap();
        assert!(done.iter().all(|item| item.outcome.is_back()), "{done:?}");
    }

    /// Every file and link in the home folder, except Undust's own and the Trash.
    fn snapshot(&self) -> BTreeMap<PathBuf, u64> {
        let mut found = BTreeMap::new();
        let mut stack = vec![self.guard.home().to_path_buf()];
        while let Some(dir) = stack.pop() {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                let meta = path.symlink_metadata().unwrap();
                if path.ends_with("Undust") || path.ends_with("share/Trash") {
                } else if meta.is_dir() {
                    stack.push(path);
                } else {
                    found.insert(path, meta.len());
                }
            }
        }
        found
    }
}

fn store<'a>(library: &'a ModelLibrary, app: &str) -> &'a ModelStore {
    library.stores.iter().find(|store| store.app == app).unwrap()
}

fn model<'a>(library: &'a ModelLibrary, id: &str) -> &'a Model {
    let found = library.models().find(|(_, model)| model.id == id);
    found.unwrap_or_else(|| panic!("no {id} in {library:?}")).1
}

#[test]
fn nothing_installed_is_not_an_error() {
    let library = Home::new().library();
    let apps: Vec<_> = library.stores.iter().map(|s| (s.app.as_str(), s.removal)).collect();
    let expected = [
        ("Hugging Face", Removal::Trash),
        ("LM Studio", Removal::Trash),
        ("Ollama", Removal::Command),
    ];
    assert_eq!(apps, expected);
    assert!(library.stores.iter().all(|s| !s.found && s.models.is_empty()));

    let home = Home::new();
    fs::create_dir(home.path(".lmstudio")).unwrap();
    home.ollama("");
    let library = home.library();
    let found: Vec<_> = library.stores.iter().map(|store| store.found).collect();
    assert_eq!(found, [false, true, true]);
    assert_eq!(home.calls(), [""; 0], "looking must not start anything");
}

#[test]
fn each_folder_is_one_model() {
    let home = Home::new();
    home.write(&format!("{LM}/tiny-q4.gguf"), vec![1; SIZE]);
    home.write(&format!("{LM}/README.md"), "x");
    home.write(".cache/lm-studio/models/org/Tiny-GGUF/old.gguf", vec![1; 2 * SIZE]);
    home.write(&format!("{HUB}/models--org--Small/blobs/ab"), vec![1; SIZE]);
    home.link("../../blobs/ab", &format!("{HUB}/models--org--Small/snapshots/1/model.bin"));
    home.write(&format!("{HUB}/datasets--org--words/blobs/cd"), "x");
    home.write(".cache/huggingface/token", "secret");

    // The weights were read a day after the download, the notes just now.
    let day = Duration::from_secs(24 * 60 * 60);
    let now = SystemTime::now();
    for (file, opened) in [("tiny-q4.gguf", now - day), ("README.md", now)] {
        let times = fs::FileTimes::new().set_modified(now - 2 * day).set_accessed(opened);
        let file = fs::File::open(home.path(LM).join(file)).unwrap();
        file.set_times(times).unwrap();
    }
    let never = fs::FileTimes::new().set_modified(now).set_accessed(now - day);
    let file = fs::File::open(home.path(&format!("{HUB}/models--org--Small/blobs/ab"))).unwrap();
    file.set_times(never).unwrap();

    let library = home.library();
    let names: Vec<_> =
        library.models().map(|(_, m)| (m.id.as_str(), m.name.as_str(), m.kind)).collect();
    let expected = [
        ("hugging-face:org/Small", "org/Small", ModelKind::Model),
        ("hugging-face:datasets/org/words", "org/words", ModelKind::Dataset),
        // By path, so the older place comes first.
        ("lm-studio:org/Tiny-GGUF", "org/Tiny-GGUF", ModelKind::Model),
        ("lm-studio:org/Tiny-GGUF#2", "org/Tiny-GGUF", ModelKind::Model),
    ];
    assert_eq!(names, expected);
    let tiny = model(&library, "lm-studio:org/Tiny-GGUF#2");
    assert_eq!(tiny.path, home.path(LM).display().to_string());
    assert!(tiny.allocated_bytes >= SIZE as u64 && tiny.complete && !tiny.upper_bound);
    assert_eq!(tiny.kept_because, None);
    let ms =
        |time: SystemTime| time.duration_since(SystemTime::UNIX_EPOCH).unwrap().as_millis() as u64;
    assert_eq!(tiny.last_opened_unix_ms, Some(ms(now - day)));
    assert_eq!(tiny.changed_unix_ms, Some(ms(now - 2 * day)));
    let small = model(&library, "hugging-face:org/Small");
    assert_eq!((small.last_opened_unix_ms, small.changed_unix_ms), (None, Some(ms(now))));
}

#[test]
fn a_folder_goes_to_the_trash_and_comes_back() {
    let home = Home::new();
    home.write(&format!("{LM}/tiny-q4.gguf"), vec![1; SIZE]);
    home.write(".lmstudio/models/org/Other/x.gguf", vec![1; SIZE]);
    home.write(".lmstudio/conversations/1.json", "private");
    let before = home.snapshot();
    let library = home.library();

    let plan = home.plan(&library, &["lm-studio:org/Tiny-GGUF"]);
    assert_eq!((plan.moves().len(), plan.commands().len(), plan.skipped.len()), (1, 0, 0));
    assert_eq!(home.snapshot(), before, "a plan changes nothing");
    let report = home.remove(&plan);
    assert!(report.is_ok() && report.moved[0].tier == Tier::Personal);
    assert_eq!(report.moved[0].rule_id, "lm_studio.models");
    let mut expected = before.clone();
    expected.remove(&home.path(LM).join("tiny-q4.gguf"));
    assert_eq!(home.snapshot(), expected);
    home.undo(&report);
    assert_eq!(home.snapshot(), before);
}

#[test]
fn only_known_models_can_be_picked() {
    let home = Home::with_ollama();
    home.write(&format!("{LM}/tiny-q4.gguf"), vec![1; SIZE]);
    let before = home.snapshot();
    let library = home.library();
    let path = home.path(".ollama/id_ed25519").display().to_string();
    for wrong in ["", "/etc/hosts", path.as_str(), "ollama:-f", "ollama:big", "lm-studio:org"] {
        let ids = ["lm-studio:org/Tiny-GGUF".to_string(), wrong.to_string()];
        let error = home.cleaner().plan_models(&library, &ids).unwrap_err();
        assert!(matches!(error, ModelError::NoSuchModel(id) if id == wrong));
    }
    let nothing = home.cleaner().plan_models(&library, &[]);
    assert!(matches!(nothing, Err(ModelError::NothingSelected)));
    assert_eq!(home.snapshot(), before);
    assert_eq!(home.calls(), [""; 0]);
}

#[test]
fn a_cleanup_never_takes_a_model() {
    let home = Home::with_ollama();
    home.write(&format!("{LM}/tiny-q4.gguf"), vec![1; SIZE]);
    let scan = SmartScan::run(&home.catalog, &home.options(), &home.machine).unwrap();
    let all = Selection { tiers: Tier::ALL.to_vec(), rules: None };
    let plan = home.cleaner().plan(scan.report(), &all);
    assert_eq!((plan.moves().len(), plan.commands().len()), (0, 0));
}

#[test]
fn a_model_in_use_or_changed_stays() {
    let home = Home::new();
    let weights = home.path(LM).join("tiny-q4.gguf");
    home.write(&format!("{LM}/tiny-q4.gguf"), vec![1; SIZE]);
    let library = home.library();
    let id = ["lm-studio:org/Tiny-GGUF"];

    home.machine.running.replace(vec!["LM Studio".into()]);
    let blocked = home.plan(&library, &id);
    assert!(blocked.is_empty() && matches!(blocked.skipped[0].reason, SkipReason::InUse(_)));
    home.machine.running.take();
    home.machine.open.replace(vec![weights.clone()]);
    assert!(home.plan(&library, &id).is_empty());
    home.machine.open.take();

    // Since the plan, somebody started to use it, or added something.
    let plan = home.plan(&library, &id);
    home.machine.open.replace(vec![weights.clone()]);
    let report = home.remove(&plan);
    assert!(matches!(report.skipped[0].reason, SkipReason::InUse(_)));
    home.machine.open.take();
    home.write(&format!("{LM}/notes.txt"), "mine");
    let report = home.remove(&plan);
    assert_eq!(report.skipped[0].reason, SkipReason::Changed);
    assert!(report.moved.is_empty() && weights.exists());
}

#[test]
fn a_link_does_not_lead_outside() {
    let home = Home::new();
    let outside = home.tmp.path().join("outside");
    fs::create_dir_all(outside.join("org/Tiny")).unwrap();
    fs::write(outside.join("org/Tiny/x.gguf"), "x").unwrap();
    fs::create_dir_all(home.path(".lmstudio/models/mine")).unwrap();
    symlink(outside.join("org"), home.path(".lmstudio/models/org")).unwrap();
    symlink(outside.join("org/Tiny"), home.path(".lmstudio/models/mine/Linked")).unwrap();
    let library = home.library();
    let store = store(&library, "LM Studio");
    assert!(store.models.is_empty(), "{store:?}");
    assert_eq!(store.not_looked_at.len(), 2);

    // A folder on the way is swapped for a link between the plan and the move.
    home.write(".cache/lm-studio/models/org/Tiny/x.gguf", "x");
    let library = home.library();
    let plan = home.plan(&library, &["lm-studio:org/Tiny"]);
    fs::rename(home.path(".cache/lm-studio/models/org"), home.path("elsewhere")).unwrap();
    symlink(outside.join("org"), home.path(".cache/lm-studio/models/org")).unwrap();
    let report = home.remove(&plan);
    assert!(matches!(report.skipped[0].reason, SkipReason::Guard(_)), "{report:?}");
    assert!(outside.join("org/Tiny/x.gguf").exists());
}

/// Two downloads that share a file, one that has its own, and one unused file.
fn home_with_shared_files() -> Home {
    let home = Home::new();
    let file = |digit| format!("blobs/{digit}{digit}/{}", sum(digit));
    for digit in ['a', 'b', 'c'] {
        home.write(&format!("{HUB}/{}", file(digit)), vec![1; SIZE]);
        home.write(&format!("{HUB}/{}.refs", file(digit)), "hint");
    }
    home.write(&format!("{HUB}/blobs/.marker"), "");
    for (download, digit) in
        [("models--org--A", 'a'), ("models--org--A", 'b'), ("models--org--B", 'b')]
    {
        home.link(&format!("../../{}", file(digit)), &format!("{HUB}/{download}/blobs/e{digit}"));
        home.link(
            &format!("../../blobs/e{digit}"),
            &format!("{HUB}/{download}/snapshots/1/{digit}"),
        );
    }
    home
}

#[test]
fn shared_files_go_with_the_last_download_that_uses_them() {
    let home = home_with_shared_files();
    let before = home.snapshot();
    let shared = |digit| home.path(&format!("{HUB}/blobs/{digit}{digit}/{}", sum(digit)));
    let library = home.library();
    let (a, b) = (model(&library, "hugging-face:org/A"), model(&library, "hugging-face:org/B"));
    let size = SIZE as u64;
    assert!(a.allocated_bytes >= 2 * size && b.allocated_bytes >= size);
    assert!((size..2 * size).contains(&a.reclaimable_bytes), "{a:?}");
    assert!(b.reclaimable_bytes < size);
    let total = store(&library, "Hugging Face").allocated_bytes;
    assert!((2 * size..3 * size).contains(&total), "each file counts once: {total}");

    let report = home.remove(&home.plan(&library, &["hugging-face:org/A"]));
    assert!(report.is_ok() && report.moved.len() == 2, "{report:?}");
    assert!(!shared('a').exists());
    assert!(shared('b').exists() && shared('c').exists());
    assert!(home.path(&format!("{HUB}/models--org--B/snapshots/1/b")).exists());
    home.undo(&report);
    assert_eq!(home.snapshot(), before);

    // Coming back counts as a change, so it needs another look.
    let library = home.library();
    let both = home.plan(&library, &["hugging-face:org/A", "hugging-face:org/B"]);
    assert_eq!(both.moves().len(), 4);
    // Another download starts to use a file after the plan.
    home.link(&format!("../../blobs/aa/{}", sum('a')), &format!("{HUB}/models--new/blobs/ea"));
    let report = home.remove(&both);
    assert_eq!((report.moved.len(), report.skipped.len()), (3, 1), "{report:?}");
    assert!(shared('a').exists() && !shared('b').exists());
}

#[test]
fn unclear_shared_files_stay() {
    for make_unclear in [
        // A download that lives elsewhere may use any of them.
        |home: &Home| {
            symlink(home.tmp.path().join("outside"), home.path(&format!("{HUB}/models--far")))
                .unwrap()
        },
        // Not how the clients of today name them.
        |home: &Home| {
            home.write(&format!("{HUB}/blobs/new-layout"), "x");
            home.link("../../blobs/new-layout", &format!("{HUB}/models--org--B/blobs/x"));
        },
    ] {
        let home = home_with_shared_files();
        make_unclear(&home);
        let library = home.library();
        let store = store(&library, "Hugging Face");
        assert!(store.not_looked_at.iter().any(|gap| gap.contains("shared")), "{store:?}");
        let plan = home.plan(&library, &["hugging-face:org/A"]);
        assert_eq!(plan.moves().len(), 1);
        assert!(home.remove(&plan).is_ok());
        assert!(home.path(&format!("{HUB}/blobs/aa/{}", sum('a'))).exists());
    }
}

#[test]
fn ollama_lists_are_read_without_starting_it() {
    let home = Home::with_ollama();
    let library = home.library();
    let ollama = store(&library, "Ollama");
    let names: Vec<_> = ollama.models.iter().map(|model| model.id.as_str()).collect();
    assert_eq!(names, ["ollama:big:latest", "ollama:small:1b"]);
    let size = SIZE as u64;
    let big = &ollama.models[0];
    assert!((3 * size..4 * size).contains(&big.allocated_bytes), "{big:?}");
    assert!((2 * size..3 * size).contains(&big.reclaimable_bytes), "one file is shared");
    assert!(big.complete && !big.upper_bound && big.kept_because.is_none());
    assert!((4 * size..5 * size).contains(&ollama.allocated_bytes));
    assert!(ollama.not_looked_at.is_empty());
    assert_eq!(home.calls(), [""; 0]);
}

#[test]
fn newer_ollama_lists_are_understood() {
    let home = Home::with_ollama();
    // The list itself is a file in blobs, and names one list that is here, one that is
    // not, and one written in place.
    let here = sum('6');
    home.ollama_model(&format!("blobs/sha256-{here}"), "12");
    let text = format!(
        r#"{{"mediaType": "application/vnd.ollama.manifest.list.v2+json", "manifests": [
            {{"digest": "sha256:{here}", "runner": "ggml"}},
            {{"digest": "sha256:{}", "runner": "mlx"}},
            {{"config": {{"digest": ""}}, "layers": [{{"digest": "sha256:{}"}}]}}]}}"#,
        sum('9'),
        sum('4'),
    );
    home.write(&format!("{MODELS}/blobs/sha256-{}", sum('7')), text);
    home.link(
        &format!("../../../../blobs/sha256-{}", sum('7')),
        &format!("{MODELS}/manifests-v2/ollama.com/library/new/latest"),
    );
    let library = home.library();
    let new = model(&library, "ollama:new:latest");
    assert!(new.complete && !new.upper_bound, "{new:?}");
    assert!((3 * SIZE as u64..4 * SIZE as u64).contains(&new.allocated_bytes));
    // Everything large in it belongs to others as well.
    assert!(new.reclaimable_bytes < SIZE as u64);
}

#[test]
fn unreadable_ollama_lists_are_shown_and_kept() {
    let home = Home::with_ollama();
    let outside = "/etc/passwd";
    let list = |name: &str| format!("{MODELS}/manifests/{HOST}/{name}/latest");
    home.write(&list("broken"), "{");
    home.write(&list("evil"), r#"{"layers": [{"digest": "sha256:../../../id_ed25519"}]}"#);
    home.link(outside, &list("link"));
    home.ollama_model(&format!("manifests/{HOST}/-f/latest"), "1");
    home.write(&format!("{MODELS}/manifests/.DS_Store"), "x");
    let library = home.library();
    for id in ["ollama:broken:latest", "ollama:evil:latest", "ollama:link:latest"] {
        let model = model(&library, id);
        assert!(!model.complete && model.kept_because.is_some(), "{model:?}");
    }
    assert!(model(&library, "ollama:-f:latest").kept_because.is_some());
    assert!(model(&library, "ollama:big:latest").upper_bound);
    assert_eq!(store(&library, "Ollama").not_looked_at.len(), 3);
    let plan = home.plan(&library, &["ollama:evil:latest", "ollama:-f:latest"]);
    assert!(plan.is_empty() && plan.skipped.len() == 2);
    assert_eq!(home.calls(), [""; 0], "no need to ask");
}

#[test]
fn ollama_removes_its_models_itself() {
    let home = Home::with_ollama();
    // That it runs is no obstacle here: it has to.
    home.machine.running.replace(vec!["ollama".into(), "Ollama".into()]);
    let library = home.library();
    let plan = home.plan(&library, &["ollama:big:latest"]);
    let [command] = plan.commands() else { panic!("{plan:?}") };
    assert_eq!(command.command, ["ollama", "rm", "big:latest"]);
    assert_eq!((command.version.as_str(), command.tier), ("0.40.26", Tier::Personal));
    let json = serde_json::to_value(command).unwrap();
    assert_eq!((&json["undoable"], &json["space_returns"]), (&false.into(), &"immediately".into()));
    let questions = ["--version", "--version", "ps", "show --modelfile big:latest"];
    assert_eq!(home.calls(), questions);

    // Not without a separate yes.
    let mut journal = Journal::open(home.guard.home()).unwrap();
    let report = home.cleaner().remove_models(&plan, &mut journal, Commands::Forbidden).unwrap();
    assert!(matches!(report.skipped[0].reason, SkipReason::CommandNotAllowed(_)));
    drop(journal);
    assert!(!home.calls().iter().any(|call| call.starts_with("rm")));

    let report = home.remove(&plan);
    assert!(report.is_ok(), "{report:?}");
    assert!(report.ran[0].freed_bytes.unwrap() >= 2 * SIZE as u64);
    let library = home.library();
    let left: Vec<_> = library.models().map(|(_, model)| model.name.as_str()).collect();
    assert_eq!(left, ["small:1b"]);
    let journal = Journal::open(home.guard.home()).unwrap();
    assert!(undo::undoable_items(&journal).is_empty(), "nothing can undo it");
    assert_eq!(undo::past_commands(&journal)[0].command, ["ollama", "rm", "big:latest"]);
}

#[test]
fn ollama_is_not_run_when_in_doubt() {
    let elsewhere = format!(
        "\"show --modelfile big:latest\") echo 'FROM /elsewhere/blobs/sha256-{}' ;;",
        sum('2')
    );
    let other = format!(
        "\"show --modelfile big:latest\") echo \"FROM $HOME/{MODELS}/blobs/sha256-{}\" ;;",
        sum('4')
    );
    for (answers, why) in [
        (
            "--version) echo 'Warning: could not connect to a running Ollama instance'; \
          echo 'Warning: client version is 0.40.26' ;;",
            "not running",
        ),
        ("--version) echo 'ollama version is 1.0.0' ;;", "version 1.0.0"),
        ("ps) echo 'NAME ID'; echo 'big:latest a80c 2 GB' ;;", "has it loaded"),
        ("\"show --modelfile big:latest\") echo 'FROM big:latest' ;;", "does not say"),
        ("\"show --modelfile big:latest\") echo 'model not found' >&2; exit 1 ;;", "not found"),
        (elsewhere.as_str(), "not the model that Undust found"),
        (other.as_str(), "not the model that Undust found"),
    ] {
        let home = Home::with_ollama();
        let before = home.snapshot();
        let library = home.library();
        let good = home.plan(&library, &["ollama:big:latest"]);
        home.ollama(answers);
        let plan = home.plan(&library, &["ollama:big:latest"]);
        assert!(plan.is_empty(), "{answers}");
        let reason = plan.skipped[0].reason.to_string();
        assert!(reason.contains(why), "{reason}");
        // The same if it happens after the plan.
        let report = home.remove(&good);
        assert!(report.ran.is_empty() && report.skipped.len() == 1, "{report:?}");
        assert!(!home.calls().iter().any(|call| call.starts_with("rm")), "{answers}");
        assert_eq!(home.snapshot(), before);
    }

    // The same name is another model now.
    let home = Home::with_ollama();
    let library = home.library();
    let plan = home.plan(&library, &["ollama:big:latest"]);
    home.ollama_model(&format!("manifests/{HOST}/big/latest"), "12");
    assert_eq!(home.remove(&plan).skipped[0].reason, SkipReason::Changed);
    // A program reads one of its files.
    let library = home.library();
    let file = home.path(&format!("{MODELS}/blobs/sha256-{}", sum('2')));
    home.machine.open.replace(vec![file]);
    let plan = home.plan(&library, &["ollama:big:latest"]);
    assert!(matches!(plan.skipped[0].reason, SkipReason::InUse(_)));
}

#[test]
fn a_removal_that_did_nothing_is_a_failure() {
    let home = Home::with_ollama();
    let library = home.library();
    let plan = home.plan(&library, &["ollama:big:latest"]);
    home.ollama("\"rm big:latest\") echo deleted ;;");
    let report = home.remove(&plan);
    assert!(!report.is_ok() && report.ran[0].error.as_ref().unwrap().contains("still there"));
    assert_eq!(report.ran[0].freed_bytes, Some(0));
}

#[test]
fn a_tier_4_rule_protects_a_model() {
    let home = Home::new();
    home.write(&format!("{LM}/tiny-q4.gguf"), vec![1; SIZE]);
    let library = home.library();
    let keep = "id: t.keep\napp: {name: Precious}\ncategory: system\ntier: 4\n\
                targets: [{path: ~/.lmstudio/models/org/Tiny-GGUF/tiny-q4.gguf}]\n\
                action: {type: review_only}\nrebuild: {cost: high}\nexplanation: Test\n";
    let lm = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rules/catalog/lm_studio.models.yaml"),
    );
    let sources = [("t.keep.yaml", keep), ("lm_studio.models.yaml", &lm.unwrap())];
    let catalog = Catalog::from_sources(sources).unwrap();
    // Also if the rule came after the scan.
    let cleaner = Cleaner { catalog: &catalog, ..home.cleaner() };
    let plan = cleaner.plan_models(&library, &["lm-studio:org/Tiny-GGUF".into()]).unwrap();
    assert_eq!(plan.skipped[0].reason, SkipReason::NeverTouch("Precious".into()));
    let library = ModelLibrary::scan(&catalog, &home.options(), &home.machine).unwrap();
    assert_eq!(library.models().count(), 0);
    assert!(!library.stores[0].not_looked_at.is_empty());
}
