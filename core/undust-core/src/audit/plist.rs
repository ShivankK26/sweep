//! Reads property lists that other programs wrote, so nothing in them is
//! trusted: size, nesting and expansion are all limited.

use std::{
    fs::{self, File},
    io::{self, Cursor, Read},
    path::Path,
};

use plist::{
    Value,
    stream::{Event, Reader},
};

use super::assess::is_on_network;

/// A file with settings for launchd is a few kilobytes. The background items
/// database of a busy Mac is a few megabytes.
pub const MAX_CONFIG: u64 = 1 << 20;
pub const MAX_DATABASE: u64 = 64 << 20;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ReadError {
    #[error("it does not exist")]
    Missing,
    #[error("access was denied")]
    NoAccess,
    #[error("it is not a regular file")]
    NotAFile,
    #[error("it is on a server, and Undust does not connect to it")]
    OnServer,
    #[error("it is too large")]
    TooLarge,
    #[error("its content makes no sense ({0})")]
    Malformed(String),
    #[error("{0} of its entries could not be understood")]
    Partly(usize),
    #[error("{0}")]
    Io(String),
}

impl From<io::Error> for ReadError {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => Self::Missing,
            io::ErrorKind::PermissionDenied => Self::NoAccess,
            _ => Self::Io(e.to_string()),
        }
    }
}

pub fn read(path: &Path, max: u64) -> Result<Value, ReadError> {
    parse(&read_bytes(path, max)?)
}

/// The content of an ordinary file, unless it is larger than `max` bytes.
pub fn read_bytes(path: &Path, max: u64) -> Result<Vec<u8>, ReadError> {
    if is_on_network(path) {
        return Err(ReadError::OnServer);
    }
    // Opening a pipe would wait for ever.
    if !fs::metadata(path)?.is_file() {
        return Err(ReadError::NotAFile);
    }
    let mut bytes = Vec::new();
    File::open(path)?.take(max + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err(ReadError::TooLarge);
    }
    Ok(bytes)
}

pub fn parse(bytes: &[u8]) -> Result<Value, ReadError> {
    // A binary property list may use one object many times, so that a tiny file
    // becomes gigabytes. An honest one hardly grows. The crate limits nesting.
    let mut budget = bytes.len().saturating_mul(8).saturating_add(4096);
    let mut events = Reader::new(Cursor::new(bytes));
    let mut too_large = false;
    let limited = std::iter::from_fn(|| {
        let event = events.next()?;
        let cost = match &event {
            Ok(Event::String(text)) => 1 + text.len(),
            Ok(Event::Data(data)) => 1 + data.len(),
            _ => 1,
        };
        match budget.checked_sub(cost) {
            Some(left) => budget = left,
            None => {
                too_large = true;
                return None;
            }
        }
        Some(event)
    });
    let value = Value::from_events(limited);
    if too_large {
        return Err(ReadError::TooLarge);
    }
    value.map_err(|e| ReadError::Malformed(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A binary property list of arrays that each hold the next one twice.
    fn doubling(levels: u8) -> Vec<u8> {
        let mut out = b"bplist00".to_vec();
        let mut offsets = Vec::new();
        for level in 0..levels {
            offsets.push(out.len() as u8);
            out.extend([0xa2, level + 1, level + 1]);
        }
        offsets.push(out.len() as u8);
        out.push(0x09);
        let table = out.len() as u64;
        out.extend(&offsets);
        out.extend([0, 0, 0, 0, 0, 0, 1, 1]);
        out.extend((offsets.len() as u64).to_be_bytes());
        out.extend(0u64.to_be_bytes());
        out.extend(table.to_be_bytes());
        out
    }

    #[test]
    fn a_small_file_cannot_become_huge() {
        assert!(parse(&doubling(4)).is_ok());
        assert_eq!(parse(&doubling(60)), Err(ReadError::TooLarge));
    }

    #[test]
    fn deep_nesting_is_an_error_and_not_a_crash() {
        for (open, close) in [("<array>", "</array>"), ("<dict><key>a</key>", "</dict>")] {
            let deep = format!(
                "<plist version=\"1.0\">{}{}</plist>",
                open.repeat(50_000),
                close.repeat(50_000)
            );
            assert!(matches!(parse(deep.as_bytes()), Err(ReadError::Malformed(_))));
        }
        assert!(parse("(".repeat(100_000).as_bytes()).is_err());
    }
}
