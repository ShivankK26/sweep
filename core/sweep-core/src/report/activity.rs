//! Which programs use something that the report lists, and what they are: who started
//! them, where they work, and on which ports they listen. Never their arguments.

use std::collections::BTreeMap;

use super::{Draft, Finding, Reporter, Section, rules::shortened};
use crate::{InUse, Program, Tier, guard::path_key};

pub fn look(reporter: &Reporter, draft: &mut Draft) {
    let programs = match reporter.probe.programs() {
        Ok(programs) => programs,
        Err(_) => {
            return draft.skipped(Section::Activity, "Sweep cannot see here which programs run");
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

    // A browser has dozens of helpers that all do the same.
    let mut uses: BTreeMap<(usize, &str), Vec<&Program>> = BTreeMap::new();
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
                uses.entry((*index, &program.name)).or_default().push(program);
            }
        }
    }
    let new: Vec<Finding> = uses
        .into_iter()
        .map(|((index, name), programs)| {
            let target = &draft.findings[index];
            let mut finding = Finding::new(
                Section::Activity,
                format!("{name}:{}", target.id),
                format!("{name} uses {}", target.title),
                Tier::Keep,
            )
            .because(describe(&programs, &home))
            .sized(target.bytes, target.accuracy);
            finding.items = programs.len() as u64;
            finding.path.clone_from(&target.path);
            finding.owner.clone_from(&target.owner);
            finding.part_of = Some(target.id.clone());
            finding.in_use = InUse::Yes { evidence: format!("{name} is using it") };
            finding
        })
        .collect();
    draft.findings.extend(new);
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
    out + ". Quit it before you remove anything there."
}
