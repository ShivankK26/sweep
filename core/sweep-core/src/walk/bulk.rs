//! Listing with `getattrlistbulk`, and what only macOS knows about a file.
//!
//! The calls and the layout of their answers are described in the manual pages
//! getattrlist(2) and getattrlistbulk(2).

use std::{
    ffi::{CString, OsStr, OsString, c_void},
    io,
    os::{
        fd::{AsRawFd, BorrowedFd},
        unix::ffi::{OsStrExt, OsStringExt},
    },
};

use libc::{attrgroup_t, attrlist};

use super::{Entry, Kind, Listing, RepeatGuard, Sharing};

/// Room for a few hundred files per call.
const BUFFER: usize = 128 * 1024;

// Missing in the libc crate. From <sys/attr.h> and <sys/stat.h>.
const ATTR_CMN_ERROR: attrgroup_t = 0x2000_0000;
const ATTR_DIR_MOUNTSTATUS: attrgroup_t = 0x4;
const ATTR_DIR_ALLOCSIZE: attrgroup_t = 0x8;
const ATTR_CMNEXT_CLONE_REFCNT: attrgroup_t = 0x1000;
const EF_MAY_SHARE_BLOCKS: u64 = 0x1;
const EF_SHARES_ALL_BLOCKS: u64 = 0x40;
const SF_FIRMLINK: u32 = 0x0080_0000;
const SF_DATALESS: u32 = 0x4000_0000;

/// Object types from <sys/vnode.h>.
const VREG: u32 = 1;
const VDIR: u32 = 2;

const COMMON: attrgroup_t = libc::ATTR_CMN_NAME
    | libc::ATTR_CMN_DEVID
    | libc::ATTR_CMN_OBJTYPE
    | libc::ATTR_CMN_MODTIME
    | libc::ATTR_CMN_CHGTIME
    | libc::ATTR_CMN_ACCESSMASK
    | libc::ATTR_CMN_FLAGS
    | libc::ATTR_CMN_FILEID;
/// Nice to have. A file system may not know it.
const ACCESSED: attrgroup_t = libc::ATTR_CMN_ACCTIME;
const FILE: attrgroup_t =
    libc::ATTR_FILE_LINKCOUNT | libc::ATTR_FILE_ALLOCSIZE | libc::ATTR_FILE_DATALENGTH;
const FOLDER: attrgroup_t = ATTR_DIR_MOUNTSTATUS | ATTR_DIR_ALLOCSIZE;
const SHARING: attrgroup_t = libc::ATTR_CMNEXT_PRIVATESIZE
    | libc::ATTR_CMNEXT_CLONEID
    | libc::ATTR_CMNEXT_EXT_FLAGS
    | ATTR_CMNEXT_CLONE_REFCNT;

/// Listing a folder that is only in the cloud makes macOS download it.
pub fn is_cloud_only(flags: u32) -> bool {
    flags & SF_DATALESS != 0
}

/// A firmlink shows a folder of another volume, like `/Users`.
fn is_firmlink(flags: u32) -> bool {
    flags & SF_FIRMLINK != 0
}

fn request(
    common: attrgroup_t,
    folder: attrgroup_t,
    file: attrgroup_t,
    more: attrgroup_t,
) -> attrlist {
    attrlist {
        bitmapcount: libc::ATTR_BIT_MAP_COUNT,
        reserved: 0,
        commonattr: libc::ATTR_CMN_RETURNED_ATTRS | common,
        volattr: 0,
        dirattr: folder,
        fileattr: file,
        // Means "more common attributes" with FSOPT_ATTR_CMN_EXTENDED.
        forkattr: more,
    }
}

/// Reused between folders.
#[derive(Default)]
pub struct Buffer(Vec<u8>);

impl Buffer {
    /// Any problem with the folder as a whole is an error, so that it can be
    /// listed another way.
    pub fn list(&mut self, dir: BorrowedFd<'_>) -> io::Result<Listing> {
        self.0.resize(BUFFER, 0);
        let mut listing = Listing::default();
        let mut repeats = RepeatGuard::default();
        loop {
            let count = self.fill(dir)?;
            if count == 0 {
                return Ok(listing);
            }
            let mut rest = &self.0[..];
            for _ in 0..count {
                let length = Fields(rest).u32()? as usize;
                let (record, after) = rest.split_at_checked(length).ok_or_else(malformed)?;
                rest = after;
                let (name, entry) = parse(record)?;
                repeats.check(&name)?;
                match entry {
                    Ok(mut entry) => {
                        // Working this out takes macOS longer than everything else
                        // together, so only ask about files that may be clones.
                        if let Some(sharing) = entry.sharing.as_mut().filter(|s| s.shared) {
                            *sharing = sharing_at(dir, &name).unwrap_or(*sharing);
                        }
                        listing.entries.push(Entry { name, ..entry });
                    }
                    // Removed by its owner while we were looking.
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(e) => listing.failed.push((name, e)),
                }
            }
        }
    }

    /// Gets the next records and returns how many. 0 is the end.
    #[allow(unsafe_code)]
    fn fill(&mut self, dir: BorrowedFd<'_>) -> io::Result<usize> {
        let mut request =
            request(COMMON | ACCESSED | ATTR_CMN_ERROR, FOLDER, FILE, libc::ATTR_CMNEXT_EXT_FLAGS);
        loop {
            // SAFETY: `request` has the type the call expects, and the buffer is
            // writable for the given length.
            let count = unsafe {
                libc::getattrlistbulk(
                    dir.as_raw_fd(),
                    (&raw mut request).cast::<c_void>(),
                    self.0.as_mut_ptr().cast::<c_void>(),
                    self.0.len(),
                    u64::from(libc::FSOPT_ATTR_CMN_EXTENDED),
                )
            };
            match usize::try_from(count) {
                Ok(count) => return Ok(count),
                Err(_) => {
                    let error = io::Error::last_os_error();
                    if error.kind() != io::ErrorKind::Interrupted {
                        return Err(error);
                    }
                }
            }
        }
    }
}

/// How the file `name` in `dir` shares its data. `None` if macOS does not say.
#[allow(unsafe_code)]
pub fn sharing_at(dir: BorrowedFd<'_>, name: &OsStr) -> Option<Sharing> {
    let name = CString::new(name.as_bytes()).ok()?;
    let mut request = request(0, 0, 0, SHARING);
    let mut buffer = [0u8; 256];
    // SAFETY: `name` ends with a NUL, `request` has the type the call expects,
    // and the buffer is writable for the given length.
    let result = unsafe {
        libc::getattrlistat(
            dir.as_raw_fd(),
            name.as_ptr(),
            (&raw mut request).cast::<c_void>(),
            buffer.as_mut_ptr().cast::<c_void>(),
            buffer.len(),
            (libc::FSOPT_ATTR_CMN_EXTENDED | libc::FSOPT_NOFOLLOW).into(),
        )
    };
    if result != 0 {
        return None;
    }
    let mut fields = Fields(&buffer);
    let length = fields.u32().ok()? as usize;
    fields = Fields(buffer.get(size_of::<u32>()..length)?);
    let returned = fields.returned().ok()?;
    fields.sharing(returned.more).ok()?
}

fn may_share(flags: u64) -> bool {
    flags & (EF_MAY_SHARE_BLOCKS | EF_SHARES_ALL_BLOCKS) != 0
}

fn malformed() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "unexpected answer from getattrlistbulk")
}

/// Which attributes a record has. A file system may leave some out.
struct Returned {
    common: attrgroup_t,
    folder: attrgroup_t,
    file: attrgroup_t,
    more: attrgroup_t,
}

/// Reads a record from front to back. Attributes come in the order of their
/// bits, apart from the error, which is first.
struct Fields<'a>(&'a [u8]);

impl Fields<'_> {
    fn take<const N: usize>(&mut self) -> io::Result<[u8; N]> {
        let (value, rest) = self.0.split_first_chunk().ok_or_else(malformed)?;
        self.0 = rest;
        Ok(*value)
    }

    fn u32(&mut self) -> io::Result<u32> {
        self.take().map(u32::from_ne_bytes)
    }

    fn u64(&mut self) -> io::Result<u64> {
        self.take().map(u64::from_ne_bytes)
    }

    fn time(&mut self) -> io::Result<(i64, i64)> {
        Ok((self.take().map(i64::from_ne_bytes)?, self.take().map(i64::from_ne_bytes)?))
    }

    fn returned(&mut self) -> io::Result<Returned> {
        let common = self.u32()?;
        let _volume = self.u32()?;
        Ok(Returned { common, folder: self.u32()?, file: self.u32()?, more: self.u32()? })
    }

    fn sharing(&mut self, returned: attrgroup_t) -> io::Result<Option<Sharing>> {
        let has = |attribute| returned & attribute != 0;
        let private = has(libc::ATTR_CMNEXT_PRIVATESIZE).then(|| self.u64()).transpose()?;
        let clone_id = has(libc::ATTR_CMNEXT_CLONEID).then(|| self.u64()).transpose()?;
        let flags = has(libc::ATTR_CMNEXT_EXT_FLAGS).then(|| self.u64()).transpose()?;
        let clones = has(ATTR_CMNEXT_CLONE_REFCNT).then(|| self.u32()).transpose()?;
        Ok(private.zip(flags).map(|(private, flags)| Sharing {
            shared: may_share(flags),
            private,
            clone_id: clone_id.unwrap_or(0),
            clones,
        }))
    }
}

/// Reads one record: a name, and either its metadata (still without the name and
/// details about clones) or why there is none.
fn parse(record: &[u8]) -> io::Result<(OsString, io::Result<Entry>)> {
    let mut fields = Fields(record);
    let _length = fields.u32()?;
    let returned = fields.returned()?;
    let error = if returned.common & ATTR_CMN_ERROR != 0 { fields.u32()? } else { 0 };
    if returned.common & libc::ATTR_CMN_NAME == 0 {
        return Err(malformed());
    }

    // The name is further back, at an offset from its own field.
    let base = record.len() - fields.0.len();
    let offset = i32::from_ne_bytes(fields.take()?);
    let length = fields.u32()? as usize;
    let start = usize::try_from(offset).ok().and_then(|o| base.checked_add(o));
    let name = start
        .and_then(|start| record.get(start..start.checked_add(length)?))
        .and_then(|name| name.split(|&byte| byte == 0).next())
        .filter(|name| !name.is_empty() && !name.contains(&b'/'))
        .map(|name| OsString::from_vec(name.to_vec()))
        .ok_or_else(malformed)?;
    if error != 0 {
        return Ok((name, Err(io::Error::from_raw_os_error(error as i32))));
    }
    if returned.common & COMMON != COMMON {
        return Err(malformed());
    }

    let device = i32::from_ne_bytes(fields.take()?);
    let kind = match fields.u32()? {
        VREG => Kind::File,
        VDIR => Kind::Folder,
        _ => Kind::Other,
    };
    let modified = fields.time()?;
    let changed = fields.time()?;
    let accessed = (returned.common & ACCESSED != 0).then(|| fields.time()).transpose()?;
    let mode = fields.u32()? & 0o7777;
    let flags = fields.u32()?;
    let inode = fields.u64()?;

    let mut entry = Entry {
        name: OsString::new(),
        kind,
        // The same conversion as in std's `MetadataExt::dev`.
        id: (device as u64, inode),
        mode,
        links: 1,
        logical: 0,
        allocated: 0,
        modified,
        changed,
        accessed: accessed.filter(|_| kind == Kind::File),
        cloud_only: is_cloud_only(flags),
        covered: is_firmlink(flags),
        sharing: None,
    };
    if kind == Kind::Folder {
        if returned.folder & FOLDER != FOLDER {
            return Err(malformed());
        }
        // Something is mounted here, or would be as soon as we look inside.
        entry.covered |= fields.u32()? != 0;
        entry.allocated = fields.u64()?;
    } else {
        if returned.file & FILE != FILE {
            return Err(malformed());
        }
        entry.links = fields.u32()?.into();
        // Whole blocks, like stat.
        entry.allocated = fields.u64()?.div_ceil(512).saturating_mul(512);
        entry.logical = fields.u64()?;
        if returned.more & libc::ATTR_CMNEXT_EXT_FLAGS != 0 {
            let shared = may_share(fields.u64()?);
            // If it shares data, nothing more is known here, so assume all of it.
            let private = if shared { 0 } else { entry.allocated };
            entry.sharing = (kind == Kind::File && entry.allocated > 0).then_some(Sharing {
                shared,
                private,
                clone_id: 0,
                clones: None,
            });
        }
    }
    Ok((name, Ok(entry)))
}
