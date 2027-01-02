//! `undust stats`: how busy the Mac is, the same numbers as in the menu bar.

use std::{error::Error, fmt::Write, thread};

use undust_core::{
    StatsSnapshot, SystemSampler,
    memory::{Pressure, format_memory},
};

use crate::{
    FIRST_LOOK, WatchArgs, json,
    table::{columns, size},
    watch,
};

pub fn run(args: &WatchArgs) -> Result<String, Box<dyn Error>> {
    let mut sampler = SystemSampler::new();
    sampler.sample();
    thread::sleep(FIRST_LOOK);
    if !args.watch {
        let snapshot = sampler.sample();
        return if args.json { json(&snapshot) } else { Ok(stats(&snapshot)) };
    }
    watch(args, || {
        let snapshot = sampler.sample();
        Ok(if args.json { serde_json::to_string(&snapshot)? + "\n" } else { stats(&snapshot) })
    })
}

fn stats(snapshot: &StatsSnapshot) -> String {
    let unknown = || ("unknown".to_string(), String::new());
    let cpu = snapshot.cpu.as_ref().map_or_else(unknown, |cpu| {
        let mut cores = String::from("cores:");
        for core in &cpu.cores_percent {
            let _ = write!(cores, " {core:.0}%");
        }
        (format!("{:.1}%", cpu.percent), cores)
    });
    let memory = snapshot.memory.as_ref();
    let pressure = memory.map_or_else(unknown, |memory| {
        let pressure = match memory.pressure {
            Some(Pressure::Normal) => "normal",
            Some(Pressure::Warning) => "high",
            Some(Pressure::Critical) => "critical",
            None => "unknown",
        };
        let available = memory.available_percent.map(|p| format!("{p}% available"));
        (pressure.into(), available.unwrap_or_default())
    });
    let used = memory.map_or_else(unknown, |memory| {
        let swap = memory.swap.map(|swap| format!(", swap {}", format_memory(swap.used_bytes)));
        let total = format_memory(memory.total_bytes);
        (format_memory(memory.used_bytes), format!("of {total}{}", swap.unwrap_or_default()))
    });
    let disk = snapshot.disk.as_ref().map_or_else(unknown, |disk| {
        let purgeable = disk
            .purgeable_bytes
            .map(|bytes| format!(", and macOS can make {} more", size(bytes)))
            .unwrap_or_default();
        (size(disk.free_bytes), format!("of {}{purgeable}", size(disk.total_bytes)))
    });
    let network = |rate: fn(&StatsSnapshot) -> Option<u64>| {
        rate(snapshot).map_or_else(unknown, |rate| (format!("{}/s", size(rate)), String::new()))
    };
    let rows = [
        ("CPU", cpu),
        ("Memory pressure", pressure),
        ("Memory used", used),
        ("Disk free", disk),
        ("Network in", network(|s| s.network.map(|n| n.received_per_second))),
        ("Network out", network(|s| s.network.map(|n| n.sent_per_second))),
    ];
    let mut out = String::new();
    columns(&mut out, &rows.map(|(name, (value, note))| vec![name.into(), value, note]));
    out
}
