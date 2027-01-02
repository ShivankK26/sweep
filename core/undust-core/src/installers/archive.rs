//! Reads what is in downloaded archives, without unpacking them: the table of contents of
//! a zip or a flat package, and single small files in it.
//!
//! These are files from the internet, so nothing in them is trusted. Every size is
//! limited, every offset is checked by reading, and nothing is ever written.

use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
};

use flate2::read::{DeflateDecoder, ZlibDecoder};
use roxmltree::{Document, Node};

/// Of a table of contents. Those of installers have a few kilobytes, that of Xcode has less
/// than this too.
const MAX_CONTENTS: u64 = 32 << 20;

/// Of a single file that says what an installer is.
pub const MAX_FILE: u64 = 1 << 20;

fn broken(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

/// Reads exactly these bytes, or fails if there are fewer or too many.
fn bytes_at(file: &mut File, offset: u64, length: u64, max: u64) -> io::Result<Vec<u8>> {
    if length > max {
        return Err(broken("a part of it is too large"));
    }
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = Vec::new();
    file.take(length).read_to_end(&mut bytes)?;
    if bytes.len() as u64 == length { Ok(bytes) } else { Err(broken("it is cut off")) }
}

/// Everything a decoder gives, unless that is more than `max`.
fn limited(from: impl Read, max: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    from.take(max + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max { Err(broken("a part of it is too large")) } else { Ok(bytes) }
}

fn u16_at(bytes: &[u8], at: usize) -> io::Result<u64> {
    let part = bytes.get(at..at + 2).ok_or_else(|| broken("it is cut off"))?;
    Ok(u16::from_le_bytes(part.try_into().expect("two bytes")).into())
}

fn u32_at(bytes: &[u8], at: usize) -> io::Result<u64> {
    let part = bytes.get(at..at + 4).ok_or_else(|| broken("it is cut off"))?;
    Ok(u32::from_le_bytes(part.try_into().expect("four bytes")).into())
}

fn u64_at(bytes: &[u8], at: usize) -> io::Result<u64> {
    let part = bytes.get(at..at + 8).ok_or_else(|| broken("it is cut off"))?;
    Ok(u64::from_le_bytes(part.try_into().expect("eight bytes")))
}

/// "This number did not fit, look for it elsewhere."
const IN_ZIP64: u64 = 0xffff_ffff;

/// The end of a zip: its last record, and the longest comment that can follow.
const ZIP_END: u64 = 22;
const ZIP_TAIL: u64 = ZIP_END + 0xffff;

pub struct Zip {
    file: File,
    pub entries: Vec<ZipEntry>,
}

pub struct ZipEntry {
    /// With `/` between folders, and at the end of a folder.
    pub name: String,
    is_encrypted: bool,
    method: u64,
    packed: u64,
    offset: u64,
}

impl Zip {
    pub fn open(mut file: File) -> io::Result<Self> {
        let length = file.seek(SeekFrom::End(0))?;
        let start = length.saturating_sub(ZIP_TAIL);
        let tail = bytes_at(&mut file, start, length - start, ZIP_TAIL)?;
        let end = (0..tail.len().saturating_sub(ZIP_END as usize - 1))
            .rev()
            .find(|&at| {
                tail[at..].starts_with(b"PK\x05\x06")
                    && u16_at(&tail, at + 20)
                        .is_ok_and(|comment| at as u64 + ZIP_END + comment <= tail.len() as u64)
            })
            .ok_or_else(|| broken("it is not a zip archive"))?;
        let (mut size, mut offset) = (u32_at(&tail, end + 12)?, u32_at(&tail, end + 16)?);
        if size == IN_ZIP64 || offset == IN_ZIP64 {
            let locator = end.checked_sub(20).and_then(|at| tail.get(at..end));
            let locator = locator
                .filter(|record| record.starts_with(b"PK\x06\x07"))
                .ok_or_else(|| broken("it is cut off"))?;
            let end = bytes_at(&mut file, u64_at(locator, 8)?, 56, 56)?;
            if !end.starts_with(b"PK\x06\x06") {
                return Err(broken("its table of contents is damaged"));
            }
            (size, offset) = (u64_at(&end, 40)?, u64_at(&end, 48)?);
        }
        let table = bytes_at(&mut file, offset, size, MAX_CONTENTS)?;

        let mut entries = Vec::new();
        let mut rest = table.as_slice();
        while !rest.is_empty() {
            let length = |at| u16_at(rest, at).map(|length| length as usize);
            let (name, extra, comment) = (length(28)?, length(30)?, length(32)?);
            let record = rest.get(..46 + name + extra + comment);
            let record = record
                .filter(|record| record.starts_with(b"PK\x01\x02"))
                .ok_or_else(|| broken("its table of contents is damaged"))?;
            let (mut packed, mut offset) = (u32_at(record, 20)?, u32_at(record, 42)?);
            if packed == IN_ZIP64 || offset == IN_ZIP64 {
                // In this order, and only those that did not fit.
                let mut long = zip64(&record[46 + name..46 + name + extra]).unwrap_or_default();
                let mut next = || {
                    let (number, rest) = long.split_first_chunk::<8>()?;
                    long = rest;
                    Some(u64::from_le_bytes(*number))
                };
                if u32_at(record, 24)? == IN_ZIP64 {
                    next();
                }
                for number in [&mut packed, &mut offset] {
                    if *number == IN_ZIP64 {
                        *number = next().ok_or_else(|| broken("it is cut off"))?;
                    }
                }
            }
            entries.push(ZipEntry {
                name: String::from_utf8_lossy(&record[46..46 + name]).into_owned(),
                is_encrypted: u16_at(record, 8)? & 1 != 0,
                method: u16_at(record, 10)?,
                packed,
                offset,
            });
            rest = &rest[record.len()..];
        }
        Ok(Self { file, entries })
    }

    /// The content of a small file.
    pub fn read(&mut self, name: &str) -> io::Result<Vec<u8>> {
        let entry = self.entries.iter().find(|entry| entry.name == name);
        let entry = entry.ok_or(io::ErrorKind::NotFound)?;
        if entry.is_encrypted {
            return Err(broken("it needs a password"));
        }
        let header = bytes_at(&mut self.file, entry.offset, 30, 30)?;
        if !header.starts_with(b"PK\x03\x04") {
            return Err(broken("its table of contents is damaged"));
        }
        let start = entry.offset.checked_add(30 + u16_at(&header, 26)? + u16_at(&header, 28)?);
        let start = start.ok_or_else(|| broken("it is cut off"))?;
        let packed = bytes_at(&mut self.file, start, entry.packed, MAX_FILE)?;
        match entry.method {
            0 => Ok(packed),
            8 => limited(DeflateDecoder::new(packed.as_slice()), MAX_FILE),
            _ => Err(broken("it is packed in a way that Undust does not know")),
        }
    }
}

/// The numbers of a zip entry that are too large for their usual place.
fn zip64(mut extra: &[u8]) -> Option<&[u8]> {
    while extra.len() >= 4 {
        let (id, length) = (u16_at(extra, 0).ok()?, u16_at(extra, 2).ok()? as usize);
        let field = extra.get(4..4 + length)?;
        if id == 1 {
            return Some(field);
        }
        extra = &extra[4 + length..];
    }
    None
}

/// Whether a file is an archive in Apple's `xar` format, as flat packages and `.xip` are.
pub fn is_xar(file: &mut File) -> bool {
    bytes_at(file, 0, 4, 4).is_ok_and(|start| start == b"xar!")
}

/// The files with one of these names in a `xar` archive, wherever they are in it.
pub fn read_xar(file: &mut File, names: &[&str]) -> io::Result<Vec<Vec<u8>>> {
    let header = bytes_at(file, 0, 28, 28)?;
    if !header.starts_with(b"xar!") {
        return Err(broken("it is not a package"));
    }
    let start = u64::from(u16::from_be_bytes([header[4], header[5]]));
    let packed = u64::from_be_bytes(header[8..16].try_into().expect("eight bytes"));
    let table = bytes_at(file, start, packed, MAX_CONTENTS)?;
    let table = limited(ZlibDecoder::new(table.as_slice()), MAX_CONTENTS)?;
    let table = std::str::from_utf8(&table).map_err(|_| broken("it is not valid text"))?;
    let table = Document::parse(table).map_err(|_| broken("its table of contents is damaged"))?;
    let heap = start.checked_add(packed).ok_or_else(|| broken("it is cut off"))?;

    let mut found = Vec::new();
    for entry in table.descendants().filter(|node| node.has_tag_name("file")) {
        let Some(data) = child(entry, "data") else { continue };
        if !child(entry, "name").and_then(|name| name.text()).is_some_and(|n| names.contains(&n)) {
            continue;
        }
        let number = |name| child(data, name)?.text()?.trim().parse::<u64>().ok();
        let place = number("offset").and_then(|offset| offset.checked_add(heap));
        let (Some(offset), Some(length)) = (place, number("length")) else {
            return Err(broken("its table of contents is damaged"));
        };
        let packed = bytes_at(file, offset, length, MAX_FILE)?;
        let style = child(data, "encoding").and_then(|encoding| encoding.attribute("style"));
        found.push(match style {
            None | Some("application/octet-stream") => packed,
            // It says gzip and means zlib.
            Some("application/x-gzip") => limited(ZlibDecoder::new(packed.as_slice()), MAX_FILE)?,
            Some(_) => return Err(broken("it is packed in a way that Undust does not know")),
        });
    }
    Ok(found)
}

fn child<'a, 'input>(node: Node<'a, 'input>, name: &str) -> Option<Node<'a, 'input>> {
    node.children().find(|child| child.has_tag_name(name))
}

/// Whether a disk image is finished: compressed, or at least made to be given to others. Then
/// it ends with a record that says where the table of its blocks is. An image that can still
/// be written to has no such table, and one with a password hides it.
pub fn is_finished_image(file: &mut File) -> io::Result<bool> {
    let length = file.seek(SeekFrom::End(0))?;
    let Some(start) = length.checked_sub(512) else { return Ok(false) };
    let end = bytes_at(file, start, 512, 512)?;
    let table = u64::from_be_bytes(end[224..232].try_into().expect("eight bytes"));
    Ok(end.starts_with(b"koly") && (1..=start).contains(&table))
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use std::io::Write;

    use flate2::{Compression, write::ZlibEncoder};

    use super::*;

    fn file(bytes: &[u8]) -> File {
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(bytes).unwrap();
        file
    }

    fn xar(table: &str) -> Vec<u8> {
        let mut packed = ZlibEncoder::new(Vec::new(), Compression::fast());
        packed.write_all(table.as_bytes()).unwrap();
        let packed = packed.finish().unwrap();
        let mut out = b"xar!\0\x1c\0\x01".to_vec();
        out.extend((packed.len() as u64).to_be_bytes());
        out.extend((table.len() as u64).to_be_bytes());
        out.extend([0; 4]);
        out.extend(packed);
        out.extend(b"heap");
        out
    }

    fn read(table: &str) -> io::Result<Vec<Vec<u8>>> {
        read_xar(&mut file(&xar(table)), &["PackageInfo"])
    }

    #[test]
    fn a_damaged_package_is_an_error_and_not_a_crash() {
        let table = |offset: &str, length: &str, style: &str| {
            format!(
                "<xar><toc><file><name>PackageInfo</name><data><offset>{offset}</offset>\
                 <length>{length}</length><encoding style=\"{style}\"/></data></file></toc></xar>"
            )
        };
        let raw = "application/octet-stream";
        assert_eq!(read(&table("1", "3", raw)).unwrap(), [b"eap"]);
        for (offset, length, style) in [
            ("2", "3", raw),
            ("0", "99999999999", raw),
            ("18446744073709551615", "1", raw),
            ("-1", "1", raw),
            ("0", "4", "application/x-gzip"),
            ("0", "4", "application/x-lzma"),
        ] {
            assert!(read(&table(offset, length, style)).is_err(), "{offset} {length} {style}");
        }
        assert!(read("<xar>").is_err());
        assert!(read("<!DOCTYPE a [<!ENTITY b \"c\">]><xar>&b;</xar>").is_err());
        assert_eq!(read("<xar/>").unwrap().len(), 0);
        for bytes in [&b""[..], b"xar!", b"PK\x05\x06", &[b'x'; 100]] {
            assert!(read_xar(&mut file(bytes), &[]).is_err());
            assert!(Zip::open(file(bytes)).is_err());
            assert!(!is_finished_image(&mut file(bytes)).unwrap());
        }
    }

    #[test]
    fn a_table_that_grows_without_end_is_refused() {
        // Small, because the tests for memory use run at the same time in this process.
        assert_eq!(limited(io::repeat(7).take(1000), 1000).unwrap().len(), 1000);
        assert!(limited(io::repeat(7), 1000).is_err());
        // Deep instead of long.
        let _ = read(&"<a>".repeat(20_000));
    }

    #[test]
    fn a_cut_off_zip_is_an_error_wherever_it_ends() {
        let mut zip = b"PK\x03\x04".to_vec();
        zip.extend([0; 22]);
        zip.extend([1, 0, 0, 0]);
        zip.extend(b"ahi");
        let start = zip.len() as u32;
        let mut record = b"PK\x01\x02".to_vec();
        record.resize(46, 0);
        record[20] = 2;
        record[28] = 1;
        record.push(b'a');
        zip.extend(&record);
        zip.extend(b"PK\x05\x06\0\0\0\0\x01\0\x01\0");
        zip.extend((record.len() as u32).to_le_bytes());
        zip.extend(start.to_le_bytes());
        zip.extend([0, 0]);

        let mut whole = Zip::open(file(&zip)).unwrap();
        assert_eq!(whole.entries.len(), 1);
        assert_eq!(whole.read("a").unwrap(), b"hi");
        assert!(whole.read("b").is_err());
        for end in 0..zip.len() {
            assert!(Zip::open(file(&zip[..end])).is_err(), "{end}");
        }
        // Every byte of the table can be wrong. Nothing may panic.
        for at in start as usize..zip.len() {
            for value in [0, 1, 0x7f, 0xff] {
                let mut zip = zip.clone();
                zip[at] = value;
                if let Ok(mut zip) = Zip::open(file(&zip)) {
                    let _ = zip.read("a");
                }
            }
        }
    }
}
