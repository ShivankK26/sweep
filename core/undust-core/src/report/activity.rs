//! Which programs use something that the report lists, and what they are: who started
//! them, where they work, and on which ports they listen. Never their arguments.

use std::collections::BTreeMap;

use super::{Draft, Finding, Reporter, Section, rules::shortened};
use crate::{InUse, Program, Tier, guard::path_key};

pub fn look(reporter: &Reporter, draft: &mut Draft) {
    let programs = match reporter.probe.programs() {
        Ok(programs) => programs,
        Err(_) => {
            return draft.skipped(Section::Activity, "Undust cannot see here which programs run");
        }
    };
    let home = reporter.guard.home().display().to_string();
    // What stays anyway needs no warning.
    let targets: Vec<(usize, Vec<Vec<String>>)> = draft
        .findings
        .iter()
        .enumerate()
        .filter(|(_, finding)| finding.tier != Tier::Keep)
        .map(|(index, finding)| {
            (index, finding.paths.iter().filter_map(|path| path_key(path).ok()).collect())
        })
        .collect();

    // A browser has dozens of helpers that all do the same, and one folder can be used by
    // many programs: one line for each place, or the lines would add up to more than the tier.
    let mut uses: BTreeMap<usize, Vec<&Program>> = BTreeMap::new();
    for program in &programs {
        let mut open: Vec<_> = program.open.iter().filter_map(|path| path_key(path).ok()).collect();
        open.sort();
        // What is inside of a folder comes right after the folder itself.
        let is_open = |place: &Vec<String>| {
            open.get(open.partition_point(|path| path < place))
                .is_some_and(|p| p.starts_with(place))
        };
        for (index, places) in &targets {
            if places.iter().any(is_open) {
                uses.entry(*index).or_default().push(program);
            }
        }
    }
    let new: Vec<Finding> = uses
        .into_iter()
        .map(|(index, programs)| {
            let names = names(&programs);
            // The line itself says so too, so that a list by tier needs no second line.
            let target = &mut draft.findings[index];
            if !matches!(target.in_use, InUse::Yes { .. }) {
                let evidence = format!("by {}. {}", names.join(", "), describe(&programs, &home));
                target.in_use = InUse::Yes { evidence };
            }
            let target = &draft.findings[index];
            let mut finding = Finding::new(
                Section::Activity,
                target.id.clone(),
                format!("{} in use by {}", target.title, names.join(", ")),
                Tier::Keep,
            )
            .because(describe(&programs, &home))
            .sized(target.bytes, target.accuracy);
            finding.items = programs.len() as u64;
            finding.path.clone_from(&target.path);
            finding.owner.clone_from(&target.owner);
            finding.part_of = Some(target.id.clone());
            finding.in_use = InUse::Yes { evidence: format!("in use by {}", names.join(", ")) };
            finding
        })
        .collect();
    draft.findings.extend(new);
}

/// Most programs to name in a title.
const NAMED: usize = 3;

/// The names of the programs, each once, those with the most processes first.
fn names(programs: &[&Program]) -> Vec<String> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for program in programs {
        *counts.entry(&program.name).or_default() += 1;
    }
    let mut counts: Vec<(&str, usize)> = counts.into_iter().collect();
    counts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    let shown = if counts.len() > NAMED { NAMED - 1 } else { counts.len() };
    let mut names: Vec<String> =
        counts.iter().take(shown).map(|(name, _)| (*name).to_string()).collect();
    if counts.len() > shown
        && let Some(last) = names.pop()
    {
        names.push(format!("{last} and {} more", counts.len() - shown));
    }
    names
}

fn describe(programs: &[&Program], home: &str) -> String {
    let mut out = match programs {
        [_] => String::from("One process"),
        many => format!("{} processes", many.len()),
    };
    let first = programs[0];
    if let Some(parent) = &first.parent {
        out += &format!(", started by {parent}");
    }
    if let Some(folder) = first.folder.as_ref().filter(|folder| folder.parent().is_some()) {
        out += &format!(", working in {}", shortened(folder, home));
    }
    let mut ports: Vec<u16> = programs.iter().flat_map(|program| &program.ports).copied().collect();
    ports.sort_unstable();
    ports.dedup();
    if !ports.is_empty() {
        let ports: Vec<String> = ports.iter().map(u16::to_string).collect();
        out += &format!(", listening on port {}", ports.join(", "));
    }
    let quit = if programs.len() == 1 { "Quit it" } else { "Quit them" };
    out + &format!(". {quit} before you remove anything there.")
}
