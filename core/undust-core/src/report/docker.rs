//! What Docker says about itself: build cache, images, containers and volumes.

use serde_json::Value;

use super::{Accuracy, Draft, Finding, NoAnswer, Reporter, Section, Suggestion, rules::section_of};
use crate::{ScanReport, Tier, command::docker_bytes};

const VM_DISK: &str = "docker.vm_disk";
const BUILD_CACHE: &str = "docker.build_cache";

pub fn look(reporter: &Reporter, found: &ScanReport, draft: &mut Draft) {
    let note = match ask(reporter) {
        Ok(rows) => {
            draft.replace_rule(BUILD_CACHE);
            // All of it is in the disk of the virtual machine.
            let disk = found.findings.iter().find(|finding| finding.rule_id == VM_DISK);
            for row in rows.into_iter().filter(|row| row.total > 0) {
                let mut finding = row.finding();
                finding.part_of = disk.map(|disk| disk.rule_id.clone());
                draft.findings.push(finding);
            }
            return;
        }
        Err(note) => note,
    };
    draft.replace_rule(BUILD_CACHE);
    // Its files can be there all the same.
    let has_files =
        found.findings.iter().any(|f| section_of(&f.rule_id, f.category) == Section::Docker);
    if has_files {
        draft.partly(Section::Docker, note);
    } else {
        draft.skipped(Section::Docker, note);
    }
}

fn ask(reporter: &Reporter) -> Result<Vec<Row>, &'static str> {
    const SILENT: &str = "Docker does not answer. It is probably not running";
    let ask = |argv: &[&str]| {
        reporter.ask.ask(argv).map_err(|why| match why {
            NoAnswer::NotInstalled => "Docker is not installed",
            NoAnswer::Failed => SILENT,
        })
    };
    // The next question would go there.
    let host = ask(&["docker", "context", "inspect", "--format", "{{.Endpoints.docker.Host}}"])?;
    if !host.trim().starts_with("unix://") {
        return Err("Docker is set up to use an engine that is not on this Mac");
    }
    parse(&ask(&["docker", "system", "df", "--format", "{{json .}}"])?)
        .ok_or("Docker gave an answer that Undust does not know")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    BuildCache,
    Images,
    Containers,
    Volumes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Row {
    kind: Kind,
    total: u64,
    active: u64,
    size: u64,
    unused: u64,
}

/// One object per line.
fn parse(answer: &str) -> Option<Vec<Row>> {
    let mut rows = Vec::new();
    for line in answer.lines().filter(|line| !line.trim().is_empty()) {
        let row: Value = serde_json::from_str(line).ok()?;
        let kind = match row["Type"].as_str()? {
            "Build Cache" => Kind::BuildCache,
            "Images" => Kind::Images,
            "Containers" => Kind::Containers,
            "Local Volumes" => Kind::Volumes,
            _ => continue,
        };
        let number = |key: &str| match &row[key] {
            Value::String(text) => text.trim().parse().ok(),
            number => number.as_u64(),
        };
        rows.push(Row {
            kind,
            total: number("TotalCount")?,
            active: number("Active")?,
            size: docker_bytes(row["Size"].as_str()?.trim())?,
            // "1.2GB (50%)"
            unused: docker_bytes(row["Reclaimable"].as_str()?.split_whitespace().next()?)?,
        });
    }
    (!rows.is_empty()).then_some(rows)
}

impl Row {
    fn finding(self) -> Finding {
        let (id, title, tier, reason) = match self.kind {
            Kind::BuildCache => (
                "build_cache",
                "Docker build cache",
                Tier::CheckFirst,
                "Results of earlier image builds. The next build runs its steps again.".to_string(),
            ),
            Kind::Images => (
                "images",
                "Docker images",
                Tier::CheckFirst,
                "Most can be downloaded or built again, but not every one. Docker Desktop shows \
                 which are not used."
                    .to_string(),
            ),
            Kind::Containers => (
                "containers",
                "Docker containers",
                Tier::Personal,
                "One that is stopped can still hold files that are nowhere else.".to_string(),
            ),
            Kind::Volumes => (
                "volumes",
                "Docker volumes",
                Tier::Personal,
                "One that no container uses can still hold a database.".to_string(),
            ),
        };
        let mut finding = Finding::new(Section::Docker, id, title, tier)
            .because(format!(
                "{reason} {} in all, {} in use, {} unused.",
                self.total,
                self.active,
                super::gigabytes(self.unused)
            ))
            .owned_by(Some("Docker"), None);
        finding.items = self.total;
        match self.kind {
            Kind::BuildCache => {
                finding.suggestion = Suggestion::Run(format!("undust clean --rule {BUILD_CACHE}"));
                // Only what nothing refers to goes.
                finding.sized(Some(self.unused), Accuracy::About)
            }
            _ => finding.sized(Some(self.size), Accuracy::About),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = r#"{"Active":"2","Reclaimable":"1.5GB (60%)","Size":"2.5GB","TotalCount":"7","Type":"Images"}
{"Active":"1","Reclaimable":"0B (0%)","Size":"63B","TotalCount":"3","Type":"Containers"}
{"Active":"1","Reclaimable":"100MB (50%)","Size":"200MB","TotalCount":"2","Type":"Local Volumes"}
{"Active":"0","Reclaimable":"800MB","Size":"900MB","TotalCount":"41","Type":"Build Cache"}
"#;

    #[test]
    fn dockers_answer_becomes_four_findings() {
        let rows = parse(ANSWER).unwrap();
        let found: Vec<_> = rows
            .iter()
            .map(|row| row.finding())
            .map(|f| (f.id, f.tier.number(), f.bytes.unwrap(), f.items, f.estimate))
            .collect();
        let expected = [
            ("docker:images", 2, 2_500_000_000, 7),
            ("docker:containers", 3, 63, 3),
            ("docker:volumes", 3, 200_000_000, 2),
            ("docker:build_cache", 2, 800_000_000, 41),
        ];
        assert_eq!(found, expected.map(|(id, t, b, n)| (id.to_string(), t, b, n, true)));
        for odd in ["", "nothing", "{}", r#"{"Type":"Images","Size":"?"}"#] {
            assert_eq!(parse(odd), None, "{odd}");
        }
    }
}
