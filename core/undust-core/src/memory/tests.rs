use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use super::{
    process::{Reading, Role, Usage, bundle, parse_procargs, program_name, role},
    sampler::Histories,
    vm::{VmPages, pressure_level},
    *,
};

const MB: u64 = 1 << 20;
const GB: u64 = 1 << 30;

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

/// An old process of the user, started by launchd.
fn process(pid: i32, path: &str) -> Reading {
    Reading {
        pid,
        parent: 1,
        started: pid as u64,
        age: secs(86_400),
        name: path.rsplit('/').next().unwrap().into(),
        path: Some(PathBuf::from(path)),
        usage: Some(Usage { footprint: 50 * MB, cpu: secs(10) }),
        role: Role::Other,
        owner: Some(501),
        foreground: false,
    }
}

fn child(pid: i32, parent: i32, path: &str) -> Reading {
    Reading { parent, ..process(pid, path) }
}

fn once(readings: &[Reading]) -> MemorySnapshot {
    Histories::default().record(secs(0), SystemMemory::default(), readings)
}

/// Samples every 10 seconds for `minutes`, and lets `change` set up each one.
fn watch(
    minutes: u64,
    mut readings: Vec<Reading>,
    change: impl Fn(f64, &mut [Reading]),
) -> MemorySnapshot {
    let age = readings[0].age;
    let mut histories = Histories::default();
    let mut last = None;
    for at in (0..=minutes * 60).step_by(10) {
        readings[0].age = age + secs(at);
        change(at as f64 / 60.0, &mut readings);
        last = Some(histories.record(secs(at), SystemMemory::default(), &readings));
    }
    last.unwrap()
}

fn kinds(snapshot: &MemorySnapshot) -> Vec<SuspectKind> {
    snapshot.suspects.iter().map(|s| s.kind).collect()
}

/// What `watch` says about one process with this memory use in MB over minutes.
fn growth(minutes: u64, age: Duration, megabytes: impl Fn(f64) -> f64) -> Option<Suspect> {
    let app = Reading { age, ..process(5, "/Applications/Big.app/Contents/MacOS/Big") };
    let snapshot = watch(minutes, vec![app], |minute, r| {
        r[0].usage.as_mut().unwrap().footprint = (megabytes(minute) * MB as f64) as u64;
    });
    snapshot.suspects.into_iter().next()
}

const OLD: Duration = Duration::from_secs(86_400);

#[test]
fn vm_counters_become_activity_monitor_terms() {
    let pages = VmPages {
        free: 1000,
        speculative: 200,
        active: 3000,
        inactive: 2900,
        wired: 1500,
        purgeable: 100,
        compressor: 700,
        external: 2000,
        internal: 4000,
    };
    let memory = SystemMemory::from_vm_pages(&pages, 16_384, 10_000 * 16_384);
    let pages = |n: u64| n * 16_384;
    assert_eq!(memory.app_bytes, pages(3900));
    assert_eq!(memory.cached_bytes, pages(2100));
    assert_eq!(memory.free_bytes, pages(800));
    assert_eq!(memory.used_bytes, pages(3900 + 1500 + 700));
    assert_eq!(memory.other_bytes, pages(1000));
    assert_eq!((memory.active_bytes, memory.inactive_bytes), (pages(3000), pages(2900)));
}

#[test]
fn odd_vm_counters_do_not_overflow() {
    let pages = VmPages { purgeable: 9, speculative: 9, ..Default::default() };
    let memory = SystemMemory::from_vm_pages(&pages, 4096, 0);
    assert_eq!((memory.app_bytes, memory.free_bytes, memory.other_bytes), (0, 0, 0));
}

#[test]
fn meminfo_is_parsed() {
    let text = "MemTotal:       16000 kB\nMemFree:         1000 kB\nMemAvailable:    1600 kB\n\
                Buffers:          500 kB\nCached:          3500 kB\nSwapCached:       100 kB\n\
                Active:          7000 kB\nActive(anon):    6000 kB\nInactive:        2000 kB\n\
                AnonPages:       8000 kB\nShmem:            500 kB\nSwapTotal:       4000 kB\n\
                SwapFree:        3000 kB\nHugePages_Total:       0\n";
    let kb = |n: u64| n * 1024;
    let memory = SystemMemory::from_meminfo(text).unwrap();
    assert_eq!(memory.app_bytes, kb(8500));
    assert_eq!(memory.cached_bytes, kb(3500));
    assert_eq!(memory.active_bytes, kb(7000));
    assert_eq!(memory.other_bytes, kb(16000 - 8500 - 3500 - 1000));
    assert_eq!(memory.available_percent, Some(10));
    assert_eq!(memory.pressure, Some(Pressure::Warning));
    assert_eq!(memory.swap, Some(Swap { total_bytes: kb(4000), used_bytes: kb(900) }));

    assert_eq!(SystemMemory::from_meminfo("MemFree: 5 kB"), None);
    let little = SystemMemory::from_meminfo("MemTotal: 5 kB").unwrap();
    assert_eq!((little.pressure, little.swap), (None, None), "unknown is not zero");
}

#[test]
fn unknown_pressure_levels_are_not_guessed() {
    assert_eq!([0, 1, 2, 3, 4].map(pressure_level), {
        use Pressure::*;
        [None, Some(Normal), Some(Warning), None, Some(Critical)]
    });
}

#[test]
fn sizes_match_activity_monitor() {
    let cases = [
        (0, "0 bytes"),
        (1023, "1023 bytes"),
        (512 * MB, "512 MB"),
        (GB - 1, "1.0 GB"),
        (16 * GB, "16.0 GB"),
    ];
    for (bytes, text) in cases {
        assert_eq!(format_memory(bytes), text);
    }
}

#[test]
fn procargs_are_split_and_the_environment_is_dropped() {
    let mut buffer = 3i32.to_ne_bytes().to_vec();
    buffer.extend(b"/usr/bin/node\0\0\0\0node\0\0--x=1\0SECRET=hunter2\0");
    assert_eq!(parse_procargs(&buffer).unwrap(), ["node", "", "--x=1"]);

    assert_eq!(parse_procargs(b"\x01"), None);
    assert_eq!(parse_procargs(&(-1i32).to_ne_bytes()), None);
    assert_eq!(parse_procargs(&[1, 0, 0, 0, b'a', 0, 0]), None);
}

#[test]
fn dev_servers_are_told_from_other_scripts() {
    let tool = |line: &str| {
        let args: Vec<String> = line.split(' ').map(String::from).collect();
        let name = args[0].rsplit('/').next().unwrap().to_ascii_lowercase();
        match role(&name, &args, || Some("/code/shop".into())) {
            Role::DevServer { tool, folder } => {
                assert_eq!(folder, Some("/code/shop".into()));
                Some(tool)
            }
            _ => None,
        }
    };
    for (line, expected) in [
        ("node /code/shop/node_modules/.bin/vite --port 3000", "vite"),
        ("node --require ./setup.js node_modules/vite/bin/vite.js", "vite"),
        ("node node_modules/.bin/next dev --turbo", "next"),
        ("bun run vite", "vite"),
        ("/opt/homebrew/bin/python3.12 -m http.server 8000", "http.server"),
        ("Python manage.py runserver", "manage.py"),
        ("python3 -X dev /code/.venv/bin/uvicorn app:app --reload", "uvicorn"),
        ("ruby bin/rails s", "rails"),
        ("php -S localhost:8000", "php"),
        ("php artisan serve", "artisan"),
    ] {
        assert_eq!(tool(line), Some(expected), "{line}");
    }
    for line in [
        "node",
        "node server.js",
        "node node_modules/.bin/vite build",
        "node node_modules/.bin/next build",
        "node node_modules/.bin/vitest",
        "node -e vite",
        "node tool.js serve",
        "npm run dev",
        "python3 -m pip install flask",
        "python3 -c serve",
        "ruby bin/rails console",
        "php -r vite",
    ] {
        assert_eq!(tool(line), None, "{line}");
    }
    let title = [String::from("next-server (v15.1.0)")];
    assert!(matches!(role("node", &title, || None), Role::DevServer { tool: "next", .. }));
}

#[test]
fn an_app_is_the_outermost_bundle() {
    let find = |path: &str| bundle(Path::new(path)).map(|p| p.to_str().unwrap().to_string());
    let slack = Some("/Applications/Slack.app".to_string());
    assert_eq!(find("/Applications/Slack.app/Contents/MacOS/Slack"), slack);
    assert_eq!(
        find(
            "/Applications/Slack.app/Contents/Frameworks/Slack Helper.app/Contents/MacOS/Slack Helper"
        ),
        slack
    );
    assert_eq!(
        find("/opt/Python.framework/Versions/3.12/Resources/Python.app/Contents/MacOS/Python"),
        None
    );
    assert_eq!(find("/usr/bin/node"), None);
    assert_eq!(find("/tmp/my.app/node"), None, "a folder with an odd name");
    assert_eq!(find("/tmp/tool.app"), None);
}

#[test]
fn version_numbers_are_not_names() {
    for (path, name) in [
        ("/usr/local/bin/node", "node"),
        ("/opt/homebrew/bin/python3.12", "python3.12"),
        ("/Users/a/.local/share/claude/versions/2.1.325", "claude"),
        ("/1/2", "2"),
        ("/bin/7z", "7z"),
    ] {
        assert_eq!(program_name(Path::new(path)).as_deref(), Some(name));
    }
}

#[test]
fn processes_count_for_the_app_that_started_them() {
    let snapshot = once(&[
        process(1, "/sbin/launchd"),
        process(10, "/Applications/Slack.app/Contents/MacOS/Slack"),
        child(11, 10, "/Applications/Slack.app/Contents/Frameworks/H.app/Contents/MacOS/H"),
        process(20, "/System/Applications/Utilities/Terminal.app/Contents/MacOS/Terminal"),
        // Runs as root, so its memory is unknown, but it links the two.
        Reading { usage: None, ..child(21, 20, "/usr/bin/login") },
        child(22, 21, "/bin/zsh"),
        child(23, 22, "/usr/local/bin/node"),
        process(30, "/usr/local/bin/node"),
        process(31, "/usr/local/bin/node"),
    ]);
    let apps: Vec<_> = snapshot.apps.iter().map(|a| (a.name.as_str(), a.processes)).collect();
    assert_eq!(apps, [("Terminal", 3), ("Slack", 2), ("node", 2), ("launchd", 1)]);
    assert_eq!(snapshot.apps[0].footprint_bytes, 150 * MB);
    assert_eq!(snapshot.apps[1].bundle_path, Some("/Applications/Slack.app".into()));
    assert_eq!(snapshot.processes.len(), 8);
    assert_eq!(snapshot.unreadable_processes, 1);
}

#[test]
fn a_circle_of_parents_ends() {
    let snapshot = once(&[child(5, 6, "/bin/a"), child(6, 5, "/bin/b"), child(7, 7, "/bin/c")]);
    assert_eq!(snapshot.processes.len(), 3);
}

#[test]
fn processor_use_needs_two_samples_of_the_same_process() {
    let mut histories = Histories::default();
    let mut record = |at: u64, started: u64, cpu_ms: u64| {
        let usage = Some(Usage { footprint: MB, cpu: Duration::from_millis(cpu_ms) });
        let r = Reading { started, usage, ..process(5, "/bin/a") };
        histories.record(secs(at), SystemMemory::default(), &[r]).processes[0].cpu_percent
    };
    assert_eq!(record(0, 1, 5000), None);
    assert_eq!(record(2, 1, 6000), Some(50.0));
    assert_eq!(record(4, 1, 5000), Some(0.0), "never negative");
    assert_eq!(record(6, 2, 0), None, "a new process with a reused pid");
}

#[test]
fn steady_growth_is_suspicious() {
    let leak = growth(20, OLD, |minute| 500.0 + minute * 20.0).unwrap();
    assert_eq!(leak.kind, SuspectKind::Growing);
    assert_eq!((leak.pid, leak.app.as_str()), (5, "Big"));
    assert_eq!(leak.footprint_bytes, 900 * MB);
    assert_eq!(leak.reason, "Grew steadily from 500 MB to 900 MB in 20 min.");

    // Garbage collection hides it in single samples, but not in the floor.
    let zigzag = |minute: f64| 500.0 + minute * 20.0 + (minute * 6.0) % 5.0 * 40.0;
    assert!(growth(30, OLD, zigzag).is_some());
    // Flat for most of the hour, then it starts.
    assert!(growth(60, OLD, |minute| 500.0 + (minute - 45.0).max(0.0) * 30.0).is_some());
    // Slow, but over an hour it shows.
    assert!(growth(60, OLD, |minute| 500.0 + minute * 3.0).is_some());
}

#[test]
fn other_growth_is_not() {
    let harmless: [(&str, &dyn Fn(f64) -> f64); 6] = [
        ("flat", &|_| 5000.0),
        ("noise", &|minute| 500.0 + (minute * 6.0) % 7.0 * 100.0),
        ("a document was opened", &|minute| if minute < 15.0 { 500.0 } else { 1500.0 }),
        ("shrinks", &|minute| 5000.0 - minute * 50.0),
        ("too little", &|minute| 500.0 + minute),
        ("little for its size", &|minute| 20_000.0 + minute * 20.0),
    ];
    for (what, megabytes) in harmless {
        assert_eq!(growth(30, OLD, megabytes), None, "{what}");
    }
    let leak = |minute: f64| 500.0 + minute * 50.0;
    assert_eq!(growth(9, OLD, leak), None, "not watched for long enough");
    assert_eq!(growth(11, secs(0), leak), None, "still starting");
    assert!(growth(13, secs(0), leak).is_some());
}

#[test]
fn growth_across_a_gap_is_unknown() {
    let mut histories = Histories::default();
    let mut last = None;
    for (at, footprint) in [(0, 500), (30, 510), (1800, 900), (1830, 910)] {
        let usage = Some(Usage { footprint: footprint * MB, cpu: secs(0) });
        let r = Reading { usage, ..process(5, "/bin/a") };
        last = Some(histories.record(secs(at), SystemMemory::default(), &[r]));
    }
    assert_eq!(last.unwrap().suspects, []);
}

const HELPER: &str = "/Applications/Chat.app/Contents/Frameworks/Chat Helper.app/Contents/MacOS/H";

#[test]
fn a_helper_without_its_app_is_an_orphan() {
    let snapshot = once(&[process(5, HELPER), child(6, 5, "/bin/sh")]);
    assert_eq!(kinds(&snapshot), [SuspectKind::OrphanedHelper]);
    assert_eq!(snapshot.suspects[0].footprint_bytes, 100 * MB, "with what it started");
    assert!(snapshot.suspects[0].reason.starts_with("Chat is not running"));
}

#[test]
fn other_helpers_are_not_orphans() {
    let app = "/Applications/Chat.app/Contents";
    let cases: Vec<(&str, Vec<Reading>)> = vec![
        ("the app runs", vec![process(5, HELPER), process(6, &format!("{app}/MacOS/Chat"))]),
        (
            "the app runs as another user",
            vec![
                process(5, HELPER),
                Reading { usage: None, ..process(6, &format!("{app}/MacOS/Chat")) },
            ],
        ),
        ("its parent lives", vec![child(5, 9, HELPER), process(9, "/bin/sh")]),
        ("it only just lost its app", vec![Reading { age: secs(5), ..process(5, HELPER) }]),
        ("a login item", vec![process(5, &format!("{app}/Library/LoginItems/L.app/Contents/L"))]),
        ("an extension", vec![process(5, &format!("{app}/PlugIns/S.appex/Contents/MacOS/S"))]),
        ("a service", vec![process(5, &format!("{app}/Frameworks/K.framework/X.xpc/X"))]),
        ("an updater", vec![process(5, &format!("{app}/Frameworks/Sparkle/Autoupdate"))]),
        ("part of macOS", vec![process(5, "/System/Applications/A.app/Contents/Resources/x")]),
        ("a main program", vec![process(5, &format!("{app}/MacOS/Chat"))]),
        ("not in an app", vec![process(5, "/usr/local/bin/helper")]),
    ];
    for (what, readings) in cases {
        assert_eq!(once(&readings).suspects, [], "{what}");
    }
}

fn dev_server() -> Vec<Reading> {
    let role = Role::DevServer { tool: "vite", folder: Some("/code/shop".into()) };
    vec![
        Reading { role: role.clone(), ..process(5, "/usr/local/bin/node") },
        Reading { role, ..child(6, 5, "/usr/local/bin/node") },
        child(7, 6, "/code/shop/node_modules/esbuild/bin/esbuild"),
    ]
}

fn use_cpu(reading: &mut Reading, share: f64) {
    reading.usage.as_mut().unwrap().cpu += secs(10).mul_f64(share);
}

#[test]
fn a_dev_server_that_does_nothing_is_reported_once() {
    // It still wakes up now and then.
    let snapshot = watch(12, dev_server(), |_, r| use_cpu(&mut r[0], 0.002));
    assert_eq!(kinds(&snapshot), [SuspectKind::IdleDevServer]);
    let server = &snapshot.suspects[0];
    assert_eq!((server.pid, server.name.as_str()), (5, "vite"));
    assert_eq!(server.footprint_bytes, 150 * MB);
    assert_eq!(
        server.reason,
        "A development server in /code/shop that has done nothing for 12 min or more."
    );
}

#[test]
fn a_dev_server_in_use_is_not() {
    type Change<'a> = &'a dyn Fn(f64, &mut [Reading]);
    let cases: [(&str, u64, Change); 4] = [
        ("busy", 12, &|_, r| use_cpu(&mut r[0], 0.2)),
        ("busy worker", 12, &|_, r| use_cpu(&mut r[2], 0.2)),
        ("busy a moment ago", 12, &|minute, r| {
            if minute > 9.0 && minute < 9.5 {
                use_cpu(&mut r[0], 0.5)
            }
        }),
        ("not watched for long enough", 4, &|_, _| {}),
    ];
    for (what, minutes, change) in cases {
        assert_eq!(watch(minutes, dev_server(), change).suspects, [], "{what}");
    }
    // The same, but it is not a server.
    let snapshot = watch(12, vec![process(5, "/usr/local/bin/node")], |_, _| {});
    assert_eq!(snapshot.suspects, []);
}

#[test]
fn booted_simulators_are_counted_with_everything_in_them() {
    let args = ["launchd_sim", "/Users/a/Library/Developer/CoreSimulator/Devices/ABC-1/data/x"];
    let role = role("launchd_sim", &args.map(String::from), || None);
    assert_eq!(role, Role::Simulator { device: "ABC-1".into() });
    let mut readings = vec![
        Reading { role, ..process(5, "/Library/Developer/CoreSimulator/launchd_sim") },
        child(6, 5, "/Library/Developer/Runtime/SpringBoard.app/SpringBoard"),
    ];
    let snapshot = once(&readings);
    assert_eq!(kinds(&snapshot), [SuspectKind::BootedSimulator]);
    assert_eq!(snapshot.suspects[0].footprint_bytes, 100 * MB);
    assert_eq!(
        snapshot.suspects[0].reason,
        "Device ABC-1 is booted and runs 2 processes. The Simulator app is not open."
    );
    assert_eq!(
        (snapshot.apps[0].name.as_str(), snapshot.apps[0].processes),
        ("Simulated device", 2)
    );

    readings.push(process(9, "/Applications/Xcode.app/Contents/Developer/Applications/Simulator.app/Contents/MacOS/Simulator"));
    let snapshot = once(&readings);
    assert!(!snapshot.suspects[0].reason.contains("not open"), "{:?}", snapshot.suspects);
}

/// Reads this machine, on macOS and on Linux.
#[test]
fn real_numbers_make_sense() {
    let mut sampler = Sampler::new();
    let before = sampler.sample().unwrap();
    let s = &before.system;
    assert!(s.total_bytes > GB / 4, "{s:?}");
    for part in [s.used_bytes, s.cached_bytes, s.free_bytes, s.active_bytes, s.inactive_bytes] {
        assert!(part > 0 && part < s.total_bytes, "{s:?}");
    }
    let sum = s.used_bytes + s.cached_bytes + s.free_bytes + s.other_bytes;
    assert!(sum.abs_diff(s.total_bytes) < s.total_bytes / 20, "{s:?}");
    assert!(s.pressure.is_some() && s.available_percent.is_some(), "{s:?}");
    let swap = s.swap.unwrap();
    assert!(swap.used_bytes <= swap.total_bytes, "{s:?}");

    let me = |snapshot: &MemorySnapshot| {
        let pid = std::process::id() as i32;
        snapshot.processes.iter().find(|p| p.pid == pid).unwrap().clone()
    };
    let old = me(&before);
    assert!(old.footprint_bytes > 0 && old.cpu_percent.is_none());
    assert_eq!(old.parent_pid, std::os::unix::process::parent_id() as i32);
    let exe = std::env::current_exe().unwrap();
    assert_eq!(old.name, exe.file_name().unwrap().to_str().unwrap());

    // Not zeros, which the system would not have to store.
    let block = vec![7u8; 64 * MB as usize];
    let start = std::time::Instant::now();
    while start.elapsed() < Duration::from_millis(500) {
        std::hint::black_box(&block);
    }
    let after = sampler.sample().unwrap();
    let new = me(&after);
    drop(block);
    assert!(new.footprint_bytes > old.footprint_bytes + 50 * MB, "{old:?} {new:?}");
    // Other tests run at the same time. Wrong units would be off by 40 times.
    let cpu = new.cpu_percent.unwrap();
    assert!(cpu > 10.0 && cpu < 100.0 * 256.0, "{cpu}");
    assert_eq!(after.apps.iter().map(|a| a.processes).sum::<usize>(), after.processes.len());
}
