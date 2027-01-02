//! Asks the macOS kernel. Works without extra permissions.
#![allow(unsafe_code)]

use std::{
    ffi::{c_int, c_void},
    io,
};

use objc2_core_foundation::{
    CFNumber, CFRetained, CFType, CFURL, kCFURLVolumeAvailableCapacityForImportantUsageKey,
};

use super::{
    LoadAverage, Machine,
    iokit::{Entry, number_in},
    rate::{Adapter, CoreTicks},
};
use crate::memory::macos::{host, sysctl, sysctl_text};

pub fn cpu() -> io::Result<Vec<CoreTicks>> {
    let mut cores: libc::natural_t = 0;
    let mut info: libc::processor_info_array_t = std::ptr::null_mut();
    let mut count: libc::mach_msg_type_number_t = 0;
    // SAFETY: all three are valid for writes.
    let result = unsafe {
        libc::host_processor_info(
            host(),
            libc::PROCESSOR_CPU_LOAD_INFO,
            &mut cores,
            &mut info,
            &mut count,
        )
    };
    if result != libc::KERN_SUCCESS || info.is_null() {
        return Err(io::Error::other(format!("host_processor_info failed with code {result}")));
    }
    // SAFETY: the kernel put `count` integers there, and nothing else uses them.
    let ticks = unsafe { std::slice::from_raw_parts(info, count as usize) };
    let (cores, _) = ticks.as_chunks::<{ libc::CPU_STATE_MAX as usize }>();
    let ticks = cores
        .iter()
        .map(|core| {
            let state = |state: c_int| core[state as usize] as u32;
            CoreTicks {
                busy: [libc::CPU_STATE_USER, libc::CPU_STATE_SYSTEM, libc::CPU_STATE_NICE]
                    .map(state),
                idle: state(libc::CPU_STATE_IDLE),
            }
        })
        .collect();
    #[allow(deprecated)] // libc would rather have us use the `mach2` crate.
    // SAFETY: this memory was made for us by the call above, with this size, and
    // is not used after this.
    unsafe {
        libc::vm_deallocate(
            libc::mach_task_self(),
            info as libc::vm_address_t,
            count as usize * size_of::<libc::integer_t>(),
        );
    }
    Ok(ticks)
}

/// Not `getifaddrs`: its counters have 32 bits and start again every 4 GB.
pub fn network() -> io::Result<Vec<Adapter>> {
    let mut name = [libc::CTL_NET, libc::PF_ROUTE, 0, 0, libc::NET_RT_IFLIST2, 0];
    let mut call = |buffer: *mut c_void, size: &mut usize| {
        // SAFETY: `name` has 6 parts, `buffer` is null or valid for writes of `size`
        // bytes, and nothing is set.
        let result = unsafe {
            libc::sysctl(
                name.as_mut_ptr(),
                name.len() as u32,
                buffer,
                size,
                std::ptr::null_mut(),
                0,
            )
        };
        if result == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
    };
    let mut size = 0;
    call(std::ptr::null_mut(), &mut size)?;
    // Room for an adapter that is added in between.
    size += 4096;
    let mut buffer = vec![0u8; size];
    call(buffer.as_mut_ptr().cast(), &mut size)?;
    buffer.truncate(size);
    Ok(parse(&buffer))
}

/// The list is a mix of messages, each of which begins with its own length.
fn parse(mut rest: &[u8]) -> Vec<Adapter> {
    const HEADER: usize = size_of::<libc::if_msghdr2>();
    let mut adapters = Vec::new();
    while let [a, b, _, kind, ..] = *rest {
        let length = usize::from(u16::from_ne_bytes([a, b]));
        // A length of 0 would never end.
        let Some((message, after)) = rest.split_at_checked(length).filter(|_| length > 0) else {
            break;
        };
        rest = after;
        if c_int::from(kind) != libc::RTM_IFINFO2 || message.len() < HEADER {
            continue;
        }
        // SAFETY: long enough, and any bytes are a valid value of this type.
        let header = unsafe { message.as_ptr().cast::<libc::if_msghdr2>().read_unaligned() };
        let Some(name) = adapter_name(&message[HEADER..]) else { continue };
        if is_adapter(&name) {
            let data = header.ifm_data;
            adapters.push(Adapter { name, received: data.ifi_ibytes, sent: data.ifi_obytes });
        }
    }
    adapters
}

/// From the `sockaddr_dl` after the header: 8 bytes, of which the sixth is the length
/// of the name, and then the name.
fn adapter_name(address: &[u8]) -> Option<String> {
    let length = usize::from(*address.get(5)?);
    String::from_utf8(address.get(8..8 + length)?.to_vec()).ok()
}

/// Ethernet, Wi-Fi and tethered phones are `en0`, `en1` and so on, mobile modems are
/// `pdp_ip0`. Others such as `utun0`, `bridge0` and `lo0` pass the same bytes on to
/// one of these, or keep them on this Mac.
fn is_adapter(name: &str) -> bool {
    ["en", "pdp_ip"].iter().any(|start| {
        name.strip_prefix(start)
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    })
}

pub fn load() -> Option<LoadAverage> {
    let mut loads = [0f64; 3];
    // SAFETY: `loads` is valid for writes of 3 values.
    let found = unsafe { libc::getloadavg(loads.as_mut_ptr(), 3) };
    (found == 3).then(|| LoadAverage { one: loads[0], five: loads[1], fifteen: loads[2] })
}

/// What every disk driver counted, as `iostat` adds it up.
pub fn disk_io() -> io::Result<(u64, u64)> {
    let drivers = Entry::services(c"IOBlockStorageDriver");
    let mut sums = None;
    for driver in &drivers {
        let Some(statistics) = driver.numbers("Statistics") else { continue };
        let count = |key| number_in(&statistics, key).and_then(|n| u64::try_from(n).ok());
        let (read, written) = sums.get_or_insert((0u64, 0u64));
        *read += count("Bytes (Read)").unwrap_or(0);
        *written += count("Bytes (Write)").unwrap_or(0);
    }
    sums.ok_or_else(|| io::Error::other("no disk statistics"))
}

pub fn machine() -> Machine {
    let (performance_cores, efficiency_cores) = core_kinds();
    Machine { model: model(), performance_cores, efficiency_cores, filesystem: filesystem() }
}

/// Apple silicon names the model in the device tree, such as "MacBook Pro (14-inch,
/// Nov 2023)". Intel Macs only have the identifier, such as "MacBookPro16,1".
fn model() -> Option<String> {
    let name = Entry::at(c"IODeviceTree:/product")
        .and_then(|product| product.text("product-name"))
        .or_else(|| sysctl_text(c"hw.model").ok())?;
    let short = name.split(" (").next().unwrap_or(&name).trim();
    (!short.is_empty()).then(|| short.to_owned())
}

/// `hw.perflevel0` is the fastest kind of core. Macs with one kind have no level 1.
fn core_kinds() -> (Option<u32>, Option<u32>) {
    if sysctl::<c_int>(c"hw.nperflevels").ok() != Some(2) {
        return (None, None);
    }
    let mut kinds = (None, None);
    for (count, name) in [
        (c"hw.perflevel0.logicalcpu", c"hw.perflevel0.name"),
        (c"hw.perflevel1.logicalcpu", c"hw.perflevel1.name"),
    ] {
        let count = sysctl::<c_int>(count).ok().and_then(|n| u32::try_from(n).ok());
        match sysctl_text(name).map(|name| name.to_lowercase()).as_deref() {
            Ok(name) if name.starts_with("perf") => kinds.0 = count,
            Ok(name) if name.starts_with("eff") => kinds.1 = count,
            _ => {}
        }
    }
    kinds
}

fn filesystem() -> Option<String> {
    let volume = rustix::fs::statfs("/").ok()?;
    let name: Vec<u8> =
        volume.f_fstypename.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
    let name = String::from_utf8(name).ok()?;
    match name.as_str() {
        "" => None,
        "apfs" | "hfs" | "exfat" | "msdos" | "ntfs" => Some(name.to_uppercase()),
        _ => Some(name),
    }
}

/// Total and free bytes. All volumes of an APFS container share both, so `/` also
/// speaks for the user's files.
pub fn disk() -> io::Result<(u64, u64)> {
    // Not `statvfs`, which counts blocks in 32 bits.
    let volume = rustix::fs::statfs("/")?;
    let bytes = |blocks: u64| blocks.saturating_mul(volume.f_bsize.into());
    Ok((bytes(volume.f_blocks), bytes(volume.f_bavail)))
}

/// Finder calls free and purgeable space together "available", and that sum is all
/// macOS tells.
pub fn purgeable() -> Option<u64> {
    let (_, free) = disk().ok()?;
    let url = CFURL::from_directory_path("/")?;
    let mut value: *const CFType = std::ptr::null();
    // SAFETY: a constant, and `value` is valid for writes of a pointer. The caller
    // owns what it points to.
    let value = unsafe {
        let known = url.resource_property_for_key(
            kCFURLVolumeAvailableCapacityForImportantUsageKey,
            (&raw mut value).cast::<c_void>(),
            std::ptr::null_mut(),
        );
        std::ptr::NonNull::new(value.cast_mut())
            .filter(|_| known)
            .map(|value| CFRetained::from_raw(value))
    }?;
    let available = value.downcast::<CFNumber>().ok()?.as_i64()?;
    // 0 is its way of saying that it does not know.
    u64::try_from(available).ok().filter(|&n| n > 0).map(|available| available.saturating_sub(free))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_adapters_count() {
        for name in ["en0", "en12", "pdp_ip0"] {
            assert!(is_adapter(name), "{name}");
        }
        for name in ["lo0", "utun3", "bridge100", "awdl0", "en", "enc0", "vmenet0", ""] {
            assert!(!is_adapter(name), "{name}");
        }
    }

    #[test]
    fn a_cut_or_broken_list_does_not_hang_or_crash() {
        assert!(parse(&[]).is_empty());
        assert!(parse(&[0; 64]).is_empty());
        let kind = libc::RTM_IFINFO2 as u8;
        assert!(parse(&[4, 0, 5, kind]).is_empty());
        assert!(parse(&[200, 0, 5, kind, 0, 0]).is_empty());

        // A header without a name after it, and then with one.
        let header = size_of::<libc::if_msghdr2>();
        let mut message = vec![0; header];
        message[0] = header as u8;
        message[3] = kind;
        assert!(parse(&message).is_empty());
        message.extend([20, 18, 1, 0, 6, 3, 0, 0, b'e', b'n', b'7', 0]);
        message[0] = message.len() as u8;
        assert_eq!(parse(&message), [Adapter { name: "en7".into(), received: 0, sent: 0 }]);
    }

    #[test]
    fn this_mac_tells_its_model_and_load() {
        let machine = machine();
        assert!(machine.model.is_some(), "{machine:?}");
        assert!(machine.filesystem.is_some(), "{machine:?}");
        let load = load().unwrap();
        assert!(load.one >= 0.0 && load.five >= 0.0 && load.fifteen >= 0.0, "{load:?}");
    }

    /// Checks the layout of the messages against the names the system gives.
    #[test]
    fn this_mac_has_a_network_adapter() {
        let adapters = network().unwrap();
        assert!(!adapters.is_empty());
        for adapter in &adapters {
            let name = std::ffi::CString::new(adapter.name.as_str()).unwrap();
            // SAFETY: a valid C string.
            assert_ne!(unsafe { libc::if_nametoindex(name.as_ptr()) }, 0, "{adapter:?}");
        }
        assert!(adapters.iter().any(|a| a.received > 0 && a.sent > 0), "{adapters:?}");
    }
}
