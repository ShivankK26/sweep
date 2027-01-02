//! Browsers by profile: what comes back by itself, what websites and extensions store, and
//! what has to stay.

use std::collections::{BTreeMap, HashMap};

use super::{
    Accuracy, Draft, Finding, Part, Reporter, Section,
    rules::{NEEDS_ACCESS, of_items},
};
use crate::{
    InUse, ScanReport, Tier,
    browsers::{
        BrowserPlaces, Extension, ProfileAccess, extensions,
        storage::{Store, StoreKind, processes, stores},
    },
    rule::Category,
    scan::Item,
};

/// Parts of names of extensions whose data may be the only key to somebody's money.
const WALLETS: &[&str] =
    &["wallet", "metamask", "phantom", "rabby", "keplr", "ledger", "trezor", "coinbase"];
/// And of those that keep a list of downloads, or scripts that the user wrote.
const COLLECTIONS: &[&str] =
    &["download", "tampermonkey", "violentmonkey", "greasemonkey", "userscript", "stylus"];

pub fn look(reporter: &Reporter, found: &ScanReport, draft: &mut Draft) {
    let places = BrowserPlaces::new(
        reporter.guard.home(),
        reporter.places.applications.clone(),
        reporter.full_disk_access,
    );
    let stores = stores(&places, reporter.profiles);
    // `Default` is what people call "Work".
    let names: HashMap<(&str, &str), &str> = stores
        .iter()
        .filter_map(|store| {
            Some(((store.browser_id, store.folder.as_deref()?), store.profile.as_deref()?))
        })
        .collect();
    caches(reporter, found, &names, draft);

    if reporter.profiles == ProfileAccess::NotAllowed {
        return draft.partly(
            Section::Browsers,
            "Browser profiles were not looked at. Undust reads them only if you allow it, with \
             --read-profiles",
        );
    }
    let running = reporter.probe.running_processes();
    let in_use = |bundle_id: &str| match &running {
        Err(e) => InUse::Unknown { reason: e.to_string() },
        Ok(running) => {
            let own = processes(bundle_id);
            match running.iter().find(|name| own.contains(&name.as_str())) {
                Some(name) => InUse::Yes { evidence: format!("{name} is running") },
                None => InUse::No,
            }
        }
    };
    for store in stores {
        let state = in_use(store.browser_id);
        let finding = finding(&store);
        if let Some(mut finding) = draft.ledger.fill_parts(finding, store.parts) {
            finding.in_use = state;
            may_change(&mut finding);
            draft.findings.push(finding);
        }
    }

    let report = extensions(&places, reporter.profiles);
    for gap in report.coverage.iter().filter(|gap| gap.problem.is_some()) {
        draft.partly(
            Section::Browsers,
            format!("The extensions of {} could not be read completely", gap.what),
        );
    }
    let mut profiles: BTreeMap<(&str, &str), Vec<&Extension>> = BTreeMap::new();
    for extension in &report.extensions {
        let profile = extension.profile.as_deref().unwrap_or_default();
        profiles.entry((&extension.browser, profile)).or_default().push(extension);
    }
    for ((browser, profile), extensions) in profiles {
        let state = in_use(&extensions[0].browser_id);
        for mut finding in of_extensions(browser, profile, &extensions) {
            finding.in_use = state.clone();
            may_change(&mut finding);
            draft.findings.push(finding);
        }
    }
    if places.needs_access() {
        draft.partly(Section::Browsers, NEEDS_ACCESS);
    }
}

/// The caches outside of the profiles, which rules clean, by profile.
fn caches(
    reporter: &Reporter,
    found: &ScanReport,
    names: &HashMap<(&str, &str), &str>,
    draft: &mut Draft,
) {
    for finding in found.findings.iter().filter(|f| f.category == Category::Browsers) {
        let Some(rule) = reporter.catalog.get(&finding.rule_id) else { continue };
        let mut profiles: BTreeMap<String, Vec<&Item>> = BTreeMap::new();
        for item in &finding.items {
            // `.../Default/Cache`. Safari has one cache for all.
            let parent = item.path.as_path().parent().and_then(|parent| parent.file_name());
            let parent = parent.unwrap_or_default().to_string_lossy().into_owned();
            let profile = if parent == "Caches" { String::new() } else { parent };
            profiles.entry(profile).or_default().push(item);
        }
        for (folder, items) in profiles {
            let mut new = of_items(rule, finding, &items);
            let ids = rule.app.bundle_ids.iter();
            let name = ids.filter_map(|id| names.get(&(id.as_str(), folder.as_str()))).next();
            new.title =
                titled("Caches of pages and code", &rule.app.name, name.or(Some(&&*folder)));
            new.id =
                if folder.is_empty() { rule.id.clone() } else { format!("{}:{folder}", rule.id) };
            draft.findings.push(new);
        }
    }
}

/// While the browser runs, the numbers are out of date at once.
fn may_change(finding: &mut Finding) {
    if !finding.in_use.is_clear() && finding.accuracy == Accuracy::Exact {
        finding.accuracy = Accuracy::About;
        finding.estimate = true;
    }
}

fn titled(what: &str, browser: &str, profile: Option<&&str>) -> String {
    match profile.filter(|profile| !profile.is_empty()) {
        Some(profile) => format!("{what}, {browser} ({profile})"),
        None => format!("{what}, {browser}"),
    }
}

fn finding(store: &Store) -> Finding {
    let (id, what, tier, reason) = match store.kind {
        StoreKind::Caches => (
            "caches",
            "Small caches in the profile",
            // The path guard refuses everything in a profile, so nobody cleans this but the
            // browser. For the same reason nobody can measure it for a rule.
            Tier::CheckFirst,
            "Graphics, code and icons that the browser makes again. Only the browser itself \
             empties them, because they are next to your passwords.",
        ),
        StoreKind::ServiceWorkers => (
            "service_workers",
            "Offline copies of websites",
            Tier::Personal,
            "Websites keep these to work without a connection, for example downloaded videos.",
        ),
        StoreKind::IndexedDb => (
            "indexed_db",
            "Databases of websites (IndexedDB)",
            Tier::Personal,
            "Can hold drafts and files that are on no server yet.",
        ),
        StoreKind::LocalStorage => (
            "local_storage",
            "Settings of websites (local storage)",
            Tier::Personal,
            "Settings and sign-ins of websites. The browser may keep all of them in one database.",
        ),
        StoreKind::OtherSiteData => (
            "site_files",
            "Files of websites",
            Tier::Personal,
            "Files that web apps keep on this Mac.",
        ),
        StoreKind::History => (
            "history",
            "History and bookmarks",
            Tier::Keep,
            "Yours. Undust looks at the size and at nothing else.",
        ),
        StoreKind::Cookies => {
            ("cookies", "Cookies", Tier::Keep, "They keep you signed in to websites.")
        }
        StoreKind::Passwords => (
            "passwords",
            "Saved passwords and form data",
            Tier::Keep,
            "They may exist nowhere else.",
        ),
        StoreKind::Sessions => (
            "sessions",
            "Open windows and tabs",
            Tier::Keep,
            "The browser opens them again after it was closed.",
        ),
    };
    let place = store.folder.as_deref().or(store.profile.as_deref()).unwrap_or("shared");
    let mut finding = Finding::new(
        Section::Browsers,
        format!("{}:{place}:{id}", store.browser_id),
        titled(what, store.browser, store.profile.as_deref().as_ref()),
        tier,
    )
    .because(reason)
    .owned_by(Some(store.browser), Some(store.browser_id));
    if store.kind == StoreKind::Caches {
        finding.declared_tier = Tier::Safest;
    }
    finding
}

/// Programs and data apart, and data that must not get lost by itself.
fn of_extensions(browser: &str, profile: &str, all: &[&Extension]) -> Vec<Finding> {
    let complete = all.iter().all(|extension| extension.complete);
    let accuracy = if complete { Accuracy::Exact } else { Accuracy::AtLeast };
    let id = |what: &str| format!("{}:{profile}:{what}", all[0].browser_id);
    let new = |what: &str, title: &str, tier, bytes: u64, parts: Vec<Part>| {
        let mut finding =
            Finding::new(Section::Browsers, id(what), titled(title, browser, Some(&profile)), tier)
                .owned_by(Some(browser), Some(&all[0].browser_id))
                .sized(Some(bytes), accuracy);
        finding.items = parts.len() as u64;
        finding.with_parts(parts)
    };
    let part =
        |extension: &Extension, bytes| Part { name: extension.name.clone(), bytes: Some(bytes) };
    let is_about = |extension: &Extension, words: &[&str]| {
        let name = extension.name.to_lowercase();
        words.iter().any(|word| name.contains(word))
    };

    let mut found = vec![
        new(
            "extension_programs",
            "Programs of extensions",
            Tier::Personal,
            all.iter().map(|extension| extension.program_bytes).sum(),
            all.iter().map(|extension| part(extension, extension.program_bytes)).collect(),
        )
        .because("Remove one that you do not need in the browser. 'undust extensions' lists them."),
    ];
    let mut ordinary = Vec::new();
    for extension in all.iter().filter(|extension| extension.stored_bytes > 0) {
        let (tier, reason) = if is_about(extension, WALLETS) {
            (Tier::Keep, "It looks like a wallet. Its data may be the only key to your money.")
        } else if is_about(extension, COLLECTIONS) {
            (Tier::Personal, "It may hold a list of downloads or scripts that is nowhere else.")
        } else {
            ordinary.push(*extension);
            continue;
        };
        let bytes = extension.stored_bytes;
        let mut finding =
            new(&extension.id, "", tier, bytes, vec![part(extension, bytes)]).because(reason);
        let title = format!("Data of {}", extension.name);
        finding.title = titled(&title, browser, Some(&profile));
        found.push(finding);
    }
    if !ordinary.is_empty() {
        let bytes = ordinary.iter().map(|extension| extension.stored_bytes).sum();
        let parts = ordinary.iter().map(|e| part(e, e.stored_bytes)).collect();
        found.push(
            new("extension_data", "Data of extensions", Tier::Personal, bytes, parts)
                .because("What extensions remember. Some of it may be nowhere else."),
        );
    }
    found
}
