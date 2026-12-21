use crate::Error;
use rusqlite::{Connection, OptionalExtension, params};
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// A disposable on-disk store for downloaded tiles.
#[derive(Debug)]
pub struct Cache {
    connection: Mutex<Connection>,
    max_bytes: i64,
}

/// A stored response and how old it is.
#[derive(Debug, Clone, PartialEq)]
pub struct Cached {
    pub data: Vec<u8>,
    pub age: Duration,
}

impl Cache {
    /// Opens the cache, or starts it afresh if the file is damaged. Everything in it can be
    /// downloaded again.
    pub fn open(path: &Path, max_bytes: i64) -> Result<Self, Error> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        match Self::open_file(path, max_bytes) {
            Err(Error::Cache(error)) if is_damage(&error) => {
                tracing::warn!(%error, "the tile cache is damaged and starts afresh");
                for ending in ["", "-wal", "-shm"] {
                    let mut file = path.as_os_str().to_owned();
                    file.push(ending);
                    match std::fs::remove_file(&file) {
                        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                            return Err(error.into());
                        }
                        _ => {}
                    }
                }
                Self::open_file(path, max_bytes)
            }
            result => result,
        }
    }

    fn open_file(path: &Path, max_bytes: i64) -> Result<Self, Error> {
        let cache = Self::new(Connection::open(path)?, max_bytes)?;
        cache.prune()?;
        Ok(cache)
    }

    fn new(connection: Connection, max_bytes: i64) -> Result<Self, Error> {
        connection.busy_timeout(Duration::from_secs(2))?;
        connection.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             CREATE TABLE IF NOT EXISTS entries (
                 key TEXT PRIMARY KEY,
                 data BLOB NOT NULL,
                 stored_at INTEGER NOT NULL,
                 used_at INTEGER NOT NULL
             ) WITHOUT ROWID;
             CREATE INDEX IF NOT EXISTS entries_by_use ON entries (used_at);",
        )?;
        Ok(Self {
            connection: Mutex::new(connection),
            max_bytes,
        })
    }

    pub fn get(&self, key: &str) -> Result<Option<Cached>, Error> {
        let connection = self.lock();
        let found: Option<(Vec<u8>, i64)> = connection
            .prepare_cached("SELECT data, stored_at FROM entries WHERE key = ?1")?
            .query_row([key], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?;
        let Some((data, stored_at)) = found else {
            return Ok(None);
        };
        let now = now();
        connection
            .prepare_cached("UPDATE entries SET used_at = ?2 WHERE key = ?1")?
            .execute(params![key, now])?;
        Ok(Some(Cached {
            data,
            age: Duration::from_secs(u64::try_from(now - stored_at).unwrap_or(0)),
        }))
    }

    pub fn put(&self, key: &str, data: &[u8]) -> Result<(), Error> {
        self.lock()
            .prepare_cached(
                "INSERT OR REPLACE INTO entries (key, data, stored_at, used_at)
                 VALUES (?1, ?2, ?3, ?3)",
            )?
            .execute(params![key, data, now()])?;
        Ok(())
    }

    /// Drops the least recently used entries until the store fits its limit.
    pub fn prune(&self) -> Result<(), Error> {
        self.lock().execute(
            "DELETE FROM entries WHERE key IN (
                 SELECT key FROM (
                     SELECT key, SUM(LENGTH(data)) OVER (ORDER BY used_at DESC, key) AS total
                     FROM entries
                 ) WHERE total > ?1
             )",
            [self.max_bytes],
        )?;
        Ok(())
    }

    fn lock(&self) -> MutexGuard<'_, Connection> {
        self.connection
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as i64)
}

fn is_damage(error: &rusqlite::Error) -> bool {
    matches!(
        error.sqlite_error_code(),
        Some(rusqlite::ErrorCode::NotADatabase | rusqlite::ErrorCode::DatabaseCorrupt)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_damaged_cache_starts_afresh() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("tiles.sqlite3");
        std::fs::write(&path, [7; 5000]).unwrap();
        let cache = Cache::open(&path, 1000).unwrap();
        cache.put("a", b"tile").unwrap();
        assert!(cache.get("a").unwrap().is_some());
    }

    #[test]
    fn survives_reopening() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("nested/tiles.sqlite3");
        Cache::open(&path, 1000).unwrap().put("a", b"tile").unwrap();
        let cached = Cache::open(&path, 1000).unwrap().get("a").unwrap().unwrap();
        assert_eq!(cached.data, b"tile");
        assert!(cached.age < Duration::from_secs(60));
    }

    #[test]
    fn prunes_to_the_limit() {
        let cache = Cache::new(Connection::open_in_memory().unwrap(), 250).unwrap();
        for key in ["a", "b", "c", "d"] {
            cache.put(key, &[0; 100]).unwrap();
        }
        cache
            .lock()
            .execute("UPDATE entries SET used_at = 1 WHERE key IN ('a', 'b')", [])
            .unwrap();
        cache.prune().unwrap();
        assert!(cache.get("a").unwrap().is_none() && cache.get("b").unwrap().is_none());
        assert!(cache.get("c").unwrap().is_some() && cache.get("d").unwrap().is_some());
    }
}
