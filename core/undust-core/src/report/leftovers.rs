//! Files of apps that are gone. The uninstaller finds them; here, command line tools and
//! running programs get a say too.

use std::collections::BTreeSet;

use super::{
    Draft, Finding, ReportError, Reporter, Section, Suggestion,
    ask::NoTrash,
    rules::{Installed, NEEDS_ACCESS, shortened},
};
use crate::{
    Tier, Uninstaller,
    memory::process::bundle,
    uninstall::{Location, Orphan, Places},
};

/// Data in here may be the only copy of something.
const DATA: &[Location] =
    &[Location::ApplicationSupport, Location::Containers, Location::GroupContainers];

pub fn look(reporter: &Reporter, draft: &mut Draft) -> Result<(), ReportError> {
    let places = Places {
        applications: reporter.places.applications.clone(),
        system_library: reporter.places.system.join("Library"),
    };
    let uninstaller = Uninstaller {
        places: &places,
        catalog: reporter.catalog,
        guard: reporter.guard,
        probe: reporter.probe,
        trash: &NoTrash,
        signatures: reporter.signatures,
        registry: reporter.registry,
        full_disk_access: reporter.full_disk_access,
    };
    let found = uninstaller
        .orphans(&uninstaller.apps())
        .map_err(|e| ReportError::Leftovers(e.to_string()))?;
    let running = running(reporter);
    if running.is_none() {
        draft.partly(Section::Leftovers, "Undust cannot see here which programs run");
    }
    if !draft.ledger.walk().off_limits.is_empty() {
        draft.partly(Section::Leftovers, NEEDS_ACCESS);
    }
    let home = reporter.guard.home().display().to_string();
    for orphan in found.orphans {
        if let Some(finding) = one(reporter, &orphan, running.as_ref(), &home, draft) {
            draft.findings.push(finding);
        }
    }
    Ok(())
}

/// The ids of all apps that run, wherever they are. `None` if nobody can tell.
fn running(reporter: &Reporter) -> Option<BTreeSet<String>> {
    let programs = reporter.probe.running_programs().ok()?;
    let bundles: BTreeSet<_> = programs.iter().filter_map(|program| bundle(program)).collect();
    let ids = bundles.into_iter().filter_map(|bundle| Installed::read(bundle)?.bundle_id);
    Some(ids.map(|id| id.to_ascii_lowercase()).collect())
}

fn one(
    reporter: &Reporter,
    orphan: &Orphan,
    running: Option<&BTreeSet<String>>,
    home: &str,
    draft: &mut Draft,
) -> Option<Finding> {
    let id = &orphan.bundle_id;
    let name = id.rsplit('.').next().unwrap_or(id);
    let is_running = running.is_some_and(|running| {
        running.iter().any(|other| {
            other == id || other.strip_prefix(id.as_str()).is_some_and(|rest| rest.starts_with('.'))
        })
    });
    let has_data = orphan.items.iter().any(|item| DATA.contains(&item.location));
    let is_kept = orphan.items.iter().all(|item| item.blocked.is_some());
    let (tier, reason) = if is_running {
        (Tier::Keep, "Something with this id runs right now, so it is no leftover.".to_string())
    } else if name.len() > 2 && !reporter.tools.find(name).is_empty() {
        (Tier::Keep, format!("There is a command line tool called '{name}', which may use it."))
    } else if is_kept {
        (Tier::Keep, "No app with this id was found, but Undust leaves these places alone.".into())
    } else if has_data {
        (
            Tier::Personal,
            "No app with this id was found. Its data may be the only copy, so look at it first."
                .into(),
        )
    } else {
        (
            Tier::CheckFirst,
            "No app with this id was found, and these are only caches and settings.".into(),
        )
    };
    let finding = Finding::new(Section::Leftovers, id.clone(), format!("Files of {id}"), tier)
        .because(reason)
        .owned_by(None, Some(id));
    let parts: Vec<_> = orphan
        .items
        .iter()
        .map(|item| (shortened(&item.path, home), vec![item.path.clone()]))
        .collect();
    let mut finding = draft.ledger.fill_parts(finding, parts)?;
    if tier == Tier::CheckFirst {
        finding.suggestion = Suggestion::Run("undust uninstall --orphans".into());
    }
    finding.paths.iter().for_each(|path| draft.ledger.remember(path, &finding.id));
    // One place needs no list.
    if finding.items == 1 {
        finding.parts.clear();
    }
    Some(finding)
}
