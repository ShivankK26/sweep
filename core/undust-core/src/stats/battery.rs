//! The battery, for `undust status`. Read-only, and `None` on a Mac without one.

use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Battery {
    /// 0 to 100.
    pub percent: u8,
    pub state: BatteryState,
    /// Until it is empty or full, as the system estimates it. `None` while it does not know.
    pub minutes_left: Option<u32>,
    /// What it holds when full, in percent of what it held new: "Maximum Capacity" in
    /// System Settings. `None` if the system does not tell.
    pub health_percent: Option<u8>,
    /// Charge cycles, as System Information counts them.
    pub cycle_count: Option<u32>,
    /// What the power adapter can give, while one is plugged in.
    pub adapter_watts: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BatteryState {
    Charging,
    Discharging,
    /// On the power adapter, and not charging.
    Full,
    Unknown,
}

/// The first internal battery.
pub fn battery() -> Option<Battery> {
    os::battery()
}

#[cfg(not(target_os = "macos"))]
mod os {
    use std::{fs, path::Path};

    use super::{Battery, parse_sysfs};

    pub fn battery() -> Option<Battery> {
        let mut supplies: Vec<_> =
            fs::read_dir("/sys/class/power_supply").ok()?.flatten().map(|e| e.path()).collect();
        supplies.sort();
        supplies.iter().find_map(|supply| {
            let read = |name: &str| fs::read_to_string(Path::new(supply).join(name)).ok();
            parse_sysfs(&read("type")?, &read("capacity")?, read("status").as_deref())
        })
    }
}

/// The files `type`, `capacity` and `status` of a power supply in Linux.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn parse_sysfs(kind: &str, capacity: &str, status: Option<&str>) -> Option<Battery> {
    if kind.trim() != "Battery" {
        return None;
    }
    let percent = capacity.trim().parse::<u8>().ok()?.min(100);
    let state = match status.map(str::trim) {
        Some("Charging") => BatteryState::Charging,
        Some("Discharging") => BatteryState::Discharging,
        Some("Full" | "Not charging") => BatteryState::Full,
        _ => BatteryState::Unknown,
    };
    Some(Battery {
        percent,
        state,
        minutes_left: None,
        health_percent: None,
        cycle_count: None,
        adapter_watts: None,
    })
}

/// "Maximum Capacity" as System Settings rounds it, from the numbers of `AppleSmartBattery`.
///
/// `top` reads a key at the top level of the entry, `data` one in its `BatteryData`
/// dictionary. Up to macOS 26 the capacities sit at the top level; macOS 27 moved them into
/// `BatteryData` and left only `MaxCapacity` and `CurrentCapacity` there, which on Apple
/// silicon are percentages (100 and the charge level), not mAh. So every key is looked up in
/// both places, and a capacity of 100 or less is never taken for mAh.
///
/// The full charge is `NominalChargeCapacity` (what System Settings and Mole show), else
/// `AppleRawMaxCapacity` (older Macs), else `FullChargeCapacity`, else `MaxCapacity`
/// (Intel, where it is in mAh).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn health_percent(
    top: impl Fn(&str) -> Option<i64>,
    data: impl Fn(&str) -> Option<i64>,
) -> Option<u8> {
    let mah = |key: &str| top(key).filter(|&n| n > 100).or_else(|| data(key).filter(|&n| n > 100));
    let design = mah("DesignCapacity")?;
    let full =
        ["NominalChargeCapacity", "AppleRawMaxCapacity", "FullChargeCapacity", "MaxCapacity"]
            .into_iter()
            .find_map(mah)?;
    let percent = (full as f64 * 100.0 / design as f64).round().min(100.0);
    Some(percent as u8)
}

/// What `IOPSGetPowerSourceDescription` says about one power source.
#[derive(Debug, Default)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
struct Description {
    is_internal_battery: bool,
    current: Option<i64>,
    max: Option<i64>,
    on_adapter: bool,
    charging: Option<bool>,
    charged: Option<bool>,
    /// Minutes, -1 while the system does not know.
    time_to_empty: Option<i64>,
    time_to_full: Option<i64>,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn from_description(d: &Description) -> Option<Battery> {
    if !d.is_internal_battery {
        return None;
    }
    let (current, max) = (d.current?, d.max?);
    if max <= 0 || current < 0 {
        return None;
    }
    let percent = u8::try_from((current * 100 / max).min(100)).ok()?;
    let state = match (d.charging, d.charged, d.on_adapter) {
        (Some(true), _, _) => BatteryState::Charging,
        (_, Some(true), true) | (Some(false), _, true) => BatteryState::Full,
        (_, _, false) => BatteryState::Discharging,
        _ => BatteryState::Unknown,
    };
    let minutes = match state {
        BatteryState::Charging => d.time_to_full,
        BatteryState::Discharging => d.time_to_empty,
        _ => None,
    };
    let minutes_left = minutes.filter(|&m| m >= 0).and_then(|m| u32::try_from(m).ok());
    Some(Battery {
        percent,
        state,
        minutes_left,
        health_percent: None,
        cycle_count: None,
        adapter_watts: None,
    })
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod os {
    use std::ptr::NonNull;

    use objc2_core_foundation::{
        CFArray, CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType, ConcreteType,
    };

    use super::{Battery, Description, from_description, health_percent};
    use crate::stats::iokit::{Entry, number_in};

    // From <IOKit/ps/IOPowerSources.h>.
    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOPSCopyExternalPowerAdapterDetails() -> *const CFDictionary;
        fn IOPSCopyPowerSourcesInfo() -> *const CFType;
        fn IOPSCopyPowerSourcesList(blob: *const CFType) -> *const CFArray;
        fn IOPSGetPowerSourceDescription(
            blob: *const CFType,
            source: *const CFType,
        ) -> *const CFDictionary;
    }

    pub fn battery() -> Option<Battery> {
        let mut battery = power_source()?;
        // The same numbers `ioreg -rn AppleSmartBattery` prints.
        if let Some(smart) = Entry::service(c"AppleSmartBattery") {
            battery.cycle_count = smart.number("CycleCount").and_then(|n| u32::try_from(n).ok());
            let data = smart.numbers("BatteryData");
            battery.health_percent = health_percent(
                |key| smart.number(key),
                |key| data.as_deref().and_then(|data| number_in(data, key)),
            );
        }
        battery.adapter_watts = adapter_watts();
        Some(battery)
    }

    /// What `pmset -g adapter` shows as "Wattage".
    fn adapter_watts() -> Option<u32> {
        // SAFETY: no requirements. A "Copy" function hands over one reference.
        let details = NonNull::new(unsafe { IOPSCopyExternalPowerAdapterDetails() }.cast_mut())
            .map(|details| unsafe { CFRetained::from_raw(details) })?;
        // SAFETY: its keys are strings and its values `CFType`s.
        let details: CFRetained<CFDictionary<CFString, CFType>> =
            unsafe { CFRetained::cast_unchecked(details) };
        let watts = details.get(&CFString::from_str("Watts"))?.downcast::<CFNumber>().ok()?;
        watts.as_i64().filter(|&w| w > 0).and_then(|w| u32::try_from(w).ok())
    }

    fn power_source() -> Option<Battery> {
        // SAFETY: no requirements. A "Copy" function hands over one reference.
        let info = NonNull::new(unsafe { IOPSCopyPowerSourcesInfo() }.cast_mut())
            .map(|info| unsafe { CFRetained::from_raw(info) })?;
        // SAFETY: `info` is what the call above returned. One reference is handed over.
        let list = NonNull::new(unsafe { IOPSCopyPowerSourcesList(&*info) }.cast_mut())
            .map(|list| unsafe { CFRetained::from_raw(list) })?;
        // SAFETY: every object in it is a `CFType`.
        let list: CFRetained<CFArray<CFType>> = unsafe { CFRetained::cast_unchecked(list) };
        (0..list.len()).find_map(|i| {
            let source = list.get(i)?;
            // SAFETY: both come from the calls above, which are still alive. The result is
            // not ours, so it is retained before `info` goes.
            let found = unsafe { IOPSGetPowerSourceDescription(&*info, &*source) };
            let found = NonNull::new(found.cast_mut())?;
            // SAFETY: a valid dictionary, retained here for as long as we use it.
            let found: CFRetained<CFDictionary> = unsafe { CFRetained::retain(found) };
            // SAFETY: its keys are strings and its values `CFType`s.
            let found: CFRetained<CFDictionary<CFString, CFType>> =
                unsafe { CFRetained::cast_unchecked(found) };
            from_description(&describe(&found))
        })
    }

    fn describe(found: &CFDictionary<CFString, CFType>) -> Description {
        fn get<T: ConcreteType>(
            d: &CFDictionary<CFString, CFType>,
            key: &str,
        ) -> Option<CFRetained<T>> {
            d.get(&CFString::from_str(key))?.downcast().ok()
        }
        let text = |key| get::<CFString>(found, key).map(|text| text.to_string());
        let number = |key| get::<CFNumber>(found, key).and_then(|n| n.as_i64());
        let flag = |key| get::<CFBoolean>(found, key).map(|b| b.as_bool());
        // The keys are from <IOKit/ps/IOPSKeys.h>.
        Description {
            is_internal_battery: text("Type").as_deref() == Some("InternalBattery"),
            current: number("Current Capacity"),
            max: number("Max Capacity"),
            on_adapter: text("Power Source State").as_deref() == Some("AC Power"),
            charging: flag("Is Charging"),
            charged: flag("Is Charged"),
            time_to_empty: number("Time to Empty"),
            time_to_full: number("Time to Full Charge"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    #[test]
    fn linux_batteries_are_read() {
        let battery = parse_sysfs("Battery\n", "87\n", Some("Discharging\n"));
        let battery = battery.unwrap();
        assert_eq!((battery.percent, battery.state), (87, BatteryState::Discharging));
        assert_eq!(battery.minutes_left, None);
        assert_eq!(parse_sysfs("Mains\n", "1\n", None), None);
        assert_eq!(parse_sysfs("Battery", "x", None), None);
        assert_eq!(parse_sysfs("Battery", "120", Some("Full")).unwrap().percent, 100);
    }

    #[test]
    fn mac_descriptions_are_read() {
        let base = Description {
            is_internal_battery: true,
            current: Some(40),
            max: Some(80),
            ..Default::default()
        };
        let on_battery = Description { time_to_empty: Some(95), ..base };
        let on_battery = from_description(&on_battery).unwrap();
        assert_eq!((on_battery.percent, on_battery.state), (50, BatteryState::Discharging));
        assert_eq!(on_battery.minutes_left, Some(95));
        let charging = Description {
            on_adapter: true,
            charging: Some(true),
            time_to_full: Some(-1),
            current: Some(40),
            max: Some(80),
            is_internal_battery: true,
            ..Default::default()
        };
        assert_eq!(from_description(&charging).unwrap().state, BatteryState::Charging);
        assert_eq!(from_description(&charging).unwrap().minutes_left, None);
        let full = Description {
            on_adapter: true,
            charging: Some(false),
            charged: Some(true),
            current: Some(100),
            max: Some(100),
            is_internal_battery: true,
            ..Default::default()
        };
        assert_eq!(from_description(&full).unwrap().state, BatteryState::Full);
        let ups = Description { is_internal_battery: false, ..Default::default() };
        assert_eq!(from_description(&ups), None);
    }

    /// The numbers of `ioreg -rn AppleSmartBattery`: those at the top level, and those in
    /// `BatteryData`. The same two places the IOKit reader looks.
    fn ioreg(text: &str) -> (HashMap<String, i64>, HashMap<String, i64>) {
        let pair = |text: &str, separator: &str| {
            let (key, value) = text.split_once(separator)?;
            let key = key.trim().strip_prefix('"')?.strip_suffix('"')?;
            Some((key.to_string(), value.trim().parse::<i64>().ok()?))
        };
        let (mut top, mut data) = (HashMap::new(), HashMap::new());
        for line in text.lines().map(str::trim) {
            if let Some(inner) = line.strip_prefix("\"BatteryData\" = {") {
                data.extend(inner.trim_end_matches('}').split(',').filter_map(|p| pair(p, "=")));
            } else if let Some((key, value)) = pair(line, " = ") {
                top.insert(key, value);
            }
        }
        (top, data)
    }

    fn health_of(text: &str) -> Option<u8> {
        let (top, data) = ioreg(text);
        health_percent(|key| top.get(key).copied(), |key| data.get(key).copied())
    }

    #[test]
    fn health_on_apple_silicon_up_to_macos_26() {
        // Top level: NominalChargeCapacity 4380 of DesignCapacity 4563, MaxCapacity 100 (%).
        let text = include_str!("fixtures/ioreg-apple-silicon-macos26.txt");
        assert_eq!(health_of(text), Some(96));
    }

    #[test]
    fn health_on_apple_silicon_with_macos_27() {
        // Only MaxCapacity 100 and CurrentCapacity 48 (both %) left at the top level; the
        // capacities in BatteryData: NominalChargeCapacity 5523 of DesignCapacity 6075.
        let text = include_str!("fixtures/ioreg-apple-silicon-macos27.txt");
        let (top, _) = ioreg(text);
        assert_eq!(top.get("MaxCapacity"), Some(&100));
        assert_eq!(top.get("DesignCapacity"), None);
        assert_eq!(health_of(text), Some(91));
        // Without NominalChargeCapacity, AppleRawMaxCapacity 5321.
        let older = text.replace("\"NominalChargeCapacity\"=5523,", "");
        assert_eq!(health_of(&older), Some(88));
        // The percentages are never read as mAh.
        let percent_only = text
            .replace("\"NominalChargeCapacity\"=5523,", "")
            .replace("\"AppleRawMaxCapacity\"=5321,", "")
            .replace("\"FullChargeCapacity\"=5321,", "");
        assert_eq!(health_of(&percent_only), None);
    }

    #[test]
    fn health_on_intel() {
        // No NominalChargeCapacity: AppleRawMaxCapacity 7034 of DesignCapacity 8790.
        let text = include_str!("fixtures/ioreg-intel.txt");
        assert_eq!(health_of(text), Some(80));
        // Older Intel Macs: MaxCapacity, which is in mAh there, 6900.
        let older = text.replace("\"AppleRawMaxCapacity\" = 7034\n", "");
        assert_ne!(older, text);
        assert_eq!(health_of(&older), Some(78));
    }

    #[test]
    fn health_is_unknown_without_capacities() {
        assert_eq!(health_of(include_str!("fixtures/ioreg-no-capacity.txt")), None);
        assert_eq!(health_of(""), None);
        let none = |_: &str| None;
        let design = |key: &str| (key == "DesignCapacity").then_some(5000);
        assert_eq!(health_percent(none, none), None);
        assert_eq!(
            health_percent(design, |k| (k == "NominalChargeCapacity").then_some(5200)),
            Some(100)
        );
        assert_eq!(health_percent(none, |k| (k == "NominalChargeCapacity").then_some(4450)), None);
    }
}
