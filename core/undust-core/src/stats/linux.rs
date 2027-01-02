//! The same numbers from `/proc`, so that the engine and its tests run on Linux.
//! Not what people will use, but close enough to be useful.

use std::{fs, io};

use super::{
    LoadAverage, Machine,
    rate::{Adapter, CoreTicks},
};

pub fn cpu() -> io::Result<Vec<CoreTicks>> {
    some(parse_stat(&fs::read_to_string("/proc/stat")?))
}

pub fn network() -> io::Result<Vec<Adapter>> {
    Ok(parse_net_dev(&fs::read_to_string("/proc/net/dev")?))
}

/// Total and free bytes.
pub fn disk() -> io::Result<(u64, u64)> {
    let volume = rustix::fs::statvfs("/")?;
    Ok((
        volume.f_blocks.saturating_mul(volume.f_frsize),
        volume.f_bavail.saturating_mul(volume.f_frsize),
    ))
}

/// Linux has nothing like it.
pub fn purgeable() -> Option<u64> {
    None
}

pub fn load() -> Option<LoadAverage> {
    parse_loadavg(&fs::read_to_string("/proc/loadavg").ok()?)
}

/// Whole disks only: a partition counts its bytes again.
pub fn disk_io() -> io::Result<(u64, u64)> {
    let disks: Vec<String> = fs::read_dir("/sys/block")?
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    Ok(parse_diskstats(&fs::read_to_string("/proc/diskstats")?, &disks))
}

pub fn machine() -> Machine {
    let mounts = fs::read_to_string("/proc/mounts").unwrap_or_default();
    Machine {
        model: fs::read_to_string("/sys/devices/virtual/dmi/id/product_name")
            .ok()
            .map(|name| name.trim().to_owned())
            .filter(|name| !name.is_empty()),
        filesystem: root_filesystem(&mounts),
        ..Machine::default()
    }
}

fn parse_loadavg(text: &str) -> Option<LoadAverage> {
    let mut fields = text.split_whitespace().map(|field| field.parse::<f64>().ok());
    Some(LoadAverage { one: fields.next()??, five: fields.next()??, fifteen: fields.next()?? })
}

/// Sectors are 512 bytes here, whatever the disk uses.
fn parse_diskstats(text: &str, disks: &[String]) -> (u64, u64) {
    let virtual_disk = |name: &str| ["loop", "ram", "zram"].iter().any(|s| name.starts_with(s));
    text.lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let name = *fields.get(2)?;
            if !disks.iter().any(|disk| disk == name) || virtual_disk(name) {
                return None;
            }
            Some((fields.get(5)?.parse::<u64>().ok()?, fields.get(9)?.parse::<u64>().ok()?))
        })
        .fold((0, 0), |sum, (read, written)| (sum.0 + read * 512, sum.1 + written * 512))
}

fn root_filesystem(mounts: &str) -> Option<String> {
    mounts.lines().rev().find_map(|line| {
        let mut fields = line.split_whitespace();
        let (_, point, kind) = (fields.next()?, fields.next()?, fields.next()?);
        (point == "/").then(|| kind.to_owned())
    })
}

fn some<T>(list: Vec<T>) -> io::Result<Vec<T>> {
    if list.is_empty() { Err(io::ErrorKind::InvalidData.into()) } else { Ok(list) }
}

/// The lines `cpu0`, `cpu1` and so on; the one named only `cpu` is their sum.
fn parse_stat(text: &str) -> Vec<CoreTicks> {
    text.lines()
        .filter_map(|line| {
            let mut fields = line.strip_prefix("cpu")?.split(' ');
            fields.next()?.parse::<u32>().ok()?;
            // 64 bits here, but the same code as on macOS works with the lower half.
            let mut next = || Some(fields.next()?.parse::<u64>().ok()? as u32);
            let (user, nice, system, idle) = (next()?, next()?, next()?, next()?);
            let waiting = next().unwrap_or(0);
            Some(CoreTicks { busy: [user, system, nice], idle: idle.wrapping_add(waiting) })
        })
        .collect()
}

fn parse_net_dev(text: &str) -> Vec<Adapter> {
    text.lines()
        .filter_map(|line| {
            let (name, fields) = line.split_once(':')?;
            let name = name.trim();
            // Names of network cards and Wi-Fi start with these.
            if !["en", "eth", "wl", "ww"].iter().any(|start| name.starts_with(start)) {
                return None;
            }
            let fields: Vec<&str> = fields.split_whitespace().collect();
            Some(Adapter {
                name: name.into(),
                received: fields.first()?.parse().ok()?,
                sent: fields.get(8)?.parse().ok()?,
            })
        })
        .collect()
}

#[test]
fn proc_files_are_parsed() {
    let stat = "cpu  9 9 9 9 9 0 0\ncpu0 1 2 3 40 5 0 0 0\ncpu1 6 7 8 90\nintr 5 cpu\n";
    let core = |busy, idle| CoreTicks { busy, idle };
    assert_eq!(parse_stat(stat), [core([1, 3, 2], 45), core([6, 8, 7], 90)]);

    let net = "Inter-|   Receive  |  Transmit\n face |bytes packets|bytes\n    \
               lo: 5 1 0 0 0 0 0 0 5 1 0 0 0 0 0 0\n  \
               eth0: 1000 1 0 0 0 0 0 0 200 1 0 0 0 0 0 0\n";
    assert_eq!(parse_net_dev(net), [Adapter { name: "eth0".into(), received: 1000, sent: 200 }]);

    let load = parse_loadavg("0.52 1.25 2.00 2/345 6789\n").unwrap();
    assert_eq!((load.one, load.five, load.fifteen), (0.52, 1.25, 2.0));
    assert_eq!(parse_loadavg("0.5 x"), None);

    let stats = "   8       0 sda 10 0 4 0 20 0 6 0 0 0 0\n   8       1 sda1 10 0 4 0 20 0 6 0 0 0 0\n   \
                 7       0 loop0 1 0 100 0 1 0 100 0 0 0 0\n";
    let disks = ["sda".to_owned(), "loop0".to_owned()];
    assert_eq!(parse_diskstats(stats, &disks), (4 * 512, 6 * 512));

    let mounts = "rootfs / rootfs rw 0 0\n/dev/sda1 / ext4 rw 0 0\ntmpfs /tmp tmpfs rw 0 0\n";
    assert_eq!(root_filesystem(mounts).as_deref(), Some("ext4"));
}
