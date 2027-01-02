//! Runtimes and devices of Xcode's simulator, with what `simctl` knows about them.

use std::collections::BTreeMap;

use serde_json::Value;

use super::{Accuracy, Draft, Finding, NoAnswer, Reporter, Section, Suggestion};
use crate::{InUse, Tier, tool::is_device_id};

const UNAVAILABLE: &str = "xcode.unavailable_simulators";
/// `simctl` can use other places, but only if told to.
const DEVICES: &str = "Library/Developer/CoreSimulator/Devices";

pub fn look(reporter: &Reporter, draft: &mut Draft) {
    let answer = match reporter.ask.ask(&["xcrun", "simctl", "list", "-j"]) {
        Ok(answer) => answer,
        Err(why) => {
            return draft.partly(
                Section::Simulators,
                match why {
                    NoAnswer::NotInstalled => "Xcode's tools are not installed",
                    NoAnswer::Failed => {
                        "Xcode's tools have no simulators, or did not answer. What is on the disk \
                         is listed all the same"
                    }
                },
            );
        }
    };
    let Some((names, devices)) = parse(&answer) else {
        return draft
            .partly(Section::Simulators, "simctl gave an answer that Undust does not know");
    };
    // These know the names. Caches stay with their rules.
    draft.replace_rule("simulator.app_data");
    draft.replace_rule(UNAVAILABLE);

    let runtimes = reporter.ask.ask(&["xcrun", "simctl", "runtime", "list", "-j"]);
    match runtimes.ok().and_then(|answer| parse_runtimes(&answer)) {
        Some(runtimes) => {
            // Without any, what is on the disk is what is left of one.
            if !runtimes.is_empty() {
                draft.replace_rule("simulator.runtimes");
            }
            for runtime in runtimes {
                draft.findings.push(runtime.finding(&names, &devices));
            }
        }
        None => draft.partly(
            Section::Simulators,
            "This version of Xcode does not say how large the runtimes are",
        ),
    }

    let folder = reporter.guard.home().join(DEVICES);
    for device in devices {
        let version = names.get(&device.runtime).map_or("removed runtime", String::as_str);
        let title = format!("Simulator {} ({version})", device.name);
        let mut finding = if device.is_available {
            let used = match &device.last_used {
                Some(day) => format!("Last started on {day}."),
                None => "It does not say when it was last started.".into(),
            };
            Finding::new(
                Section::Simulators,
                format!("device:{}", device.id),
                title,
                Tier::Personal,
            )
            .because(format!("Apps, and what they saved while you tested. {used}"))
        } else {
            let mut finding = Finding::new(
                Section::Simulators,
                format!("device:{}", device.id),
                title,
                Tier::CheckFirst,
            )
            .because(
                "Its version of the system is not installed any more, so it cannot start. Its \
                 data goes with it.",
            );
            finding.suggestion = Suggestion::Run(format!("undust clean --rule {UNAVAILABLE}"));
            finding
        }
        .owned_by(Some("Simulator"), Some("com.apple.iphonesimulator"));
        let Some(mut filled) = draft.ledger.fill(finding, vec![folder.join(&device.id)]) else {
            continue;
        };
        if device.is_booted {
            filled.in_use = InUse::Yes { evidence: "it is booted".into() };
        }
        finding = filled;
        draft.ledger.remember(&folder.join(&device.id), &finding.id);
        draft.findings.push(finding);
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Device {
    id: String,
    name: String,
    /// The id of its runtime.
    runtime: String,
    is_available: bool,
    is_booted: bool,
    last_used: Option<String>,
}

/// The names of all runtimes by id, and all devices.
fn parse(answer: &str) -> Option<(BTreeMap<String, String>, Vec<Device>)> {
    let list: Value = serde_json::from_str(answer).ok()?;
    let runtimes = list.get("runtimes").and_then(Value::as_array).into_iter().flatten();
    let names = runtimes
        .filter_map(|r| Some((r["identifier"].as_str()?.into(), r["name"].as_str()?.into())))
        .collect();
    let mut devices = Vec::new();
    for (runtime, list) in list.get("devices")?.as_object()? {
        for device in list.as_array()? {
            // The id becomes a part of a path.
            let id = device["udid"].as_str().filter(|id| is_device_id(id));
            let (Some(id), Some(name)) = (id, device["name"].as_str()) else { continue };
            devices.push(Device {
                id: id.into(),
                name: name.into(),
                runtime: runtime.clone(),
                // Without an answer, it is not one to clean.
                is_available: device["isAvailable"].as_bool().unwrap_or(true),
                is_booted: device["state"] == "Booted",
                last_used: device["lastBootedAt"].as_str().and_then(day),
            });
        }
    }
    Some((names, devices))
}

/// `2026-12-20T10:11:12Z` without the time.
fn day(time: &str) -> Option<String> {
    let day = time.get(..10)?;
    let fits = day.bytes().enumerate().all(|(i, b)| match i {
        4 | 7 => b == b'-',
        _ => b.is_ascii_digit(),
    });
    fits.then(|| day.into())
}

#[derive(Debug, PartialEq, Eq)]
struct Runtime {
    /// Of the download, for `simctl runtime delete`.
    id: String,
    /// The one that devices name.
    runtime: String,
    version: String,
    bytes: Option<u64>,
    last_used: Option<String>,
    can_be_deleted: bool,
}

fn parse_runtimes(answer: &str) -> Option<Vec<Runtime>> {
    let list: Value = serde_json::from_str(answer).ok()?;
    let runtimes = list.as_object()?.iter().filter_map(|(id, runtime)| {
        Some(Runtime {
            id: id.clone(),
            runtime: runtime["runtimeIdentifier"].as_str()?.into(),
            version: runtime["version"].as_str().unwrap_or_default().into(),
            bytes: runtime["sizeBytes"].as_u64(),
            last_used: runtime["lastUsedAt"].as_str().and_then(day),
            can_be_deleted: runtime["deletable"].as_bool().unwrap_or(false),
        })
    });
    Some(runtimes.collect())
}

impl Runtime {
    fn finding(self, names: &BTreeMap<String, String>, devices: &[Device]) -> Finding {
        let name = names.get(&self.runtime).cloned().unwrap_or_else(|| {
            // `com.apple.CoreSimulator.SimRuntime.iOS-26-2`
            let last = self.runtime.rsplit('.').next().unwrap_or_default();
            format!("{} {}", last.split('-').next().unwrap_or_default(), self.version)
        });
        let of_it = || devices.iter().filter(|device| device.runtime == self.runtime);
        let count = of_it().count();
        // One that came with Xcode goes with Xcode.
        let tier = if self.can_be_deleted { Tier::CheckFirst } else { Tier::Keep };
        let simulators = if count == 1 {
            "1 simulator needs".into()
        } else {
            format!("{count} simulators need")
        };
        let used = self.last_used.map_or(String::new(), |day| format!(", last used on {day}"));
        let what = if self.can_be_deleted {
            "Xcode can download it again. Keep the versions you test on"
        } else {
            "It is a part of Xcode"
        };
        let mut finding = Finding::new(
            Section::Simulators,
            format!("runtime:{}", self.id),
            format!("{name} simulator runtime"),
            tier,
        )
        .because(format!("{what}. {simulators} it{used}."))
        .owned_by(Some("Simulator"), Some("com.apple.iphonesimulator"))
        .sized(self.bytes, Accuracy::About);
        finding.in_use = match of_it().find(|device| device.is_booted) {
            Some(device) => InUse::Yes { evidence: format!("{} is booted", device.name) },
            None => InUse::No,
        };
        finding
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn odd_answers_are_no_answers() {
        for odd in ["", "[]", "{}", r#"{"devices":[]}"#, r#"{"devices":{"a":1}}"#] {
            assert_eq!(parse(odd), None, "{odd}");
        }
        assert_eq!(parse_runtimes("[]"), None);
        assert_eq!(parse_runtimes("{}"), Some(Vec::new()));
        // The id becomes a part of a path.
        let trick = r#"{"devices":{"iOS":[{"udid":"../../..","name":"x"}]}}"#;
        assert_eq!(parse(trick), Some((BTreeMap::new(), Vec::new())));
        assert_eq!(day("2026-12-20T10:11:12Z").as_deref(), Some("2026-12-20"));
        assert_eq!(day("yesterday, maybe"), None);
    }
}
