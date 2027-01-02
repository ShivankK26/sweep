//! The same numbers from `/proc`, so that the engine and its tests run on Linux.
//! Not what people will use, but close enough to be useful.

use std::{fs, io, time::Duration};

use super::{
    SystemMemory,
    process::{Reading, Usage, has_telling_arguments, program_name, role, text},
    vm::meminfo_field,
};

pub fn system() -> io::Result<SystemMemory> {
    SystemMemory::from_meminfo(&fs::read_to_string("/proc/meminfo")?)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "/proc/meminfo has no total"))
}

pub fn processes() -> io::Result<Vec<Reading>> {
    let uptime = fs::read_to_string("/proc/uptime")?;
    let uptime = uptime.split(' ').next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
    Ok(fs::read_dir("/proc")?
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok())
        .filter_map(|pid| reading(pid, uptime))
        .collect())
}

/// `None` if there is no such process.
pub fn process(pid: i32) -> Option<Reading> {
    reading(pid, 0.0)
}

/// `None` for parts of the kernel, and for processes that ended in the meantime.
fn reading(pid: i32, uptime: f64) -> Option<Reading> {
    let file = |name: &str| format!("/proc/{pid}/{name}");
    let stat = parse_stat(&text(&fs::read(file("stat")).ok()?))?;
    let status = text(&fs::read(file("status")).ok()?);
    meminfo_field(&status, "VmRSS")?;
    let footprint = ["RssAnon", "RssShmem", "VmSwap"]
        .into_iter()
        .filter_map(|name| meminfo_field(&status, name))
        .sum();

    let path = fs::read_link(file("exe")).ok();
    let name = path
        .as_ref()
        .and_then(|p| Some(program_name(p)?.trim_end_matches(" (deleted)").to_string()))
        .unwrap_or(stat.name);
    let role = if has_telling_arguments(&name) {
        let args = fs::read(file("cmdline")).unwrap_or_default();
        let args: Vec<String> = args.split(|&b| b == 0).map(text).collect();
        role(&name, &args, || fs::read_link(file("cwd")).ok())
    } else {
        Default::default()
    };
    let seconds = |ticks: u64| ticks as f64 / rustix::param::clock_ticks_per_second() as f64;
    Some(Reading {
        pid,
        parent: stat.parent,
        started: stat.started_ticks,
        age: Duration::from_secs_f64((uptime - seconds(stat.started_ticks)).max(0.0)),
        name,
        path,
        usage: Some(Usage { footprint, cpu: Duration::from_secs_f64(seconds(stat.cpu_ticks)) }),
        role,
        owner: owner(&status),
        foreground: stat.foreground,
    })
}

/// `Uid:` lists the real, effective, saved and file system user.
fn owner(status: &str) -> Option<u32> {
    let users = status.lines().find_map(|line| line.strip_prefix("Uid:"))?;
    let mut users = users.split_whitespace().map(|user| user.parse::<u32>().ok());
    let (real, effective) = (users.next()??, users.next()??);
    (real == effective).then_some(real)
}

#[derive(Debug, PartialEq, Eq)]
struct Stat {
    name: String,
    parent: i32,
    cpu_ticks: u64,
    started_ticks: u64,
    foreground: bool,
}

fn parse_stat(line: &str) -> Option<Stat> {
    // The name can contain spaces and brackets, so look for the last one.
    let (start, rest) = line.rsplit_once(')')?;
    let name = start.split_once('(')?.1.to_string();
    // The first of these is field 3 in `man proc`.
    let fields: Vec<&str> = rest.split_whitespace().collect();
    let number = |field: usize| fields.get(field - 3)?.parse::<u64>().ok();
    // Without a terminal, field 8 is -1.
    let foreground = number(8).is_some_and(|group| group > 0 && number(5) == Some(group));
    Some(Stat {
        name,
        parent: fields.get(1)?.parse().ok()?,
        cpu_ticks: number(14)? + number(15)?,
        started_ticks: number(22)?,
        foreground,
    })
}

#[test]
fn a_stat_line_with_a_nasty_name_is_parsed() {
    let line = "42 (a ) R 1 (b) S 7 42 42 0 42 4194560 100 0 3 0 11 22 0 0 20 0 1 0 5555 1 2";
    let stat = Stat {
        name: "a ) R 1 (b".into(),
        parent: 7,
        cpu_ticks: 33,
        started_ticks: 5555,
        foreground: true,
    };
    assert_eq!(parse_stat(line), Some(stat));
    assert!(!parse_stat(&line.replace(" 0 42 4194560", " 0 -1 4194560")).unwrap().foreground);
    assert_eq!(owner("Name:\ta\nUid:\t501\t501\t501\t501\n"), Some(501));
    assert_eq!(owner("Uid:\t501\t0\t0\t0\n"), None, "runs with other rights");
    assert_eq!(owner("Name:\ta\n"), None);
    assert_eq!(parse_stat("42 (cut) S 7 4"), None);
}
