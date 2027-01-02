//! The Uninstaller screen's view of [`undust_core::uninstall`].

use std::path::{Path, PathBuf};

use undust_core::{
    Catalog, InUseProbe, Journal, JournalError, PathGuard, SystemProbe, SystemSignatures,
    UninstallError, Uninstaller, full_disk_access, system_trash,
    uninstall::{
        App, AppList, AppRegistry, Blocked, Confidence, Gap, Leftover, Places, Selection, Size,
        SystemRegistry, UninstallPlan, UninstallReport, app_size,
    },
};

#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum AppRemovalError {
    /// Another cleanup or undo runs right now. Trying again later helps.
    #[error("{0}")]
    Busy(String),
    /// Undust will not do this now, e.g. because the app is running.
    #[error("{0}")]
    Refused(String),
    /// The app is gone, or the home folder or the journal cannot be used.
    #[error("{0}")]
    Unavailable(String),
}

impl From<UninstallError> for AppRemovalError {
    fn from(error: UninstallError) -> Self {
        let text = error.to_string();
        match error {
            UninstallError::Journal(JournalError::Busy) => Self::Busy(text),
            UninstallError::Refused(_)
            | UninstallError::NotALeftover(_)
            | UninstallError::Kept { .. }
            | UninstallError::NothingSelected => Self::Refused(text),
            UninstallError::Journal(_)
            | UninstallError::NoSuchApp(_)
            | UninstallError::Ambiguous { .. }
            | UninstallError::Scan(_) => Self::Unavailable(text),
        }
    }
}

/// Mirrors [`Confidence`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum MatchConfidence {
    Exact,
    Related,
    NameOnly,
}

impl From<Confidence> for MatchConfidence {
    fn from(confidence: Confidence) -> Self {
        match confidence {
            Confidence::Exact => Self::Exact,
            Confidence::Related => Self::Related,
            Confidence::NameOnly => Self::NameOnly,
        }
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct InstalledApp {
    pub path: String,
    pub name: String,
    pub bundle_id: Option<String>,
    pub version: Option<String>,
    /// Only when Apple vouches for it.
    pub team_id: Option<String>,
    /// Why Undust cannot uninstall it.
    pub blocked: Option<String>,
    pub made_by_apple: bool,
}

impl From<&App> for InstalledApp {
    fn from(app: &App) -> Self {
        Self {
            path: text(&app.path),
            name: app.name.clone(),
            bundle_id: app.bundle_id.clone(),
            version: app.version.clone(),
            team_id: app.team_id.clone(),
            blocked: app.blocked.as_ref().map(ToString::to_string),
            made_by_apple: app.blocked == Some(Blocked::Apple),
        }
    }
}

#[derive(Clone, Copy, Debug, uniffi::Record)]
pub struct AppSize {
    /// Returns once the Trash is emptied.
    pub reclaimable_bytes: u64,
    /// `false` if parts could not be read, so the real size is larger.
    pub complete: bool,
}

impl From<Size> for AppSize {
    fn from(size: Size) -> Self {
        Self { reclaimable_bytes: size.reclaimable_bytes, complete: size.complete }
    }
}

/// A place that could not be looked into. Show it; never treat it as empty.
#[derive(Clone, Debug, uniffi::Record)]
pub struct UnreadablePlace {
    pub path: String,
    pub problem: String,
}

impl From<Gap> for UnreadablePlace {
    fn from(gap: Gap) -> Self {
        Self { path: text(&gap.path), problem: gap.problem }
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct InstalledApps {
    /// By name.
    pub apps: Vec<InstalledApp>,
    pub unreadable: Vec<UnreadablePlace>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct AppLeftover {
    pub path: String,
    /// E.g. "Application Support". Items with the same one are next to each other.
    pub location: String,
    pub confidence: MatchConfidence,
    pub reason: String,
    /// Other apps that may use it too.
    pub shared_with: Vec<String>,
    /// Why it has to stay. Must not be selectable then.
    pub blocked: Option<String>,
    /// Whether the app ticks it before the user does: the core's `recommended`. The app is
    /// not shipped; it still sends every ticked path itself, so nothing moves unconfirmed.
    pub preselected: bool,
    pub size: AppSize,
}

impl From<Leftover> for AppLeftover {
    fn from(item: Leftover) -> Self {
        Self {
            path: text(&item.path),
            location: item.location.label().into(),
            confidence: item.confidence.into(),
            reason: item.reason,
            shared_with: item.shared_with,
            blocked: item.blocked,
            preselected: item.recommended,
            size: item.size.into(),
        }
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct AppLeftovers {
    pub app: InstalledApp,
    pub app_size: AppSize,
    pub items: Vec<AppLeftover>,
    pub unreadable: Vec<UnreadablePlace>,
}

/// Files of an app that is gone.
#[derive(Clone, Debug, uniffi::Record)]
pub struct OrphanGroup {
    pub bundle_id: String,
    /// Never preselected.
    pub items: Vec<AppLeftover>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct OrphanList {
    /// The largest first.
    pub groups: Vec<OrphanGroup>,
    pub unreadable: Vec<UnreadablePlace>,
}

/// What would move to the Trash.
#[derive(Clone, Debug, uniffi::Record)]
pub struct RemovalPreview {
    /// The app first.
    pub paths: Vec<String>,
    pub size: AppSize,
    /// Why Undust would refuse this now, e.g. because the app is running.
    pub refusal: Option<String>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct KeptItem {
    pub path: String,
    pub reason: String,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct RemovalResult {
    /// For `restore_session`, which puts everything back.
    pub session_id: String,
    pub moved_paths: Vec<String>,
    pub moved_bytes: u64,
    /// Planned, but still in its place.
    pub kept: Vec<KeptItem>,
    /// Why Undust stopped early.
    pub stopped: Option<String>,
}

/// Lists all apps with their signatures but without sizes. Reads only.
#[uniffi::export]
pub fn installed_apps(home: String) -> Result<InstalledApps, AppRemovalError> {
    let AppList { apps, gaps } = System::new(&home)?.with(|_, all| Ok(all.clone()))?;
    Ok(InstalledApps {
        apps: apps.iter().map(InstalledApp::from).collect(),
        unreadable: gaps.into_iter().map(Into::into).collect(),
    })
}

/// Measures one app. Reads only.
#[uniffi::export]
pub fn installed_app_size(path: String) -> AppSize {
    app_size(Path::new(&path)).into()
}

/// Everything that belongs, or may belong, to an app. Reads only.
#[uniffi::export]
pub fn app_leftovers(home: String, app_path: String) -> Result<AppLeftovers, AppRemovalError> {
    System::new(&home)?.leftovers(&app_path)
}

/// Files of apps that are no longer installed. Reads only.
#[uniffi::export]
pub fn orphaned_leftovers(home: String) -> Result<OrphanList, AppRemovalError> {
    System::new(&home)?.orphans()
}

/// The dry run of [`uninstall_app`] with the same arguments. Changes nothing.
#[uniffi::export]
pub fn preview_uninstall(
    home: String,
    app_path: String,
    leftover_paths: Vec<String>,
) -> Result<RemovalPreview, AppRemovalError> {
    System::new(&home)?.preview(Some(&app_path), &leftover_paths)
}

/// Moves an app and exactly these leftovers to the Trash. Looks for everything
/// again first and refuses a path that is not a leftover of the app.
#[uniffi::export]
pub fn uninstall_app(
    home: String,
    app_path: String,
    leftover_paths: Vec<String>,
) -> Result<RemovalResult, AppRemovalError> {
    System::new(&home)?.remove(Some(&app_path), &leftover_paths)
}

/// The dry run of [`remove_orphans`]. Changes nothing.
#[uniffi::export]
pub fn preview_orphan_removal(
    home: String,
    paths: Vec<String>,
) -> Result<RemovalPreview, AppRemovalError> {
    System::new(&home)?.preview(None, &paths)
}

/// Like [`uninstall_app`], for files that [`orphaned_leftovers`] lists.
#[uniffi::export]
pub fn remove_orphans(home: String, paths: Vec<String>) -> Result<RemovalResult, AppRemovalError> {
    System::new(&home)?.remove(None, &paths)
}

fn text(path: &Path) -> String {
    path.display().to_string()
}

/// What the functions above need. Tests bring their own probe and places.
struct System<'a> {
    guard: PathGuard,
    places: Places,
    catalog: Catalog,
    probe: &'a dyn InUseProbe,
    registry: &'a dyn AppRegistry,
}

impl System<'static> {
    fn new(home: &str) -> Result<Self, AppRemovalError> {
        let unavailable = |why: String| AppRemovalError::Unavailable(why);
        let guard = crate::guard(Path::new(home)).map_err(|e| unavailable(e.to_string()))?;
        Ok(Self {
            places: Places::new(guard.home()),
            guard,
            catalog: Catalog::embedded().map_err(|e| unavailable(e.to_string()))?,
            probe: &SystemProbe,
            registry: &SystemRegistry,
        })
    }
}

impl System<'_> {
    fn with<T>(
        &self,
        work: impl FnOnce(&Uninstaller, &AppList) -> Result<T, UninstallError>,
    ) -> Result<T, AppRemovalError> {
        let uninstaller = Uninstaller {
            places: &self.places,
            catalog: &self.catalog,
            guard: &self.guard,
            probe: self.probe,
            trash: &*system_trash(self.guard.home()),
            signatures: &SystemSignatures,
            registry: self.registry,
            full_disk_access: full_disk_access(self.guard.home()),
        };
        let apps = uninstaller.apps();
        Ok(work(&uninstaller, &apps)?)
    }

    fn leftovers(&self, app: &str) -> Result<AppLeftovers, AppRemovalError> {
        let found = self.with(|u, all| u.leftovers(all, all.find(app)?))?;
        Ok(AppLeftovers {
            app: (&found.app).into(),
            app_size: found.app_size.into(),
            items: found.items.into_iter().map(Into::into).collect(),
            unreadable: found.gaps.into_iter().map(Into::into).collect(),
        })
    }

    fn orphans(&self) -> Result<OrphanList, AppRemovalError> {
        let found = self.with(|u, all| u.orphans(all))?;
        Ok(OrphanList {
            groups: found
                .orphans
                .into_iter()
                .map(|orphan| OrphanGroup {
                    bundle_id: orphan.bundle_id,
                    items: orphan.items.into_iter().map(Into::into).collect(),
                })
                .collect(),
            unreadable: found.gaps.into_iter().map(Into::into).collect(),
        })
    }

    fn plan<T>(
        &self,
        app: Option<&str>,
        paths: &[String],
        then: impl FnOnce(&Uninstaller, UninstallPlan) -> Result<T, UninstallError>,
    ) -> Result<T, AppRemovalError> {
        let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
        self.with(|u, all| {
            let plan = match app {
                Some(app) => u.plan(all, all.find(app)?, &Selection { paths })?,
                None => u.plan_orphans(all, &paths)?,
            };
            then(u, plan)
        })
    }

    fn preview(
        &self,
        app: Option<&str>,
        paths: &[String],
    ) -> Result<RemovalPreview, AppRemovalError> {
        let plan = self.plan(app, paths, |_, plan| Ok(plan))?;
        Ok(RemovalPreview {
            paths: plan.moves().iter().map(|item| item.path().to_string()).collect(),
            size: AppSize {
                reclaimable_bytes: plan.moves().iter().map(|i| i.size.reclaimable_bytes).sum(),
                complete: plan.moves().iter().all(|item| item.size.complete),
            },
            refusal: plan.refusal.map(|refusal| refusal.to_string()),
        })
    }

    fn remove(
        &self,
        app: Option<&str>,
        paths: &[String],
    ) -> Result<RemovalResult, AppRemovalError> {
        let report: UninstallReport =
            self.plan(app, paths, |u, plan| u.run(&plan, &mut Journal::open(self.guard.home())?))?;
        Ok(RemovalResult {
            session_id: report.run_id,
            moved_bytes: report.moved.iter().map(|item| item.reclaimable_bytes).sum(),
            moved_paths: report.moved.into_iter().map(|item| item.original_path).collect(),
            kept: report
                .skipped
                .into_iter()
                .map(|item| KeptItem { path: item.path, reason: item.reason.to_string() })
                .collect(),
            stopped: report.stopped,
        })
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use std::{fs, io};

    use undust_core::OpenPath;

    use super::*;

    #[derive(Default)]
    struct Machine {
        programs: Vec<PathBuf>,
    }

    impl InUseProbe for Machine {
        fn running_processes(&self) -> io::Result<Vec<String>> {
            Ok(Vec::new())
        }

        fn open_paths(&self) -> io::Result<Vec<OpenPath>> {
            Ok(Vec::new())
        }

        fn running_programs(&self) -> io::Result<Vec<PathBuf>> {
            Ok(self.programs.clone())
        }
    }

    impl AppRegistry for Machine {
        fn find(&self, _bundle_id: &str) -> Vec<PathBuf> {
            Vec::new()
        }
    }

    struct Home {
        tmp: tempfile::TempDir,
        machine: Machine,
    }

    impl Home {
        fn new() -> Self {
            let home = Self { tmp: tempfile::tempdir().unwrap(), machine: Machine::default() };
            home.write(
                "Applications/Example.app/Contents/Info.plist",
                "<plist version=\"1.0\"><dict><key>CFBundleIdentifier</key>\
                 <string>com.example.app</string></dict></plist>",
            );
            for file in [
                "Library/Caches/com.example.app/x",
                "Library/Application Support/Example/x",
                "Library/Caches/com.gone.app/x",
            ] {
                home.write(file, file);
            }
            home
        }

        fn write(&self, file: &str, text: &str) {
            let path = self.tmp.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        /// As the engine writes it.
        fn path(&self, file: &str) -> String {
            text(&self.tmp.path().canonicalize().unwrap().join(file))
        }

        /// Without the apps of the Mac that runs the tests.
        fn system(&self) -> System<'_> {
            let mut system = System::new(&text(self.tmp.path())).unwrap();
            system.places.applications.remove(0);
            System { probe: &self.machine, registry: &self.machine, ..system }
        }
    }

    #[test]
    fn an_app_is_listed_previewed_and_removed() {
        let mut home = Home::new();
        let app = home.path("Applications/Example.app");
        let list = installed_apps(text(home.tmp.path())).unwrap();
        let example = list.apps.iter().find(|a| a.path == app).unwrap();
        assert_eq!((example.name.as_str(), example.blocked.as_deref()), ("Example", None));
        assert!(installed_app_size(app.clone()).reclaimable_bytes > 0);

        let found = home.system().leftovers(&app).unwrap();
        let shown: Vec<_> = found
            .items
            .iter()
            .map(|i| (i.location.as_str(), i.confidence, i.preselected))
            .collect();
        assert_eq!(
            shown,
            [
                ("Application Support", MatchConfidence::NameOnly, false),
                ("Caches", MatchConfidence::Exact, true),
            ]
        );

        let cache = home.path("Library/Caches/com.example.app");
        let paths = [cache.clone()];
        let preview = home.system().preview(Some(&app), &paths).unwrap();
        assert_eq!((preview.paths, preview.refusal), (vec![app.clone(), cache.clone()], None));
        let foreign = [home.path("Library/Caches/com.gone.app")];
        let error = home.system().remove(Some(&app), &foreign).unwrap_err();
        assert!(matches!(error, AppRemovalError::Refused(_)), "{error}");

        home.machine.programs = vec![Path::new(&app).join("Contents/MacOS/Example")];
        let refusal = home.system().preview(Some(&app), &paths).unwrap().refusal.unwrap();
        assert!(refusal.contains("running"), "{refusal}");
        let error = home.system().remove(Some(&app), &paths).unwrap_err();
        assert!(matches!(error, AppRemovalError::Refused(_)), "{error}");
        assert!(Path::new(&app).exists() && Path::new(&cache).exists());

        // The real Trash of the Mac that runs the tests is left alone.
        if cfg!(target_os = "macos") {
            return;
        }
        home.machine.programs.clear();
        let result = home.system().remove(Some(&app), &paths).unwrap();
        assert_eq!(result.moved_paths, [app.clone(), cache.clone()]);
        assert!(result.kept.is_empty() && result.stopped.is_none());
        assert!(!Path::new(&app).exists());

        let home_path = text(home.tmp.path());
        let history = crate::history::history_sessions(home_path.clone()).unwrap();
        assert_eq!(history.sessions[0].apps, ["Uninstall of com.example.app"]);
        let back = crate::history::restore_session(home_path, result.session_id).unwrap();
        assert!(back.iter().all(|item| item.is_back));
        assert!(Path::new(&app).exists() && Path::new(&cache).exists());
    }

    #[test]
    fn orphans_are_listed_and_only_those_can_be_removed() {
        let home = Home::new();
        let groups = home.system().orphans().unwrap().groups;
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].bundle_id, "com.gone.app");
        assert!(!groups[0].items[0].preselected);

        let gone = groups[0].items[0].path.clone();
        let preview = home.system().preview(None, std::slice::from_ref(&gone)).unwrap();
        assert_eq!(preview.paths, [gone]);
        for wrong in [vec![], vec![home.path("Library/Caches/com.example.app")]] {
            let error = home.system().remove(None, &wrong).unwrap_err();
            assert!(matches!(error, AppRemovalError::Refused(_)), "{error}");
        }
        assert!(matches!(
            orphaned_leftovers("/nonexistent".into()),
            Err(AppRemovalError::Unavailable(_))
        ));
    }
}
