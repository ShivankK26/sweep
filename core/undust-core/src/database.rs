//! Reads SQLite databases that belong to macOS.
//!
//! Opening such a file with SQLite would lock it and can create files next to it. Undust
//! copies it into memory instead and opens the copy, so the real one is only read, like
//! any other file.

use std::{fs, io::Cursor, path::Path};

use rusqlite::{Connection, MAIN_DB, config::DbConfig};

use crate::audit::plist::{MAX_DATABASE, ReadError, read_bytes};

/// Where the header says which kind of log the database uses. 2 means a separate file,
/// which a database in memory cannot have.
const LOG_KIND: [usize; 2] = [18, 19];
const MAGIC: &[u8] = b"SQLite format 3\0";

/// A copy of the database, as it was last written to the file itself. The newest changes
/// can still be in a log next to it; see [`has_log`].
pub fn open(path: &Path) -> Result<Connection, ReadError> {
    from_bytes(read_bytes(path, MAX_DATABASE)?)
}

fn from_bytes(mut bytes: Vec<u8>) -> Result<Connection, ReadError> {
    if !bytes.starts_with(MAGIC) || bytes.len() < 100 {
        return Err(ReadError::Malformed("not a database".into()));
    }
    for at in LOG_KIND {
        bytes[at] = 1;
    }
    let open = || -> rusqlite::Result<Connection> {
        let mut database = Connection::open_in_memory()?;
        let size = bytes.len();
        database.deserialize_read_exact(MAIN_DB, Cursor::new(bytes), size, true)?;
        // Nothing in the file may run code or change how it is read.
        database.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
        database.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)?;
        Ok(database)
    };
    open().map_err(malformed)
}

pub fn malformed(error: rusqlite::Error) -> ReadError {
    ReadError::Malformed(error.to_string())
}

/// Whether there are changes next to the database that [`open`] does not see.
pub fn has_log(path: &Path) -> bool {
    let mut log = path.as_os_str().to_os_string();
    log.push("-wal");
    fs::symlink_metadata(Path::new(&log)).is_ok_and(|meta| meta.len() > 0)
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use super::*;

    #[test]
    fn a_database_is_read_without_touching_its_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("x.db");
        let database = Connection::open(&path).unwrap();
        database
            .execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE t(a); INSERT INTO t VALUES (7);")
            .unwrap();
        database.close().unwrap();
        let before = fs::read(&path).unwrap();
        assert_eq!(before[LOG_KIND[0]], 2);

        let copy = open(&path).unwrap();
        let value: i64 = copy.query_row("SELECT a FROM t", [], |row| row.get(0)).unwrap();
        assert_eq!(value, 7);
        assert!(copy.execute("INSERT INTO t VALUES (8)", []).is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 1);

        assert!(!has_log(&path));
        fs::write(tmp.path().join("x.db-wal"), "x").unwrap();
        assert!(has_log(&path));
    }

    #[test]
    fn other_files_are_errors() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("x.db");
        assert_eq!(open(&path).unwrap_err(), ReadError::Missing);
        assert_eq!(open(tmp.path()).unwrap_err(), ReadError::NotAFile);
        for bytes in [&b""[..], b"hello", MAGIC] {
            fs::write(&path, bytes).unwrap();
            assert!(matches!(open(&path), Err(ReadError::Malformed(_))));
        }
        let mut garbage = MAGIC.to_vec();
        garbage.extend([0xff; 5000]);
        fs::write(&path, garbage).unwrap();
        let read =
            open(&path).and_then(|db| db.prepare("SELECT * FROM t").map(drop).map_err(malformed));
        assert!(matches!(read, Err(ReadError::Malformed(_))));
    }
}
