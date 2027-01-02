//! What Xcode's own tool says about simulators, and shutting one down with it.

use std::path::PathBuf;

use serde_json::Value;

use crate::tool::{Tools, Version, is_device_id};

const LIST: &[&str] = &["xcrun", "simctl", "list", "-j", "devices"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    /// Like "iPhone 17 Pro".
    pub name: String,
}

fn command(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| word.to_string()).collect()
}

/// The simulators that are booted. Starts `xcrun`, but only to ask.
pub fn booted(tools: &Tools) -> Result<Vec<Device>, String> {
    ask(tools).map(|(_, devices)| devices)
}

fn ask(tools: &Tools) -> Result<(PathBuf, Vec<Device>), String> {
    let program = tools.find("xcrun").into_iter().next().ok_or("xcrun is not installed")?;
    let version = tools.ask(&program, &command(&["xcrun", "--version"]))?;
    // The same as in the rule for unavailable simulators.
    let oldest = Version::parse("60").ok_or("no version")?;
    if Version::find(&version.stdout).is_none_or(|(version, _)| version < oldest) {
        return Err("Undust does not know this version of xcrun".into());
    }
    let list = tools.ask(&program, &command(LIST))?;
    if list.truncated {
        return Err("simctl lists too much".into());
    }
    let devices = parse(&list.stdout).ok_or("simctl gave an answer that Undust does not know")?;
    Ok((program, devices))
}

fn parse(json: &str) -> Option<Vec<Device>> {
    let list: Value = serde_json::from_str(json).ok()?;
    let runtimes = list.get("devices")?.as_object()?;
    let devices = runtimes.values().flat_map(|devices| devices.as_array().into_iter().flatten());
    Some(
        devices
            .filter(|device| device["state"] == "Booted")
            .filter_map(|device| {
                Some(Device {
                    id: device["udid"].as_str().filter(|id| is_device_id(id))?.into(),
                    name: device["name"].as_str()?.into(),
                })
            })
            .collect(),
    )
}

/// Only for `processes.rs`.
pub fn shut_down(tools: &Tools, device: &str) -> Result<(), String> {
    let (program, devices) = ask(tools)?;
    if !devices.iter().any(|booted| booted.id == device) {
        return Err("it is no longer booted".into());
    }
    match tools.shut_down_simulator(&program, device)?.problem {
        Some(problem) => Err(problem),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn booted_devices_are_found_in_the_list() {
        let id = "74815C59-F2D8-41E2-BEEC-1E9FF785356A";
        let json = format!(
            r#"{{"devices":{{"iOS-26-4":[
                 {{"udid":"{id}","state":"Booted","name":"iPhone 17 Pro"}},
                 {{"udid":"8060E8D6-ADAF-40E7-B4A5-AB3667C76B6F","state":"Shutdown","name":"b"}},
                 {{"udid":"all","state":"Booted","name":"c"}}],"tvOS-26-2":[]}}}}"#
        );
        let phone = Device { id: id.into(), name: "iPhone 17 Pro".into() };
        assert_eq!(parse(&json), Some(vec![phone]));
        assert_eq!(parse(r#"{"devices":{}}"#), Some(Vec::new()));
        for odd in ["", "[]", "{}", r#"{"devices":[]}"#] {
            assert_eq!(parse(odd), None, "{odd}");
        }
    }
}
