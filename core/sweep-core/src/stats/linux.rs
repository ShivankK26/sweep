//! The same numbers from `/proc`, so that the engine and its tests run on Linux.
//! Not what people will use, but close enough to be useful.

use std::{fs, io};

use super::rate::{Adapter, CoreTicks};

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
}
