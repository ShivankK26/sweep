//! Asks the macOS kernel. Works without extra permissions, but shows the memory
//! of the user's own processes only.
#![allow(unsafe_code)]

use std::{
    ffi::{CStr, c_int, c_void},
    io,
    sync::OnceLock,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use super::{
    Swap, SystemMemory,
    process::{
        Reading, Role, Usage, has_telling_arguments, parse_procargs, program_name, role, text,
    },
    vm::{VmPages, pressure_level},
};
use crate::in_use::macos::{all_pids, checked, executable_path, working_folder};

pub fn system() -> io::Result<SystemMemory> {
    let mut memory = SystemMemory::from_vm_pages(
        &vm_pages()?,
        // SAFETY: a constant that is set before the program starts.
        unsafe { libc::vm_page_size } as u64,
        sysctl(c"hw.memsize")?,
    );
    // The levels behind the coloured graph in Activity Monitor and behind the
    // `memory_pressure` command. They are not documented, so do without if needed.
    memory.pressure = sysctl(c"kern.memorystatus_vm_pressure_level").ok().and_then(pressure_level);
    memory.available_percent = sysctl::<c_int>(c"kern.memorystatus_level")
        .ok()
        .and_then(|percent| u8::try_from(percent).ok())
        .filter(|&percent| percent <= 100);
    memory.swap = sysctl::<libc::xsw_usage>(c"vm.swapusage")
        .ok()
        .map(|swap| Swap { total_bytes: swap.xsu_total, used_bytes: swap.xsu_used });
    Ok(memory)
}

/// Every call to `mach_host_self` adds a reference, so make only one.
pub(crate) fn host() -> libc::mach_port_t {
    static HOST: OnceLock<libc::mach_port_t> = OnceLock::new();
    #[allow(deprecated)] // libc would rather have us use the `mach2` crate.
    // SAFETY: takes no arguments and cannot fail.
    *HOST.get_or_init(|| unsafe { libc::mach_host_self() })
}

fn vm_pages() -> io::Result<VmPages> {
    let mut stats = std::mem::MaybeUninit::<libc::vm_statistics64>::zeroed();
    let mut count = libc::HOST_VM_INFO64_COUNT;
    // SAFETY: `stats` is valid for writes of `count` integers.
    let result = unsafe {
        libc::host_statistics64(
            host(),
            libc::HOST_VM_INFO64,
            stats.as_mut_ptr().cast::<libc::integer_t>(),
            &mut count,
        )
    };
    if result != libc::KERN_SUCCESS {
        return Err(io::Error::other(format!("host_statistics64 failed with code {result}")));
    }
    // SAFETY: zeroed is a valid value, and the call only adds plain data.
    let stats = unsafe { stats.assume_init() };
    Ok(VmPages {
        free: stats.free_count.into(),
        active: stats.active_count.into(),
        inactive: stats.inactive_count.into(),
        wired: stats.wire_count.into(),
        speculative: stats.speculative_count.into(),
        purgeable: stats.purgeable_count.into(),
        compressor: stats.compressor_page_count.into(),
        external: stats.external_page_count.into(),
        internal: stats.internal_page_count.into(),
    })
}

/// Types for which any bytes are a valid value.
pub(crate) trait Plain: Copy {}
impl Plain for c_int {}
impl Plain for u64 {}
impl Plain for libc::xsw_usage {}
impl Plain for libc::proc_bsdinfo {}
impl Plain for libc::proc_bsdshortinfo {}

/// A text value, such as `hw.model`.
pub(crate) fn sysctl_text(name: &CStr) -> io::Result<String> {
    let mut size = 0;
    // SAFETY: a null buffer only asks for the size, and nothing is set.
    let result = unsafe {
        libc::sysctlbyname(name.as_ptr(), std::ptr::null_mut(), &mut size, std::ptr::null_mut(), 0)
    };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    let mut buffer = vec![0u8; size];
    // SAFETY: `buffer` is valid for writes of `size` bytes, and nothing is set.
    let result = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            buffer.as_mut_ptr().cast::<c_void>(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    buffer.truncate(size);
    Ok(text(buffer.split(|&b| b == 0).next().unwrap_or_default()))
}

pub(crate) fn sysctl<T: Plain>(name: &CStr) -> io::Result<T> {
    let mut value = std::mem::MaybeUninit::<T>::zeroed();
    let mut size = size_of::<T>();
    let buffer = value.as_mut_ptr().cast::<c_void>();
    // SAFETY: `buffer` is valid for writes of `size` bytes, and nothing is set.
    let result =
        unsafe { libc::sysctlbyname(name.as_ptr(), buffer, &mut size, std::ptr::null_mut(), 0) };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    if size != size_of::<T>() {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "unexpected sysctl size"));
    }
    // SAFETY: `T` is `Plain`.
    Ok(unsafe { value.assume_init() })
}

pub fn processes() -> io::Result<Vec<Reading>> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    // 0 is the kernel. Its memory is part of "wired".
    Ok(all_pids()?.into_iter().filter(|&pid| pid > 0).filter_map(|pid| reading(pid, now)).collect())
}

/// `None` if there is no such process.
pub fn process(pid: libc::pid_t) -> Option<Reading> {
    reading(pid, SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default())
}

/// `None` if the process ended in the meantime.
fn reading(pid: libc::pid_t, now: Duration) -> Option<Reading> {
    let path = executable_path(pid);
    // The full answer is only given for the user's own processes.
    let owner = |user: u32, real: u32| (user == real).then_some(user);
    let (parent, started, short_name, owner, foreground) =
        match process_info::<libc::proc_bsdinfo>(pid, libc::PROC_PIDTBSDINFO) {
            Ok(info) => {
                let started = Duration::from_secs(info.pbi_start_tvsec)
                    + Duration::from_micros(info.pbi_start_tvusec);
                // Without a terminal, `e_tpgid` is 0.
                let foreground = info.e_tpgid != 0 && info.e_tpgid == info.pbi_pgid;
                let owner = owner(info.pbi_uid, info.pbi_ruid);
                (info.pbi_ppid, Some(started), c_text(&info.pbi_comm), owner, foreground)
            }
            Err(_) => {
                let info: libc::proc_bsdshortinfo =
                    process_info(pid, libc::PROC_PIDT_SHORTBSDINFO).ok()?;
                let owner = owner(info.pbsi_uid, info.pbsi_ruid);
                (info.pbsi_ppid, None, c_text(&info.pbsi_comm), owner, false)
            }
        };
    let name = path.as_deref().and_then(program_name).unwrap_or(short_name);
    let usage = started.and_then(|_| usage(pid));
    Some(Reading {
        pid,
        parent: parent as i32,
        started: started.map_or(0, |s| s.as_micros() as u64),
        age: started.map_or(Duration::ZERO, |s| now.saturating_sub(s)),
        role: if usage.is_some() && has_telling_arguments(&name) {
            role(&name, &arguments(pid).unwrap_or_default(), || working_folder(pid).ok()?)
        } else {
            Role::Other
        },
        name,
        path,
        usage,
        owner,
        foreground,
    })
}

fn process_info<T: Plain>(pid: libc::pid_t, kind: c_int) -> io::Result<T> {
    let mut info = std::mem::MaybeUninit::<T>::zeroed();
    let size = size_of::<T>();
    let buffer = info.as_mut_ptr().cast::<c_void>();
    // SAFETY: `buffer` is valid for writes of `size` bytes.
    let used = checked(|| unsafe { libc::proc_pidinfo(pid, kind, 0, buffer, size as c_int) })?;
    if used != size {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "unexpected process info size"));
    }
    // SAFETY: `T` is `Plain`.
    Ok(unsafe { info.assume_init() })
}

fn usage(pid: libc::pid_t) -> Option<Usage> {
    let mut info = std::mem::MaybeUninit::<libc::rusage_info_v4>::zeroed();
    // SAFETY: the buffer has the type that belongs to this version. The parameter
    // is declared as a pointer to a pointer, but the kernel fills in the struct.
    let result = unsafe {
        libc::proc_pid_rusage(
            pid,
            libc::RUSAGE_INFO_V4,
            info.as_mut_ptr().cast::<libc::rusage_info_t>(),
        )
    };
    if result != 0 {
        return None;
    }
    // SAFETY: zeroed is a valid value, and the call only adds plain data.
    let info = unsafe { info.assume_init() };
    let ticks = info.ri_user_time.saturating_add(info.ri_system_time);
    Some(Usage { footprint: info.ri_phys_footprint, cpu: from_ticks(ticks) })
}

/// Processor times are in units of the system clock: 1 ns on Intel, about 42 ns
/// on Apple silicon.
#[allow(deprecated)] // libc would rather have us use the `mach2` crate.
fn from_ticks(ticks: u64) -> Duration {
    static BASE: OnceLock<(u32, u32)> = OnceLock::new();
    let (numer, denom) = *BASE.get_or_init(|| {
        let mut base = libc::mach_timebase_info { numer: 0, denom: 0 };
        // SAFETY: `base` is valid for writes.
        unsafe { libc::mach_timebase_info(&mut base) };
        (base.numer.max(1), base.denom.max(1))
    });
    Duration::from_nanos((u128::from(ticks) * u128::from(numer) / u128::from(denom)) as u64)
}

fn arguments(pid: libc::pid_t) -> Option<Vec<String>> {
    let longest = usize::try_from(sysctl::<c_int>(c"kern.argmax").ok()?).ok()?;
    let mut buffer = vec![0u8; longest];
    let mut size = buffer.len();
    let mut name = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    // SAFETY: `name` has 3 parts, `buffer` is valid for writes of `size` bytes, and
    // nothing is set.
    let result = unsafe {
        libc::sysctl(
            name.as_mut_ptr(),
            name.len() as u32,
            buffer.as_mut_ptr().cast::<c_void>(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if result != 0 {
        return None;
    }
    parse_procargs(buffer.get(..size)?)
}

fn c_text(chars: &[libc::c_char]) -> String {
    let bytes: Vec<u8> = chars.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
    text(&bytes)
}
