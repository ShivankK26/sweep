//! What `undust kept` knows: places that the path guard refuses, such as Mail and Messages.

use super::{
    Accuracy, Draft, Finding, Reporter, Section,
    rules::{NEEDS_ACCESS, one_line},
};
use crate::{UnmeasuredReason, kept::KeptPlace};

pub fn look(reporter: &Reporter, draft: &mut Draft) {
    // The largest first, so what contains another one comes before it.
    let places = reporter.kept.look(reporter.probe, draft.ledger.walk());
    for place in places.unwrap_or_default() {
        let section = section(&place);
        if place.problem == Some(UnmeasuredReason::NeedsFullDiskAccess) {
            draft.partly(section, NEEDS_ACCESS);
        }
        let id = place.name.to_lowercase().replace(' ', "_");
        // Some have nothing that the user could do.
        let instead = Some(place.instead).filter(|text| !text.starts_with("Nothing"));
        let reason = [Some(&*one_line(place.explanation)), instead]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
        let accuracy = if place.problem.is_none() { Accuracy::Exact } else { Accuracy::AtLeast };
        let part_of = place.paths.first().and_then(|path| draft.ledger.owner(path));
        let part_of = part_of.map(String::from);
        // Without a file, nothing in it could be looked at.
        let bytes = (place.files > 0).then_some(place.allocated_bytes);
        let mut finding = Finding::new(section, id, place.name, place.tier)
            .because(reason)
            .owned_by(None, place.bundle_id)
            .at(place.paths)
            .sized(bytes, accuracy);
        finding.part_of = part_of;
        finding.in_use = place.in_use;
        finding.paths.iter().for_each(|path| draft.ledger.remember(path, &finding.id));
        draft.findings.push(finding);
    }
}

fn section(place: &KeptPlace) -> Section {
    match place.bundle_id {
        Some("com.apple.MobileSMS" | "com.apple.mail") => Section::Media,
        Some("com.apple.SoftwareUpdate") => Section::Updaters,
        _ => Section::Measure,
    }
}
