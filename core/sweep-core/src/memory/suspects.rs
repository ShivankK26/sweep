//! Processes that may be wasting memory. Each is a hint with the evidence for it,
//! and an action on one has to check again.

use std::{cmp::Reverse, path::Path, time::Duration};

use super::{
    Suspect, SuspectKind, format_memory,
    process::{Reading, Role, Table, bundle, bundle_name},
    sampler::{Histories, History, Point, SPACING},
};

const MINUTE: Duration = Duration::from_secs(60);

/// Shortest time over which growth counts.
const GROWTH_WINDOW: Duration = Duration::from_secs(10 * 60);
/// The window is cut into this many parts, and the lowest value of each part has
/// to be higher than that of the part before. Lowest, because programs with a
/// garbage collector go up and down all the time; what never comes back is the
/// floor.
const GROWTH_PARTS: usize = 5;
const MIN_GROWTH: u64 = 100 << 20;
/// Growth in percent of where it started, so big programs need to grow more.
const MIN_GROWTH_PERCENT: u64 = 10;
/// Programs fill up while they start, so the first minutes do not count.
const WARM_UP: Duration = Duration::from_secs(2 * 60);

/// How long a server has to do nothing.
const IDLE_WINDOW: Duration = Duration::from_secs(5 * 60);
/// Watching files for changes takes a little time even when nothing changes.
const IDLE_CPU: f64 = 0.01;

/// An app that is just quitting may take its helpers down a moment later.
const HELPER_AGE: Duration = Duration::from_secs(2 * 60);

pub fn find(table: &Table, histories: &Histories) -> Vec<Suspect> {
    let mut found: Vec<Suspect> = table
        .readings()
        .filter(|r| r.usage.is_some())
        .flat_map(|r| {
            [
                growing(r, histories),
                orphaned_helper(r, table),
                idle_dev_server(r, table, histories),
                booted_simulator(r, table),
            ]
        })
        .flatten()
        .map(|(kind, reading, footprint_bytes, reason)| Suspect {
            kind,
            pid: reading.pid,
            name: match &reading.role {
                Role::DevServer { tool, .. } => (*tool).into(),
                Role::Simulator { .. } => "Simulated device".into(),
                Role::Other => reading.name.clone(),
            },
            app: table.app(reading).name(),
            footprint_bytes,
            reason,
            started: reading.started,
            idle: family_idle(reading, table, histories),
        })
        .collect();
    found.sort_by_key(|s| (Reverse(s.footprint_bytes), s.pid, s.kind as u8));
    found
}

type Hint<'a> = (SuspectKind, &'a Reading, u64, String);

fn growing<'a>(r: &'a Reading, histories: &Histories) -> Option<Hint<'a>> {
    let history = histories.get(r)?;
    let now = history.latest;
    // When it was `WARM_UP` old, on the clock of the history.
    let settled = (now.at + WARM_UP).saturating_sub(r.age);
    let points: Vec<Point> = history.points().filter(|p| p.at >= settled).collect();
    let recent = points.partition_point(|p| p.at + GROWTH_WINDOW + SPACING < now.at);
    // The whole hour shows slow leaks, the last minutes one that just began.
    let (from, over) =
        steady_growth(&points, now).or_else(|| steady_growth(&points[recent..], now))?;
    let reason = format!(
        "Grew steadily from {} to {} in {}.",
        format_memory(from),
        format_memory(now.usage.footprint),
        duration(over)
    );
    Some((SuspectKind::Growing, r, now.usage.footprint, reason))
}

/// Where the growth started and how long ago, if it is steady and large enough.
fn steady_growth(points: &[Point], now: Point) -> Option<(u64, Duration)> {
    let first = *points.first()?;
    let window = now.at.checked_sub(first.at).filter(|&w| w >= GROWTH_WINDOW)?;
    let mut floors = [None::<u64>; GROWTH_PARTS];
    for p in points.iter().chain([&now]) {
        let part = (p.at - first.at).as_nanos() * GROWTH_PARTS as u128 / window.as_nanos();
        let floor = &mut floors[(part as usize).min(GROWTH_PARTS - 1)];
        *floor = Some(floor.map_or(p.usage.footprint, |f| f.min(p.usage.footprint)));
    }
    // A part without points means that nobody looked, so nothing is known.
    let floors: Vec<u64> = floors.into_iter().collect::<Option<_>>()?;
    let (lowest, highest) = (floors[0], floors[GROWTH_PARTS - 1]);
    let growth = highest.checked_sub(lowest)?;
    if growth < MIN_GROWTH.max(lowest / 100 * MIN_GROWTH_PERCENT) {
        return None;
    }
    // One big jump with next to nothing around it is a document, not a leak.
    let step = growth / (GROWTH_PARTS as u64 * 4);
    floors.windows(2).all(|pair| pair[1] >= pair[0] + step.max(1)).then_some((lowest, window))
}

/// A helper is a program in one of these folders of an app. Programs elsewhere in
/// an app, such as login items, extensions and XPC services, are started by macOS
/// and meant to run without it.
const HELPER_FOLDERS: [&str; 3] = ["Frameworks", "Helpers", "Resources"];

fn orphaned_helper<'a>(r: &'a Reading, table: &Table<'a>) -> Option<Hint<'a>> {
    let path = r.path.as_deref()?;
    let app = bundle(path)?;
    if r.parent != 1 || r.age < HELPER_AGE || !is_helper(path, app) {
        return None;
    }
    let programs = app.join("Contents/MacOS");
    if table.readings().any(|other| other.path.as_ref().is_some_and(|p| p.starts_with(&programs))) {
        return None;
    }
    let reason = format!(
        "{} is not running, but this helper still is. A few apps do that on purpose.",
        bundle_name(app)
    );
    Some((SuspectKind::OrphanedHelper, r, table.family_footprint(r), reason))
}

fn is_helper(path: &Path, app: &Path) -> bool {
    let Ok(inside) = path.strip_prefix(app.join("Contents")) else { return false };
    let mut folders = inside.iter().map(|part| part.to_string_lossy());
    folders.next().is_some_and(|first| HELPER_FOLDERS.contains(&&*first))
        && !app.starts_with("/System")
        && !inside.iter().map(|part| part.to_string_lossy().to_ascii_lowercase()).any(|part| {
            // Updaters replace an app while it is closed.
            part.ends_with(".xpc") || part.ends_with(".appex") || part.contains("update")
        })
}

fn idle_dev_server<'a>(
    r: &'a Reading,
    table: &Table<'a>,
    histories: &Histories,
) -> Option<Hint<'a>> {
    let Role::DevServer { folder, .. } = &r.role else { return None };
    // Many of these start themselves a second time. One line is enough.
    if table.ancestors(r).any(|a| matches!(a.role, Role::DevServer { .. })) {
        return None;
    }
    let idle = family_idle(r, table, histories);
    if idle < IDLE_WINDOW {
        return None;
    }
    let place = folder.as_ref().map(|f| format!(" in {}", f.display())).unwrap_or_default();
    let reason = format!(
        "A development server{place} that has done nothing for {} or more.",
        duration(idle)
    );
    Some((SuspectKind::IdleDevServer, r, table.family_footprint(r), reason))
}

/// How long the process and everything it started have done nothing. One that is new
/// or cannot be read counts as activity.
fn family_idle<'a>(r: &'a Reading, table: &Table<'a>, histories: &Histories) -> Duration {
    let family = table.family(r);
    let idle = |member: &Reading| histories.get(member).map_or(Duration::ZERO, idle_time);
    family.into_iter().map(idle).min().unwrap_or(Duration::ZERO)
}

/// How long the process has used next to no processor time, as far as is known.
fn idle_time(history: &History) -> Duration {
    let mut since = history.latest;
    for p in history.points().rev() {
        let used = since.usage.cpu.saturating_sub(p.usage.cpu);
        // The newest point may be only a moment old. Without the lower limit,
        // one blink in that moment would look like a busy process.
        let window = (since.at - p.at).max(SPACING);
        if used > window.mul_f64(IDLE_CPU) {
            break;
        }
        since = p;
    }
    history.latest.at - since.at
}

fn booted_simulator<'a>(r: &'a Reading, table: &Table<'a>) -> Option<Hint<'a>> {
    let Role::Simulator { device } = &r.role else { return None };
    let window_open = table.readings().any(|other| {
        // Inside Xcode.app, so `bundle` would say Xcode.
        other.path.as_ref().is_some_and(|p| p.ends_with("Simulator.app/Contents/MacOS/Simulator"))
    });
    let reason = format!(
        "Device {device} is booted and runs {} processes.{}",
        table.family(r).len(),
        if window_open { "" } else { " The Simulator app is not open." }
    );
    Some((SuspectKind::BootedSimulator, r, table.family_footprint(r), reason))
}

fn duration(time: Duration) -> String {
    match time.as_secs() / MINUTE.as_secs() {
        m @ 0..120 => format!("{m} min"),
        m => format!("{} h", m / 60),
    }
}
