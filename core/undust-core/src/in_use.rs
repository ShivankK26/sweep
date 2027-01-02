//! In-use checks: is the app that owns this data running right now, and does any
//! program have a file in it open?

use std::{
    io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use serde::Serialize;

use crate::{
    PathGuard, Rule,
    access::OffLimits,
    guard::path_key,
    scan::{check_in_use, expand::Expander},
};

/// Result of an in-use check. Not knowing is its own answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum InUse {
    /// The rule has nothing to check, e.g. for old log files.
    NotApplicable,
    No,
    Yes {
        evidence: String,
    },
    Unknown {
        reason: String,
    },
}

impl InUse {
    /// Whether it is safe to pre-select. Unknown counts as "no".
    pub fn is_clear(&self) -> bool {
        matches!(self, InUse::NotApplicable | InUse::No)
    }
}

/// A file or folder that a program is using.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenPath {
    pub process: String,
    pub path: PathBuf,
}

/// A running program, as far as it helps to decide whether something may go. Not its
/// arguments: those can contain passwords.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Program {
    pub name: String,
    /// The name of the program that started it.
    pub parent: Option<String>,
    /// Where it works.
    pub folder: Option<PathBuf>,
    /// The TCP ports it listens on.
    pub ports: Vec<u16>,
    /// What it has open, runs from and works in.
    pub open: Vec<PathBuf>,
}

/// Lists running programs. A trait so tests can supply their own.
pub trait InUseProbe {
    /// Executable names of all running processes, without folders.
    fn running_processes(&self) -> io::Result<Vec<String>>;

    /// Everything the user's programs have open, run from or work in.
    ///
    /// An error means "unknown", and Undust cleans nothing it does not know to be
    /// idle. That is also the answer of a probe that does not implement this.
    fn open_paths(&self) -> io::Result<Vec<OpenPath>> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "open files cannot be checked here"))
    }

    /// The programs that run now, with folders. Of all users, as far as the
    /// system shows them.
    fn running_programs(&self) -> io::Result<Vec<PathBuf>> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "running programs cannot be checked here"))
    }

    /// The user's programs, to explain who uses something. Never the reason to clean: a
    /// program that could not be looked at is missing.
    fn programs(&self) -> io::Result<Vec<Program>> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "running programs cannot be checked here"))
    }
}

/// How long one look at the running programs is used for. Looking is slow enough
/// to matter when a rule matches hundreds of log files.
const MAX_AGE: Duration = Duration::from_secs(1);

/// The full check before a cleanup: the rule's processes and lock files, then
/// open files. Without a list of open files the answer is always "unknown".
pub(crate) struct Activity<'a> {
    probe: &'a dyn InUseProbe,
    latest: Option<Snapshot>,
}

struct Snapshot {
    taken: Instant,
    processes: io::Result<Vec<String>>,
    open: OpenFiles,
}

/// What programs have open at one moment, for asking about many places.
pub(crate) struct OpenFiles(
    /// Folded paths with the name of the program, in order.
    io::Result<Vec<(Vec<String>, String)>>,
);

impl OpenFiles {
    pub fn take(probe: &dyn InUseProbe) -> Self {
        Self(probe.open_paths().map(|paths| {
            let mut open: Vec<_> =
                paths.into_iter().filter_map(|p| Some((open_key(&p.path)?, p.process))).collect();
            open.sort();
            open
        }))
    }

    /// Whether anybody uses `path` or something in it.
    pub fn check(&self, path: &Path) -> InUse {
        let open = match &self.0 {
            Ok(open) => open,
            Err(e) => return InUse::Unknown { reason: e.to_string() },
        };
        let Ok(key) = path_key(path) else {
            return InUse::Unknown { reason: "its path is not valid text".into() };
        };
        // What is inside of a folder comes right after the folder itself.
        let first = open.get(open.partition_point(|(used, _)| *used < key));
        match first.filter(|(used, _)| used.starts_with(&key)) {
            Some((_, process)) => InUse::Yes { evidence: format!("{process} is using it") },
            None => InUse::No,
        }
    }
}

impl Snapshot {
    fn take(probe: &dyn InUseProbe) -> Self {
        let taken = Instant::now();
        let open = OpenFiles::take(probe);
        Self { taken, processes: probe.running_processes(), open }
    }
}

/// Like the guard's key, but accepts names that are not valid text: a program may
/// have such a file open deep inside an item.
fn open_key(path: &Path) -> Option<Vec<String>> {
    let mut key = path_key(Path::new(&*path.to_string_lossy())).ok()?;
    if key.starts_with(&["system", "volumes", "data"].map(String::from)) {
        key.drain(..3);
    }
    Some(key)
}

impl<'a> Activity<'a> {
    pub fn new(probe: &'a dyn InUseProbe) -> Self {
        Self { probe, latest: None }
    }

    /// Whether anybody uses one of `paths`, or the app that owns them.
    pub fn check(
        &mut self,
        rule: &Rule,
        guard: &PathGuard,
        paths: &[&Path],
    ) -> Result<InUse, globset::Error> {
        // As things are now, so nothing that an earlier look remembers.
        let (home, nothing) = (guard.home(), OffLimits::default());
        let by_rule = check_in_use(rule, &Expander::new(home, &nothing), &self.latest().processes)?;
        Ok(if by_rule.is_clear() { self.check_open(paths) } else { by_rule })
    }

    /// Whether anybody uses one of `paths`.
    pub fn check_open(&mut self, paths: &[&Path]) -> InUse {
        let open = &self.latest().open;
        // Also if there is no path to ask about: a tool may work somewhere else.
        if let Err(e) = &open.0 {
            return InUse::Unknown { reason: e.to_string() };
        }
        // The first one that is not idle decides.
        let busy = paths.iter().map(|path| open.check(path)).find(|state| !state.is_clear());
        busy.unwrap_or(InUse::No)
    }

    fn latest(&mut self) -> &Snapshot {
        let latest = match self.latest.take() {
            Some(snapshot) if snapshot.taken.elapsed() < MAX_AGE => snapshot,
            _ => Snapshot::take(self.probe),
        };
        self.latest.insert(latest)
    }
}

/// What the processes `pids` have open, from `inspect`. A process that ended in the
/// meantime has nothing open. One that macOS does not let a user inspect, although it
/// runs under the user's id, is left out: such a process belongs to macOS, which sandboxes
/// it, and would otherwise keep every item from being cleaned. Any other error makes the
/// whole answer unknown, so nothing is cleaned.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn gather<P: Copy>(
    pids: Vec<P>,
    inspect: impl Fn(P) -> io::Result<Vec<OpenPath>>,
    name: impl Fn(P) -> String,
) -> io::Result<Vec<OpenPath>> {
    let mut out = Vec::new();
    for pid in pids {
        match inspect(pid) {
            Ok(paths) => out.extend(paths),
            Err(e) if is_gone(&e) || is_not_allowed(&e) => {}
            Err(e) => {
                let name = name(pid);
                return Err(io::Error::new(
                    e.kind(),
                    format!("cannot see the open files of {name}: {e}"),
                ));
            }
        }
    }
    Ok(out)
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn is_gone(error: &io::Error) -> bool {
    error.raw_os_error() == Some(rustix::io::Errno::SRCH.raw_os_error())
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn is_not_allowed(error: &io::Error) -> bool {
    use rustix::io::Errno;
    [Errno::PERM, Errno::ACCESS]
        .iter()
        .any(|errno| error.raw_os_error() == Some(errno.raw_os_error()))
}

/// Asks the operating system. Implemented on macOS only for now; elsewhere every
/// check comes back as [`InUse::Unknown`].
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemProbe;

impl InUseProbe for SystemProbe {
    #[cfg(target_os = "macos")]
    fn running_processes(&self) -> io::Result<Vec<String>> {
        macos::running_processes()
    }

    #[cfg(not(target_os = "macos"))]
    fn running_processes(&self) -> io::Result<Vec<String>> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "process checks are only available on macOS",
        ))
    }

    #[cfg(target_os = "macos")]
    fn open_paths(&self) -> io::Result<Vec<OpenPath>> {
        macos::open_paths()
    }

    #[cfg(target_os = "macos")]
    fn running_programs(&self) -> io::Result<Vec<PathBuf>> {
        Ok(macos::all_pids()?.into_iter().filter_map(macos::executable_path).collect())
    }

    #[cfg(target_os = "macos")]
    fn programs(&self) -> io::Result<Vec<Program>> {
        macos::programs()
    }
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
pub(crate) mod macos {
    use std::{
        ffi::{OsStr, c_int, c_void},
        io,
        os::unix::ffi::OsStrExt,
        path::PathBuf,
    };

    use super::{OpenPath, Program};
    use crate::{
        free::sockets::{self, SocketState},
        memory,
    };

    pub fn running_processes() -> io::Result<Vec<String>> {
        Ok(all_pids()?.into_iter().filter_map(executable_name).collect())
    }

    /// The running processes of all users.
    pub fn all_pids() -> io::Result<Vec<libc::pid_t>> {
        // SAFETY: a null buffer asks only for the number of processes.
        let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
        if count <= 0 {
            return Err(io::Error::last_os_error());
        }
        // Leave room for processes that start between the two calls.
        let mut pids = vec![0 as libc::pid_t; count as usize + 64];
        let bytes = (pids.len() * size_of::<libc::pid_t>()) as libc::c_int;
        // SAFETY: `pids` is valid for writes of `bytes` bytes.
        let count = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast::<c_void>(), bytes) };
        if count <= 0 {
            return Err(io::Error::last_os_error());
        }
        pids.truncate(count as usize);
        Ok(pids)
    }

    fn executable_name(pid: libc::pid_t) -> Option<String> {
        Some(executable_path(pid)?.file_name()?.to_str()?.to_string())
    }

    /// `None` for the kernel and for processes that already ended.
    pub fn executable_path(pid: libc::pid_t) -> Option<PathBuf> {
        let mut buffer = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        // SAFETY: `buffer` is valid for writes of its full length.
        let len = unsafe {
            libc::proc_pidpath(pid, buffer.as_mut_ptr().cast::<c_void>(), buffer.len() as u32)
        };
        let path = buffer.get(..usize::try_from(len).ok()?)?;
        (!path.is_empty()).then(|| PathBuf::from(OsStr::from_bytes(path)))
    }

    // From <sys/proc_info.h>; not in the libc crate.
    const PROC_ALL_PIDS: u32 = 1;
    const PROC_UID_ONLY: u32 = 4;
    const PROC_PIDFDVNODEPATHINFO: c_int = 2;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct ProcFileInfo {
        open_flags: u32,
        status: u32,
        offset: libc::off_t,
        kind: i32,
        guard_flags: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct VnodeFdInfoWithPath {
        file: ProcFileInfo,
        vnode: libc::vnode_info_path,
    }

    /// What the user's processes have open, run from and work in. Processes of
    /// other users, including root, can only be seen by root.
    pub fn open_paths() -> io::Result<Vec<OpenPath>> {
        super::gather(own_pids()?, process_paths, |pid| {
            executable_name(pid).unwrap_or_else(|| pid.to_string())
        })
    }

    pub fn programs() -> io::Result<Vec<Program>> {
        let look = |pid: libc::pid_t| {
            let open = process_paths(pid).ok()?.into_iter().map(|open| open.path).collect();
            let mut ports: Vec<u16> = sockets::of_process(pid)
                .unwrap_or_default()
                .iter()
                .filter(|socket| socket.state == SocketState::Listening)
                .map(|socket| socket.local.port())
                .collect();
            ports.sort_unstable();
            ports.dedup();
            let parent = memory::process(pid).map(|process| process.parent);
            Some(Program {
                name: executable_name(pid)?,
                parent: parent.filter(|&pid| pid > 0).and_then(executable_name),
                folder: working_folder(pid).ok().flatten(),
                ports,
                open,
            })
        };
        Ok(own_pids()?.into_iter().filter_map(look).collect())
    }

    fn own_pids() -> io::Result<Vec<libc::pid_t>> {
        let uid = rustix::process::geteuid();
        let (kind, info) =
            if uid.is_root() { (PROC_ALL_PIDS, 0) } else { (PROC_UID_ONLY, uid.as_raw()) };
        list(|buffer, size| {
            // SAFETY: `list` passes a null buffer of size 0 or a writable one.
            unsafe { libc::proc_listpids(kind, info, buffer, size) }
        })
    }

    /// Runs a libproc call. These return 0 both for "nothing" and for an error,
    /// so only errno can tell.
    pub fn checked(call: impl FnOnce() -> c_int) -> io::Result<usize> {
        // SAFETY: errno is always valid and belongs to this thread.
        unsafe { *libc::__error() = 0 };
        let used = call();
        let error = io::Error::last_os_error();
        match usize::try_from(used) {
            Ok(used) if used > 0 || error.raw_os_error() == Some(0) => Ok(used),
            _ => Err(error),
        }
    }

    /// Calls a libproc function that fills an array and returns the bytes used,
    /// with a growing buffer until everything fits.
    fn list<T: Default + Clone>(call: impl Fn(*mut c_void, c_int) -> c_int) -> io::Result<Vec<T>> {
        let mut len = checked(|| call(std::ptr::null_mut(), 0))? / size_of::<T>() + 32;
        loop {
            let mut items = vec![T::default(); len];
            let size = len * size_of::<T>();
            let used = checked(|| call(items.as_mut_ptr().cast::<c_void>(), size as c_int))?;
            // A full buffer may mean that there was more.
            if used < size {
                items.truncate(used / size_of::<T>());
                return Ok(items);
            }
            len *= 2;
        }
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct FdInfo {
        pub fd: i32,
        pub kind: u32,
    }

    fn process_paths(pid: libc::pid_t) -> io::Result<Vec<OpenPath>> {
        let mut paths = Vec::new();

        paths.extend(working_folder(pid)?);
        paths.extend(executable_path(pid));

        for fd in open_files(pid)? {
            if fd.kind == libc::PROX_FDTYPE_VNODE as u32 {
                paths.extend(file_path(pid, fd.fd)?);
            }
        }

        let process = executable_name(pid).unwrap_or_else(|| format!("process {pid}"));
        Ok(paths.into_iter().map(|path| OpenPath { process: process.clone(), path }).collect())
    }

    pub fn working_folder(pid: libc::pid_t) -> io::Result<Option<PathBuf>> {
        let mut folders = std::mem::MaybeUninit::<libc::proc_vnodepathinfo>::zeroed();
        let size = size_of::<libc::proc_vnodepathinfo>() as c_int;
        let buffer = folders.as_mut_ptr().cast::<c_void>();
        // SAFETY: `buffer` is valid for writes of `size` bytes.
        checked(|| unsafe {
            libc::proc_pidinfo(pid, libc::PROC_PIDVNODEPATHINFO, 0, buffer, size)
        })?;
        // SAFETY: zeroed is a valid value, and the call only adds plain data.
        Ok(vnode_path(&unsafe { folders.assume_init() }.pvi_cdir))
    }

    pub fn open_files(pid: libc::pid_t) -> io::Result<Vec<FdInfo>> {
        list(|buffer, size| {
            // SAFETY: `list` passes a null buffer of size 0 or a writable one.
            unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, buffer, size) }
        })
    }

    /// `None` if the file was closed in the meantime or no longer has a path.
    fn file_path(pid: libc::pid_t, fd: i32) -> io::Result<Option<PathBuf>> {
        let mut info = std::mem::MaybeUninit::<VnodeFdInfoWithPath>::zeroed();
        let size = size_of::<VnodeFdInfoWithPath>() as c_int;
        let buffer = info.as_mut_ptr().cast::<c_void>();
        // SAFETY: `buffer` is valid for writes of `size` bytes.
        let used = checked(|| unsafe {
            libc::proc_pidfdinfo(pid, fd, PROC_PIDFDVNODEPATHINFO, buffer, size)
        });
        match used {
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => return Err(e),
            Err(_) => return Ok(None),
            Ok(_) => {}
        }
        // SAFETY: zeroed is a valid value, and the call only adds plain data.
        Ok(vnode_path(&unsafe { info.assume_init() }.vnode))
    }

    fn vnode_path(info: &libc::vnode_info_path) -> Option<PathBuf> {
        let bytes: Vec<u8> =
            info.vip_path.iter().flatten().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
        (!bytes.is_empty()).then(|| PathBuf::from(OsStr::from_bytes(&bytes)))
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use super::*;

    #[test]
    fn a_process_that_cannot_be_inspected_does_not_block_but_one_that_can_does() {
        use rustix::io::Errno;
        let open = |pid: i32| OpenPath { process: format!("p{pid}"), path: "/u/cache/x".into() };
        let inspect = |pid: i32| match pid {
            1 => Err(io::Error::from(Errno::PERM)),
            2 => Err(io::Error::from(Errno::SRCH)),
            3 => Err(io::Error::from(Errno::ACCESS)),
            9 => Err(io::Error::from(Errno::IO)),
            pid => Ok(vec![open(pid)]),
        };
        let name = |pid: i32| format!("p{pid}");
        assert_eq!(gather(vec![1, 2, 3], inspect, name).unwrap(), []);
        assert_eq!(gather(vec![1, 4, 2], inspect, name).unwrap(), [open(4)]);
        let error = gather(vec![4, 9], inspect, name).unwrap_err();
        assert!(error.to_string().contains("cannot see the open files of p9"), "{error}");

        struct Probe(Vec<OpenPath>);
        impl InUseProbe for Probe {
            fn running_processes(&self) -> io::Result<Vec<String>> {
                Ok(Vec::new())
            }
            fn open_paths(&self) -> io::Result<Vec<OpenPath>> {
                Ok(self.0.clone())
            }
        }
        let probe = Probe(gather(vec![1, 4], inspect, name).unwrap());
        let files = OpenFiles::take(&probe);
        assert_eq!(
            files.check(Path::new("/u/cache")),
            InUse::Yes { evidence: "p4 is using it".into() }
        );
        assert_eq!(files.check(Path::new("/u/other")), InUse::No);
    }

    #[test]
    fn unknown_is_not_clear() {
        assert!(InUse::No.is_clear() && InUse::NotApplicable.is_clear());
        assert!(!InUse::Unknown { reason: String::new() }.is_clear());
        assert!(!InUse::Yes { evidence: String::new() }.is_clear());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn finds_this_test_process() {
        let me = std::env::current_exe().unwrap();
        let me = me.file_name().unwrap().to_str().unwrap().to_string();
        assert!(SystemProbe.running_processes().unwrap().contains(&me));
        let programs = SystemProbe.running_programs().unwrap();
        assert!(programs.iter().any(|path| path.ends_with(&me)));

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let programs = SystemProbe.programs().unwrap();
        let program = programs.iter().find(|p| p.ports.contains(&port)).unwrap();
        assert_eq!(program.name, me);
        assert!(program.parent.is_some() && !program.open.is_empty());
        let folder = program.folder.as_ref().unwrap().canonicalize().unwrap();
        assert_eq!(folder, std::env::current_dir().unwrap().canonicalize().unwrap());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn finds_open_files_working_folders_and_programs() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().canonicalize().unwrap();
        let file = std::fs::File::create(dir.join("open")).unwrap();
        let uses = |path: &Path| {
            let key = open_key(path).unwrap();
            let open = SystemProbe.open_paths().unwrap();
            open.iter().any(|p| open_key(&p.path).is_some_and(|used| used == key))
        };
        assert!(uses(&dir.join("open")));
        drop(file);
        assert!(!uses(&dir.join("open")));
        assert!(uses(&std::env::current_dir().unwrap()));
        assert!(uses(&std::env::current_exe().unwrap().canonicalize().unwrap()));
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn is_a_stub_elsewhere() {
        for error in [
            SystemProbe.running_processes().unwrap_err(),
            SystemProbe.open_paths().unwrap_err(),
            SystemProbe.running_programs().unwrap_err(),
            SystemProbe.programs().unwrap_err(),
        ] {
            assert_eq!(error.kind(), io::ErrorKind::Unsupported);
        }
    }

    #[test]
    fn a_folder_is_in_use_if_anything_in_it_is() {
        struct Open;
        impl InUseProbe for Open {
            fn running_processes(&self) -> io::Result<Vec<String>> {
                Ok(Vec::new())
            }
            fn open_paths(&self) -> io::Result<Vec<OpenPath>> {
                let paths = ["/h/a b/x", "/h/a/deep/er/file", "/h/c", "/h/ab", "/z"];
                let open = |path: &&str| OpenPath { process: "App".into(), path: path.into() };
                Ok(paths.iter().map(open).collect())
            }
        }
        let open = OpenFiles::take(&Open);
        for (path, used) in [
            ("/h/a", true),
            ("/H/A/deep", true),
            ("/h/a/deep/er/file", true),
            ("/h/a/deep/er/file/x", false),
            ("/h/a/other", false),
            ("/h/c", true),
            ("/h/b", false),
            ("/zz", false),
        ] {
            assert_eq!(open.check(Path::new(path)) != InUse::No, used, "{path}");
        }
        assert!(matches!(open.check(Path::new("relative")), InUse::Unknown { .. }));
    }

    #[test]
    fn open_paths_are_compared_like_the_guard_does() {
        let key = |path: &str| open_key(Path::new(path));
        assert_eq!(key("/System/Volumes/Data/Users/alex/a"), key("/users/Alex/A"));
        assert_eq!(key("/private/tmp/x"), key("/tmp/x"));
        assert_eq!(key("socket"), None);
    }
}
