//! `undust audit`: what starts by itself, and who made it.

use std::{error::Error, fmt::Write, path::PathBuf};

use clap::Args;
use undust_core::{
    AuditPlaces, AuditReport, SystemSignatures,
    audit::{AuditFinding, Severity, audit},
    browsers::NEEDS_CONSENT,
};

use crate::{BrowserArgs, table::printable};

#[derive(Args)]
pub struct AuditArgs {
    /// Print the full report as JSON. It contains the arguments of programs, which
    /// can include passwords: look at it before you share it
    #[arg(long)]
    json: bool,
    #[command(flatten)]
    browsers: BrowserArgs,
}

pub fn run(args: &AuditArgs, home: PathBuf) -> Result<String, Box<dyn Error>> {
    if !cfg!(target_os = "macos") {
        return Err("'undust audit' needs a Mac: it looks at launch agents and signatures".into());
    }
    let report =
        audit(&AuditPlaces::new(home).with_browsers(args.browsers.access()), &SystemSignatures)?;
    if args.json { crate::json(&report) } else { Ok(table(&report)) }
}

fn table(report: &AuditReport) -> String {
    let mut out = String::from("What starts by itself on this Mac (read-only)\n\n");
    for severity in [Severity::Warning, Severity::Review, Severity::Info] {
        let _ = writeln!(out, "{} ({})", severity.label(), report.count(severity));
        let rows: Vec<_> = report
            .findings
            .iter()
            .filter(|f| f.severity == severity)
            .map(|f| (row(f), f))
            .collect();
        let width = |c: usize| rows.iter().map(|(r, _)| r[c].chars().count()).max().unwrap_or(0);
        let widths = [width(0), width(1), width(2)];
        for ([name, kind, signed, state], finding) in &rows {
            let line = format!(
                "  {name:<0$}  {kind:<1$}  {signed:<2$}  {state}",
                widths[0], widths[1], widths[2]
            );
            let _ = writeln!(out, "{}", line.trim_end());
            if severity > Severity::Info {
                for reason in &finding.reasons {
                    let _ = writeln!(out, "      {}", printable(&reason.text));
                }
                if let Some(path) = &finding.reveal {
                    let _ = writeln!(out, "      See {}", printable(path));
                }
            }
        }
        out.push('\n');
    }

    let gaps: Vec<_> = report
        .coverage
        .iter()
        .filter_map(|c| Some(format!("  {}: {}", c.what, printable(c.problem.as_ref()?))))
        .collect();
    if !gaps.is_empty() {
        let _ = writeln!(out, "Not checked completely:\n{}\n", gaps.join("\n"));
    }
    if gaps.iter().any(|gap| gap.contains(NEEDS_CONSENT)) {
        out.push_str("To allow it, add --read-profiles.\n\n");
    }
    out.push_str(
        "This is an audit, not a virus scan. \"Review\" is normal on most Macs: it only means that \
         you should know what it is.\nNothing was changed.\n",
    );
    out
}

fn row(finding: &AuditFinding) -> [String; 4] {
    let signed = finding.signature.as_ref().map_or("-", |s| s.trust.label());
    let signed = match finding.signature.as_ref().and_then(|s| s.team_id.as_ref()) {
        Some(team) => format!("{signed} {team}"),
        None => signed.to_string(),
    };
    let state = match finding.enabled {
        Some(true) => "on",
        Some(false) => "off",
        None => "",
    };
    [
        printable(&finding.name),
        finding.kind.singular().to_string(),
        printable(&signed),
        state.to_string(),
    ]
}

#[cfg(test)]
mod tests {
    use undust_core::audit::{
        Coverage, Kind, Reason, ReasonCode, Recommendation, Scope, Signature, Trust,
    };

    use super::*;

    #[test]
    fn explains_what_deserves_a_look_and_lists_the_rest() {
        let finding = |name: &str, severity, text: &str| AuditFinding {
            id: name.into(),
            kind: Kind::LaunchAgent,
            scope: Scope::User,
            name: name.into(),
            severity,
            reasons: vec![Reason { code: ReasonCode::Script, severity, text: text.into() }],
            recommendation: Recommendation::Nothing,
            config: None,
            program: None,
            signature: Some(Signature::new(Trust::AdHoc)),
            enabled: Some(false),
            reveal: Some("/a/\u{1b}[31m\u{202e}b.plist".into()),
        };
        let report = AuditReport {
            findings: vec![
                finding("odd", Severity::Warning, "Because."),
                finding("fine", Severity::Info, "Boring."),
            ],
            coverage: vec![
                Coverage { what: "Good".into(), problem: None },
                Coverage { what: "Bad".into(), problem: Some("no access".into()) },
            ],
        };
        let text = table(&report);
        for expected in [
            "Warning (1)\n  odd  launch agent  No name (ad hoc)  off\n      Because.\n",
            "      See /a/\u{FFFD}[31m\u{FFFD}b.plist\n",
            "Review (0)\n",
            "Info (1)\n  fine",
            "Not checked completely:\n  Bad: no access\n",
        ] {
            assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
        }
        assert!(!text.contains("Boring") && !text.contains("Good"));
    }
}
