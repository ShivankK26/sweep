//! The screens, drawn into a buffer and compared with `snapshots/`. To accept a change,
//! run the tests with `UNDUST_UPDATE_SNAPSHOTS=1` and read the diff.
#![allow(clippy::disallowed_methods)]

use std::{fs, path::PathBuf};

use ratatui::{Terminal, backend::TestBackend, crossterm::event::KeyCode};
use undust_core::{
    StatsSnapshot, Tier,
    memory::{Pressure, ProcessMemory, Swap, SystemMemory},
    stats::{Battery, BatteryState, CpuUse, DiskIo, DiskSpace, LoadAverage, Machine, NetworkUse},
};

use super::{
    Look,
    app::{App, Busy, Effect, Screen, TextView},
    jobs::{Done, Held, Job, Msg},
    pick::{Mode, PickList, Row},
    press,
    status::{self, Health, History, Status},
};

const PLAIN: Look = Look { color: false };

fn render(app: &App) -> String {
    render_at(app, 80, 20)
}

fn render_at(app: &App, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| app.draw(frame)).unwrap();
    let buffer = terminal.backend().buffer();
    let mut out = String::new();
    for y in 0..buffer.area.height {
        let line: String =
            (0..buffer.area.width).map(|x| buffer[(x, y)].symbol().to_string()).collect();
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

fn snapshot(name: &str, app: &App) {
    snapshot_at(name, app, 80, 20);
}

fn snapshot_at(name: &str, app: &App, width: u16, height: u16) {
    let actual = render_at(app, width, height);
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("src/tui/snapshots/{name}.txt"));
    if std::env::var_os("UNDUST_UPDATE_SNAPSHOTS").is_some() {
        fs::write(&path, &actual).unwrap();
        return;
    }
    let expected = fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("{} is missing, see the top of tests.rs", path.display()));
    assert_eq!(actual, expected, "the screen '{name}' changed, see the top of tests.rs");
}

fn rows() -> Vec<Row> {
    let row = |path: &str, tier, offered, bytes| {
        Row::new(path.into(), path.into(), Some(tier), offered)
            .detail("Example")
            .bytes(Some(bytes))
            .checked(tier == Tier::Safest)
    };
    vec![
        row("~/Library/Caches/com.example.app", Tier::Safest, true, 120_000_000),
        row("~/Library/Logs/Example", Tier::Safest, true, 3_000_000),
        row("~/Library/Developer/Xcode/DerivedData", Tier::CheckFirst, true, 4_500_000_000),
        row("~/Library/Caches/com.example.busy", Tier::CheckFirst, false, 9_000_000)
            .detail("Example · stays: in use: Example"),
        row("~/Library/Mobile Documents/backup", Tier::Personal, true, 2_000_000_000),
        row("~/Library/Keychains", Tier::Keep, true, 1_000_000),
    ]
}

fn picking() -> App {
    let pick = PickList::new("Clean", Mode::Many, rows()).note("Tier 1 is checked for you.");
    App::with_list(PLAIN, pick, Held::Optimize)
}

fn chosen(app: &App) -> Vec<String> {
    match &app.screen {
        Screen::Pick(pick) | Screen::Confirm(pick) => {
            pick.chosen().iter().map(|row| row.key.clone()).collect()
        }
        _ => panic!("not a list"),
    }
}

#[test]
fn tiers_3_and_4_can_never_be_checked() {
    for tier in [Tier::Personal, Tier::Keep] {
        let row = Row::new("x".into(), "x".into(), Some(tier), true).checked(true).fixed();
        assert!(!row.is_checkable() && !row.is_checked(), "{tier:?}");
    }
    let mut app = picking();
    // Everything, row by row, then all at once, twice.
    for _ in 0..6 {
        press(&mut app, KeyCode::Char(' '));
        press(&mut app, KeyCode::Down);
    }
    press(&mut app, KeyCode::Char('a'));
    press(&mut app, KeyCode::Char('a'));
    press(&mut app, KeyCode::Char('a'));
    let mut keys = chosen(&app);
    keys.sort();
    assert_eq!(
        keys,
        [
            "~/Library/Caches/com.example.app",
            "~/Library/Developer/Xcode/DerivedData",
            "~/Library/Logs/Example"
        ]
    );
    let Screen::Pick(pick) = &app.screen else { panic!() };
    for row in pick.rows() {
        let actionable = row.tier.is_some_and(Tier::is_actionable);
        assert!(!row.is_checked() || actionable, "{}", row.label);
    }
}

#[test]
fn a_refused_row_says_why() {
    let mut app = picking();
    press(&mut app, KeyCode::End);
    press(&mut app, KeyCode::Char(' '));
    snapshot("pick-refused", &app);
}

#[test]
fn nothing_moves_without_a_yes() {
    let mut app = picking();
    snapshot("pick", &app);
    assert!(matches!(press(&mut app, KeyCode::Enter), Effect::None));
    assert!(matches!(app.screen, Screen::Confirm(_)));
    snapshot("confirm", &app);
    for key in [KeyCode::Enter, KeyCode::Char(' '), KeyCode::Char('x'), KeyCode::Char('a')] {
        assert!(matches!(press(&mut app, key), Effect::None), "{key:?}");
    }
    assert!(matches!(press(&mut app, KeyCode::Char('n')), Effect::None));
    assert!(matches!(app.screen, Screen::Pick(_)));
    press(&mut app, KeyCode::Enter);
    match press(&mut app, KeyCode::Char('y')) {
        Effect::InTerminal(Job::Apply(Held::Optimize, keys, _)) => {
            assert_eq!(keys, ["~/Library/Caches/com.example.app", "~/Library/Logs/Example"]);
        }
        _ => panic!("y did not apply"),
    }
    // A move cannot be left halfway.
    press(&mut app, KeyCode::Esc);
    assert!(matches!(app.screen, Screen::Busy(_)));
    // Once is all.
    assert!(matches!(press(&mut app, KeyCode::Char('y')), Effect::None));
}

#[test]
fn nothing_checked_is_no_review() {
    let pick = PickList::new("Purge", Mode::Many, rows()[2..].to_vec());
    let mut app = App::with_list(PLAIN, pick, Held::Optimize);
    press(&mut app, KeyCode::Enter);
    assert!(matches!(app.screen, Screen::Pick(_)));
    snapshot("pick-nothing", &app);
}

#[test]
fn menu() {
    let mut app = App::new(PLAIN);
    snapshot("menu", &app);
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Down);
    snapshot("menu-uninstall", &app);
    assert!(matches!(press(&mut app, KeyCode::Char('q')), Effect::Quit));
    let mut app = App::new(PLAIN);
    assert!(matches!(press(&mut app, KeyCode::Char('6')), Effect::Start(Job::Report)));
    assert!(matches!(app.screen, Screen::Busy(_)));
    assert!(matches!(press(&mut app, KeyCode::Char('q')), Effect::None), "busy ignores keys");
    // Leaving a look drops what it finds later.
    press(&mut app, KeyCode::Esc);
    assert!(matches!(app.screen, Screen::Menu));
    app.receive(0, Msg::Failed("late".into()));
    assert!(matches!(app.screen, Screen::Menu));
}

#[test]
fn choosing_an_app() {
    let rows = vec![
        Row::new("0".into(), "Example".into(), None, true).detail("2.1"),
        Row::new("1".into(), "Safari".into(), None, false).detail("made by Apple, stays"),
    ];
    let pick = PickList::new("Uninstall", Mode::One, rows).note("Choose an app.");
    let mut app = App::with_list(PLAIN, pick, Held::Optimize);
    snapshot("pick-app", &app);
    press(&mut app, KeyCode::Down);
    assert!(matches!(press(&mut app, KeyCode::Enter), Effect::None), "Safari stays");
}

#[test]
fn busy() {
    let mut app = App::new(PLAIN);
    let busy = Busy { ticks: 1, ..Busy::new_for_test("Clean", "Looking") };
    app.screen = Screen::Busy(busy);
    snapshot("busy", &app);
}

#[test]
fn done() {
    let mut app = App::new(PLAIN);
    app.screen = Screen::Done(Done {
        title: "Clean".into(),
        moved: 2,
        moved_bytes: 123_000_000,
        to_trash: true,
        lines: Vec::new(),
        stayed: vec!["~/Library/Caches/com.example.busy: in use: Example".into()],
    });
    snapshot("done", &app);
    assert!(matches!(press(&mut app, KeyCode::Enter), Effect::None));
    assert!(matches!(app.screen, Screen::Menu));
}

#[test]
fn failed() {
    let mut app = App::new(PLAIN);
    app.screen = Screen::Failed("$HOME is not set".into());
    snapshot("failed", &app);
}

#[test]
fn text() {
    let mut app = App::new(PLAIN);
    let text: String = (1..=40).map(|n| format!("\x1b[1mline {n}\x1b[0m\n")).collect();
    app.screen = Screen::Text(TextView::new("Report", &text));
    press(&mut app, KeyCode::PageDown);
    snapshot("text", &app);
    press(&mut app, KeyCode::End);
    press(&mut app, KeyCode::Up);
    let Screen::Text(view) = &app.screen else { panic!() };
    assert!(view.scroll < 40, "End and then Up scrolls at once");
}

fn status() -> Status {
    let process = |pid, name: &str, cpu, bytes| ProcessMemory {
        pid,
        parent_pid: 1,
        name: name.into(),
        app: name.into(),
        footprint_bytes: bytes,
        cpu_percent: Some(cpu),
    };
    Status {
        stats: StatsSnapshot {
            report_version: 1,
            interval_ms: Some(2000),
            cpu: Some(CpuUse { percent: 37.5, cores_percent: vec![50.0, 25.0] }),
            memory: Some(SystemMemory {
                total_bytes: 16 << 30,
                used_bytes: 12 << 30,
                cached_bytes: 2 << 30,
                free_bytes: 1 << 30,
                pressure: Some(Pressure::Normal),
                swap: Some(Swap { total_bytes: 2 << 30, used_bytes: 512 << 20 }),
                ..Default::default()
            }),
            disk: Some(DiskSpace {
                total_bytes: 500_000_000_000,
                free_bytes: 50_000_000_000,
                purgeable_bytes: None,
            }),
            network: Some(NetworkUse { received_per_second: 1_200_000, sent_per_second: 34_000 }),
            load: Some(LoadAverage { one: 2.5, five: 1.75, fifteen: 1.0 }),
            disk_io: Some(DiskIo { read_per_second: 18_000_000, written_per_second: 400_000 }),
        },
        machine: Machine {
            model: Some("MacBook Pro".into()),
            performance_cores: Some(1),
            efficiency_cores: Some(1),
            filesystem: Some("APFS".into()),
        },
        health: Health { score: 93, reason: "all good".into() },
        battery: Some(Battery {
            percent: 81,
            state: BatteryState::Discharging,
            minutes_left: Some(222),
            health_percent: Some(89),
            cycle_count: Some(604),
            adapter_watts: None,
        }),
        top_processes: vec![
            process(512, "Safari", 22.5, 900 << 20),
            process(513, "Safari", 4.0, 100 << 20),
            process(77, "WindowServer", 9.0, 300 << 20),
        ],
        history: History {
            cpu: [10.0, 20.0, 80.0, 37.5].into(),
            received: [0, 600_000, 1_200_000].into(),
            sent: [34_000, 34_000, 34_000].into(),
        },
    }
}

#[test]
fn status_screen() {
    let mut app = App::new(PLAIN);
    app.screen = Screen::Status(Some(Box::new(status())));
    snapshot("status", &app);
    snapshot_at("status-80x24", &app, 80, 24);
    snapshot_at("status-120x40", &app, 120, 40);
    app.screen = Screen::Status(None);
    snapshot("status-first", &app);
}

/// Charging on a power adapter, as on a Mac whose battery health cannot be read.
fn charging() -> Status {
    let mut status = status();
    status.battery = Some(Battery {
        percent: 48,
        state: BatteryState::Charging,
        minutes_left: Some(112),
        health_percent: None,
        cycle_count: Some(412),
        adapter_watts: Some(140),
    });
    status
}

#[test]
fn status_charging_fits_at_100_columns() {
    let mut app = App::new(PLAIN);
    app.screen = Screen::Status(Some(Box::new(charging())));
    snapshot_at("status-100x30-charging", &app, 100, 30);
    for width in [80, 100, 105, 120] {
        let screen = render_at(&app, width, 30);
        assert!(screen.contains("Status Charging · 1:52 to full · 140 W"), "{width}:\n{screen}");
        assert!(screen.contains("Health unknown · 412 cycles"), "{width}:\n{screen}");
    }
}

#[test]
fn status_text() {
    let text = status::plain(&status());
    assert_eq!(
        text,
        "Health 93 · all good\n\
         MacBook Pro · 2 cores (1P+1E) · RAM 16.0 GB · Disk 500.0 GB\n\
         CPU\n\
         \x20 Total  ██████░░░░░░░░░░   37.5%\n\
         \x20 Core1  ████████░░░░░░░░   50.0%\n\
         \x20 Core2  ████░░░░░░░░░░░░   25.0%\n\
         \x20 Load   2.50 / 1.75 / 1.00 · 1P+1E\n\
         \x20 Trend              ▂▂▆▃  last minute\n\
         Memory\n\
         \x20 Avail  ████░░░░░░░░░░░░  4.0 of 16.0 GB\n\
         \x20 Used   ████████████░░░░  12.0 GB · 75%\n\
         \x20 Cached ██░░░░░░░░░░░░░░  2.0 GB · 12%\n\
         \x20 Swap   ████░░░░░░░░░░░░  0.5 of 2.0 GB\n\
         \x20 Status pressure normal\n\
         Disk\n\
         \x20 Used   ██████████████░░  90% · 450.0 GB\n\
         \x20 Free   50.0 GB of 500.0 GB · APFS\n\
         \x20 I/O    R 18.0 MB/s · W 400.0 kB/s\n\
         Power\n\
         \x20 Level  ████████████░░░░   81.0%\n\
         \x20 Health ██████████████░░  89% · Normal\n\
         \x20 Cycles 604\n\
         \x20 Status On battery · 3:42 left\n\
         Processes\n\
         \x20 #1 Safari ×2     ▮▯▯▯▯   26.5%  1000 MB\n\
         \x20 #2 WindowServer  ▯▯▯▯▯    9.0%   300 MB\n\
         Network\n\
         \x20 Down                ▁▄▇  1.2 MB/s\n\
         \x20 Up                  ▃▃▃  34.0 kB/s\n"
    );
    let json: serde_json::Value = serde_json::to_value(status()).unwrap();
    assert_eq!(json["report_version"], 1);
    assert_eq!(json["battery"]["state"], "discharging");
    assert_eq!(json["top_processes"][0]["name"], "Safari");
    assert_eq!(json["disk"]["free_bytes"], 50_000_000_000u64);
    assert!(json.get("history").is_none());
    assert_eq!(json["machine"]["filesystem"], "APFS");
    assert_eq!(json["health"]["score"], 93);
    assert_eq!(json["battery"]["cycle_count"], 604);
    assert_eq!(json["load"]["one"], 2.5);
    assert_eq!(json["disk_io"]["read_per_second"], 18_000_000);
}

#[test]
fn health_loses_points_for_what_is_wrong() {
    let base = status();
    let score = |status: &Status| {
        status::health(&status.stats, status.battery.as_ref(), &status.top_processes)
    };
    // Little processor use, no pressure, 0.5 GB of swap on 16 GB, 10% free, battery fine.
    let calm = score(&base);
    assert_eq!(calm.score, 89, "{calm:?}");
    assert_eq!(calm.reason, "disk almost full");

    let mut busy = base.clone();
    busy.stats.cpu.as_mut().unwrap().percent = 100.0;
    busy.top_processes[0].cpu_percent = Some(80.0);
    let busy = score(&busy);
    assert_eq!(busy.score, 59, "{busy:?}");
    assert_eq!(busy.reason, "Safari high CPU");

    let mut pressed = base.clone();
    pressed.stats.memory.as_mut().unwrap().pressure = Some(Pressure::Critical);
    assert_eq!(score(&pressed).reason, "memory pressure critical");
    assert_eq!(score(&pressed).score, 49);

    let mut fine = base.clone();
    fine.stats.disk.as_mut().unwrap().free_bytes = 250_000_000_000;
    fine.stats.memory.as_mut().unwrap().swap = None;
    let fine = score(&fine);
    assert_eq!((fine.score, fine.reason.as_str()), (100, "all good"));

    let mut worn = base;
    worn.battery.as_mut().unwrap().health_percent = Some(50);
    worn.stats.disk.as_mut().unwrap().free_bytes = 250_000_000_000;
    assert_eq!(score(&worn).reason, "battery worn");
}

#[test]
fn processes_of_one_name_are_one_row() {
    let groups = status::by_name(&status().top_processes);
    let rows: Vec<_> = groups.iter().map(|g| (g.name.as_str(), g.count, g.bytes >> 20)).collect();
    assert_eq!(rows, [("Safari", 2, 1000), ("WindowServer", 1, 300)]);
    assert_eq!(groups[0].cpu, 26.5);
}

#[test]
fn status_on_a_narrow_screen() {
    let mut app = App::new(PLAIN);
    app.screen = Screen::Status(Some(Box::new(status())));
    let mut terminal = Terminal::new(TestBackend::new(60, 50)).unwrap();
    terminal.draw(|frame| app.draw(frame)).unwrap();
    let text: String = terminal.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    for card in ["◆ CPU", "▦ Memory", "▤ Disk", "▮ Power", "≡ Processes", "⇅ Network"] {
        assert!(text.contains(card), "{card}");
    }
}

/// Rules fold their paths: tier, then rule, then path.
fn grouped() -> App {
    let row = |path: &str, group: &str, tier, offered, bytes| {
        Row::new(path.into(), path.into(), Some(tier), offered)
            .group(group)
            .bytes(Some(bytes))
            .checked(tier == Tier::Safest)
    };
    let rows = vec![
        row(
            "~/Library/Caches/com.example.app",
            "Example (example.caches)",
            Tier::Safest,
            true,
            120_000_000,
        ),
        row(
            "~/Library/Caches/com.example.app.helper",
            "Example (example.caches)",
            Tier::Safest,
            true,
            20_000_000,
        ),
        row("~/Library/Logs/Example", "Example (example.logs)", Tier::Safest, true, 3_000_000),
        row(
            "~/Library/Developer/Xcode/DerivedData/A",
            "Xcode (xcode.derived_data)",
            Tier::CheckFirst,
            true,
            4_500_000_000,
        ),
        row(
            "~/Library/Developer/Xcode/DerivedData/B",
            "Xcode (xcode.derived_data)",
            Tier::CheckFirst,
            false,
            9_000_000,
        )
        .detail("stays: in use: Xcode"),
        row(
            "~/Library/Mobile Documents/backup",
            "Backups (example.backup)",
            Tier::Personal,
            true,
            2_000_000_000,
        ),
    ];
    let pick = PickList::new("Clean", Mode::Many, rows).note("Tier 1 is checked for you.");
    App::with_list(PLAIN, pick, Held::Optimize)
}

#[test]
fn rules_fold_their_paths() {
    let mut app = grouped();
    snapshot("pick-rules", &app);
    // Open the second rule of tier 2 and look at its paths.
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Right);
    snapshot("pick-rule-open", &app);
    // Space on a rule checks what can be checked, and nothing else.
    press(&mut app, KeyCode::Char(' '));
    let mut keys = chosen(&app);
    keys.sort();
    assert!(keys.contains(&"~/Library/Developer/Xcode/DerivedData/A".to_string()), "{keys:?}");
    assert!(!keys.iter().any(|k| k.ends_with("/B") || k.contains("Mobile")), "{keys:?}");
    // A rule of tier 3 cannot be checked at all.
    press(&mut app, KeyCode::End);
    press(&mut app, KeyCode::Char(' '));
    assert!(!chosen(&app).iter().any(|k| k.contains("Mobile")));
    // Left on a path closes its rule; Enter on a rule opens it, and on a path reviews.
    press(&mut app, KeyCode::Home);
    press(&mut app, KeyCode::Enter);
    assert!(matches!(app.screen, Screen::Pick(_)), "Enter on a rule only opens it");
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Left);
    press(&mut app, KeyCode::Enter);
    assert!(matches!(app.screen, Screen::Pick(_)));
    press(&mut app, KeyCode::Char('r'));
    assert!(matches!(app.screen, Screen::Confirm(_)));
}

#[test]
fn colours_follow_no_color() {
    let colored = App::new(Look { color: true });
    let plain = App::new(PLAIN);
    // The same words either way.
    assert_eq!(render(&colored), render(&plain));
    let mut terminal = Terminal::new(TestBackend::new(80, 20)).unwrap();
    terminal.draw(|frame| plain.draw(frame)).unwrap();
    let buffer = terminal.backend().buffer();
    let colours = buffer.content().iter().any(|cell| {
        cell.fg != ratatui::style::Color::Reset || cell.bg != ratatui::style::Color::Reset
    });
    assert!(!colours, "NO_COLOR draws in the colours of the terminal");
}
