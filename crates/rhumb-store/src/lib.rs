//! Keeps the user's own data on this computer.

use rhumb_services::Place;
use rusqlite::{Connection, params};
use std::path::Path;
use std::time::Duration;

/// Recent places that are kept.
const MAX_RECENT: i64 = 60;
/// Raised whenever the tables change.
const VERSION: i64 = 1;

/// Why the library could not be used.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("library: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("file access failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("this library was made by a newer version of Rhumb")]
    TooNew,
    #[error("could not store the place: {0}")]
    Place(#[from] serde_json::Error),
}

/// The user's library.
#[derive(Debug)]
pub struct Library {
    connection: Connection,
}

impl Library {
    pub fn open(path: &Path) -> Result<Self, Error> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        Self::new(Connection::open(path)?)
    }

    /// A library that is gone when the app closes.
    pub fn in_memory() -> Result<Self, Error> {
        Self::new(Connection::open_in_memory()?)
    }

    fn new(connection: Connection) -> Result<Self, Error> {
        connection.busy_timeout(Duration::from_secs(2))?;
        let version: i64 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if version > VERSION {
            return Err(Error::TooNew);
        }
        if version < 1 {
            connection.execute_batch(
                "BEGIN;
                 CREATE TABLE recent (
                     id INTEGER PRIMARY KEY AUTOINCREMENT,
                     key TEXT NOT NULL UNIQUE,
                     place TEXT NOT NULL
                 );
                 PRAGMA user_version = 1;
                 COMMIT;",
            )?;
        }
        Ok(Self { connection })
    }

    /// Puts a place at the top of the recent ones.
    pub fn add_recent(&self, place: &Place) -> Result<(), Error> {
        let position = place.position;
        let key = format!("{}@{:.3},{:.3}", place.name, position.lat, position.lon);
        self.connection.execute(
            "REPLACE INTO recent (key, place) VALUES (?1, ?2)",
            params![key, serde_json::to_string(place)?],
        )?;
        self.connection.execute(
            "DELETE FROM recent WHERE id NOT IN (SELECT id FROM recent ORDER BY id DESC LIMIT ?1)",
            [MAX_RECENT],
        )?;
        Ok(())
    }

    /// Recent places, latest first.
    pub fn recent(&self) -> Result<Vec<Place>, Error> {
        let mut query = self
            .connection
            .prepare_cached("SELECT place FROM recent ORDER BY id DESC")?;
        let rows = query.query_map([], |row| row.get::<_, String>(0))?;
        let mut places = Vec::new();
        for row in rows {
            // An entry that cannot be read should not hide the others.
            places.extend(serde_json::from_str::<Place>(&row?).ok());
        }
        Ok(places)
    }

    pub fn clear_recent(&self) -> Result<(), Error> {
        // Vacuuming removes the deleted text from the file as well.
        self.connection
            .execute_batch("DELETE FROM recent; VACUUM;")?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rhumb_geo::LonLat;

    fn place(name: &str) -> Place {
        Place::at(LonLat::new(1.0, 2.0), name, "Test")
    }

    fn names(library: &Library) -> Vec<String> {
        let recent = library.recent().unwrap();
        recent.into_iter().map(|place| place.name).collect()
    }

    #[test]
    fn recent_places_survive_and_move_to_the_top() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("data/library.sqlite3");
        let library = Library::open(&path).unwrap();
        for name in ["a", "b", "a"] {
            library.add_recent(&place(name)).unwrap();
        }
        drop(library);
        let library = Library::open(&path).unwrap();
        assert_eq!(names(&library), ["a", "b"]);
        assert_eq!(library.recent().unwrap()[0], place("a"));

        library.clear_recent().unwrap();
        assert!(names(&library).is_empty());
        drop(library);
        let file = std::fs::read(&path).unwrap();
        assert!(!file.windows(8).any(|part| part == b"position"));
    }

    #[test]
    fn old_places_make_room() {
        let library = Library::in_memory().unwrap();
        for index in 0..70 {
            library.add_recent(&place(&index.to_string())).unwrap();
        }
        assert_eq!(names(&library).len(), 60);
        assert_eq!(names(&library)[0], "69");
    }

    #[test]
    fn newer_libraries_are_left_alone() {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch("PRAGMA user_version = 99")
            .unwrap();
        assert!(matches!(Library::new(connection), Err(Error::TooNew)));
    }
}
