//! Keeps the user's own data on this computer.

mod files;

pub use files::{Format, Imported, Way, export, export_way, import};

use rhumb_services::Place;
use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior, params};
use std::path::Path;
use std::str::FromStr;
use std::time::Duration;
use uuid::Uuid;

/// Recent places that are kept.
const MAX_RECENT: i64 = 60;
/// Raised whenever the tables change.
const VERSION: i64 = 2;
/// Longest name of a collection, in characters.
pub const MAX_NAME: usize = 60;
/// Longest note, in characters.
pub const MAX_NOTE: usize = 2000;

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
    #[error("the GPX file can't be read: {0}")]
    Gpx(#[from] gpx::errors::GpxError),
    #[error("the GeoJSON file can't be read: {0}")]
    GeoJson(#[from] geojson::Error),
    #[error("this is neither a GPX nor a GeoJSON file")]
    UnknownFormat,
}

/// A place the user keeps, as a favourite, in collections or both.
#[derive(Debug, Clone, PartialEq)]
pub struct Saved {
    pub id: Uuid,
    pub place: Place,
    pub note: String,
    pub favourite: bool,
    /// The collections it is in, oldest first.
    pub collections: Vec<Uuid>,
}

impl Saved {
    /// Whether this is the given place, as far as the library is concerned.
    pub fn is(&self, place: &Place) -> bool {
        key(&self.place) == key(place)
    }
}

/// A list of places, like a guide to a city.
#[derive(Debug, Clone, PartialEq)]
pub struct Collection {
    pub id: Uuid,
    pub name: String,
    pub tint: Tint,
    /// How many places it holds.
    pub size: usize,
}

/// The colour of a collection and of its places on the map.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tint {
    Red,
    Orange,
    Yellow,
    Green,
    Teal,
    Blue,
    Purple,
    Pink,
    Brown,
}

impl Tint {
    pub const ALL: [Self; 9] = [
        Self::Red,
        Self::Orange,
        Self::Yellow,
        Self::Green,
        Self::Teal,
        Self::Blue,
        Self::Purple,
        Self::Pink,
        Self::Brown,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Red => "red",
            Self::Orange => "orange",
            Self::Yellow => "yellow",
            Self::Green => "green",
            Self::Teal => "teal",
            Self::Blue => "blue",
            Self::Purple => "purple",
            Self::Pink => "pink",
            Self::Brown => "brown",
        }
    }

    /// The colour that follows this one, for the next new collection.
    pub fn next(self) -> Self {
        let index = Self::ALL.iter().position(|tint| *tint == self).unwrap_or(0);
        Self::ALL[(index + 1) % Self::ALL.len()]
    }
}

impl FromStr for Tint {
    type Err = ();

    fn from_str(name: &str) -> Result<Self, ()> {
        Self::ALL
            .into_iter()
            .find(|tint| tint.name() == name)
            .ok_or(())
    }
}

/// What makes two places the same, as far as the library is concerned.
fn key(place: &Place) -> String {
    let position = place.position;
    format!("{}@{:.3},{:.3}", place.name, position.lat, position.lon)
}

/// Text that fits the library, without line breaks where they do not belong.
fn tidy(text: &str, longest: usize, one_line: bool) -> String {
    let text = text.trim();
    let text: String = if one_line {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    } else {
        text.to_owned()
    };
    text.chars().take(longest).collect()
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

    fn new(mut connection: Connection) -> Result<Self, Error> {
        connection.busy_timeout(Duration::from_secs(2))?;
        connection.execute_batch("PRAGMA foreign_keys = ON")?;
        let version = |connection: &Connection| {
            connection.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
        };
        match version(&connection)? {
            VERSION => return Ok(Self { connection }),
            newer if newer > VERSION => return Err(Error::TooNew),
            _ => {}
        }
        // All steps happen together or not at all, and only in one copy of Rhumb at a time.
        let upgrade = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version = version(&upgrade)?;
        if version < 1 {
            upgrade.execute_batch(
                "CREATE TABLE recent (
                     id INTEGER PRIMARY KEY AUTOINCREMENT,
                     key TEXT NOT NULL UNIQUE,
                     place TEXT NOT NULL
                 );
                 PRAGMA user_version = 1;",
            )?;
        }
        if version < 2 {
            // `favourite` counts up, so that favourites keep the order they were added in.
            upgrade.execute_batch(
                "CREATE TABLE saved (
                     id TEXT PRIMARY KEY,
                     key TEXT NOT NULL UNIQUE,
                     place TEXT NOT NULL,
                     note TEXT NOT NULL DEFAULT '',
                     favourite INTEGER
                 );
                 CREATE TABLE collection (
                     id TEXT PRIMARY KEY,
                     name TEXT NOT NULL,
                     tint TEXT NOT NULL
                 );
                 CREATE TABLE member (
                     collection TEXT NOT NULL REFERENCES collection (id) ON DELETE CASCADE,
                     saved TEXT NOT NULL REFERENCES saved (id) ON DELETE CASCADE,
                     PRIMARY KEY (collection, saved)
                 );
                 CREATE INDEX member_saved ON member (saved);
                 PRAGMA user_version = 2;",
            )?;
        }
        upgrade.commit()?;
        Ok(Self { connection })
    }

    /// Puts a place at the top of the recent ones.
    pub fn add_recent(&self, place: &Place) -> Result<(), Error> {
        self.connection.execute(
            "REPLACE INTO recent (key, place) VALUES (?1, ?2)",
            params![key(place), serde_json::to_string(place)?],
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

    /// The place as it is saved, if it is.
    pub fn find(&self, place: &Place) -> Result<Option<Saved>, Error> {
        let id = self
            .connection
            .query_row("SELECT id FROM saved WHERE key = ?1", [key(place)], |row| {
                row.get::<_, String>(0)
            })
            .optional()?;
        match id.and_then(|id| Uuid::parse_str(&id).ok()) {
            Some(id) => self.saved(id),
            None => Ok(None),
        }
    }

    /// A saved place by its id.
    pub fn saved(&self, id: Uuid) -> Result<Option<Saved>, Error> {
        let found = self.select("WHERE id = ?1", &[&id.to_string()])?;
        Ok(found.into_iter().next())
    }

    /// Every saved place, favourites first.
    pub fn all_saved(&self) -> Result<Vec<Saved>, Error> {
        self.select("ORDER BY favourite IS NULL, favourite, rowid", &[])
    }

    /// Favourites in the order they were added.
    pub fn favourites(&self) -> Result<Vec<Saved>, Error> {
        self.select("WHERE favourite IS NOT NULL ORDER BY favourite", &[])
    }

    /// The places in a collection in the order they were added.
    pub fn places_in(&self, collection: Uuid) -> Result<Vec<Saved>, Error> {
        self.select(
            "JOIN member ON member.saved = saved.id WHERE member.collection = ?1
             ORDER BY member.rowid",
            &[&collection.to_string()],
        )
    }

    fn select(&self, rest: &str, values: &[&dyn rusqlite::ToSql]) -> Result<Vec<Saved>, Error> {
        let sql = format!(
            "SELECT saved.id, saved.place, saved.note, saved.favourite IS NOT NULL,
                 (SELECT group_concat(collection, ' ') FROM
                     (SELECT collection FROM member WHERE saved = saved.id ORDER BY rowid))
             FROM saved {rest}"
        );
        let mut query = self.connection.prepare_cached(&sql)?;
        let rows = query.query_map(values, |row: &Row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, bool>(3)?,
                row.get::<_, Option<String>>(4)?,
            ))
        })?;
        let mut found = Vec::new();
        for row in rows {
            let (id, place, note, favourite, collections) = row?;
            // An entry that cannot be read should not hide the others.
            let (Ok(id), Ok(place)) = (Uuid::parse_str(&id), serde_json::from_str(&place)) else {
                continue;
            };
            let collections = collections.unwrap_or_default();
            found.push(Saved {
                id,
                place,
                note,
                favourite,
                collections: collections
                    .split(' ')
                    .filter_map(|id| Uuid::parse_str(id).ok())
                    .collect(),
            });
        }
        Ok(found)
    }

    /// Saves a place, or brings what is known about it up to date, and returns its id.
    fn keep(&self, place: &Place) -> Result<Uuid, Error> {
        let json = serde_json::to_string(place)?;
        let id: String = self.connection.query_row(
            "INSERT INTO saved (id, key, place) VALUES (?1, ?2, ?3)
             ON CONFLICT (key) DO UPDATE SET place = excluded.place
             RETURNING id",
            params![Uuid::new_v4().to_string(), key(place), json],
            |row| row.get(0),
        )?;
        Ok(Uuid::parse_str(&id).unwrap_or_default())
    }

    /// Forgets saved places that are neither favourites nor in a collection.
    fn tidy_up(&self) -> Result<(), Error> {
        self.connection.execute(
            "DELETE FROM saved WHERE favourite IS NULL
             AND NOT EXISTS (SELECT 1 FROM member WHERE member.saved = saved.id)",
            [],
        )?;
        Ok(())
    }

    pub fn set_favourite(&self, place: &Place, favourite: bool) -> Result<(), Error> {
        if favourite {
            let id = self.keep(place)?;
            self.connection.execute(
                "UPDATE saved SET favourite =
                     (SELECT coalesce(max(favourite), 0) + 1 FROM saved)
                 WHERE id = ?1 AND favourite IS NULL",
                [id.to_string()],
            )?;
        } else {
            self.connection.execute(
                "UPDATE saved SET favourite = NULL WHERE key = ?1",
                [key(place)],
            )?;
            self.tidy_up()?;
        }
        Ok(())
    }

    pub fn set_note(&self, id: Uuid, note: &str) -> Result<(), Error> {
        self.connection.execute(
            "UPDATE saved SET note = ?2 WHERE id = ?1",
            params![id.to_string(), tidy(note, MAX_NOTE, false)],
        )?;
        Ok(())
    }

    /// Removes a place from the favourites and from every collection.
    pub fn forget(&self, id: Uuid) -> Result<(), Error> {
        self.connection
            .execute("DELETE FROM saved WHERE id = ?1", [id.to_string()])?;
        Ok(())
    }

    pub fn collections(&self) -> Result<Vec<Collection>, Error> {
        let mut query = self.connection.prepare_cached(
            "SELECT id, name, tint,
                 (SELECT count(*) FROM member WHERE member.collection = collection.id)
             FROM collection ORDER BY rowid",
        )?;
        let rows = query.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
            ))
        })?;
        let mut collections = Vec::new();
        for row in rows {
            let (id, name, tint, size) = row?;
            let Ok(id) = Uuid::parse_str(&id) else {
                continue;
            };
            collections.push(Collection {
                id,
                name,
                tint: tint.parse().unwrap_or(Tint::Blue),
                size: usize::try_from(size).unwrap_or(0),
            });
        }
        Ok(collections)
    }

    pub fn collection(&self, id: Uuid) -> Result<Option<Collection>, Error> {
        Ok(self
            .collections()?
            .into_iter()
            .find(|collection| collection.id == id))
    }

    pub fn create_collection(&self, name: &str, tint: Tint) -> Result<Uuid, Error> {
        let id = Uuid::new_v4();
        let name = match tidy(name, MAX_NAME, true) {
            name if name.is_empty() => "New collection".to_owned(),
            name => name,
        };
        self.connection.execute(
            "INSERT INTO collection (id, name, tint) VALUES (?1, ?2, ?3)",
            params![id.to_string(), name, tint.name()],
        )?;
        Ok(id)
    }

    /// Renames a collection. An empty name is ignored.
    pub fn rename_collection(&self, id: Uuid, name: &str) -> Result<(), Error> {
        let name = tidy(name, MAX_NAME, true);
        if !name.is_empty() {
            self.connection.execute(
                "UPDATE collection SET name = ?2 WHERE id = ?1",
                params![id.to_string(), name],
            )?;
        }
        Ok(())
    }

    pub fn set_tint(&self, id: Uuid, tint: Tint) -> Result<(), Error> {
        self.connection.execute(
            "UPDATE collection SET tint = ?2 WHERE id = ?1",
            params![id.to_string(), tint.name()],
        )?;
        Ok(())
    }

    /// Deletes a collection, and the places that were kept only for it.
    pub fn delete_collection(&self, id: Uuid) -> Result<(), Error> {
        self.connection
            .execute("DELETE FROM collection WHERE id = ?1", [id.to_string()])?;
        self.tidy_up()
    }

    pub fn add_to(&self, collection: Uuid, place: &Place) -> Result<Uuid, Error> {
        let id = self.keep(place)?;
        self.connection.execute(
            "INSERT OR IGNORE INTO member (collection, saved) VALUES (?1, ?2)",
            params![collection.to_string(), id.to_string()],
        )?;
        Ok(id)
    }

    pub fn remove_from(&self, collection: Uuid, saved: Uuid) -> Result<(), Error> {
        self.connection.execute(
            "DELETE FROM member WHERE collection = ?1 AND saved = ?2",
            params![collection.to_string(), saved.to_string()],
        )?;
        self.tidy_up()
    }

    /// Puts what was read from a file into a new collection, and returns its id.
    ///
    /// Places that were already saved keep their note unless they had none.
    pub fn add_imported(&mut self, imported: &Imported, tint: Tint) -> Result<Uuid, Error> {
        // One transaction, so that a file that fails halfway leaves nothing behind.
        let transaction = self.connection.transaction()?;
        let id = Uuid::new_v4();
        let name = match imported
            .name
            .as_deref()
            .map(|name| tidy(name, MAX_NAME, true))
        {
            Some(name) if !name.is_empty() => name,
            _ => "Imported places".to_owned(),
        };
        transaction.execute(
            "INSERT INTO collection (id, name, tint) VALUES (?1, ?2, ?3)",
            params![id.to_string(), name, tint.name()],
        )?;
        for (place, note) in &imported.places {
            let saved: String = transaction.query_row(
                "INSERT INTO saved (id, key, place, note) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (key) DO UPDATE SET
                     note = CASE WHEN saved.note = '' THEN excluded.note ELSE saved.note END
                 RETURNING id",
                params![
                    Uuid::new_v4().to_string(),
                    key(place),
                    serde_json::to_string(place)?,
                    tidy(note, MAX_NOTE, false),
                ],
                |row| row.get(0),
            )?;
            transaction.execute(
                "INSERT OR IGNORE INTO member (collection, saved) VALUES (?1, ?2)",
                params![id.to_string(), saved],
            )?;
        }
        transaction.commit()?;
        Ok(id)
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

    fn saved_names(saved: Vec<Saved>) -> Vec<String> {
        saved.into_iter().map(|saved| saved.place.name).collect()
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

    /// The format is fixed from 1.0.0 on and described in `docs/FILES.md`.
    #[test]
    fn the_format_stays_the_same() {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(
                r#"CREATE TABLE recent (id INTEGER PRIMARY KEY AUTOINCREMENT,
                    key TEXT NOT NULL UNIQUE, place TEXT NOT NULL);
                CREATE TABLE saved (id TEXT PRIMARY KEY, key TEXT NOT NULL UNIQUE,
                    place TEXT NOT NULL, note TEXT NOT NULL DEFAULT '', favourite INTEGER);
                CREATE TABLE collection (id TEXT PRIMARY KEY, name TEXT NOT NULL,
                    tint TEXT NOT NULL);
                CREATE TABLE member (
                    collection TEXT NOT NULL REFERENCES collection (id) ON DELETE CASCADE,
                    saved TEXT NOT NULL REFERENCES saved (id) ON DELETE CASCADE,
                    PRIMARY KEY (collection, saved));
                INSERT INTO collection VALUES
                    ('83303ef6-a1cd-46b8-878b-b706cf8d8342', 'Berlin', 'teal');
                PRAGMA user_version = 2;"#,
            )
            .unwrap();
        let text = r#"{"name":"Brandenburg Gate","kind":"Gate","position":{"lon":13.3777034,"lat":52.5162699},"address":{"house_number":"1","street":"Pariser Platz","postcode":"10117","district":"Mitte","city":"Berlin","state":"","country":"Germany","country_code":"DE"},"extent":[{"lon":13.3775798,"lat":52.5164328},{"lon":13.3778251,"lat":52.516117}],"osm":{"kind":"way","id":518071791}}"#;
        let id = "83303ef6-a1cd-46b8-878b-b706cf8d8341";
        connection
            .execute(
                "INSERT INTO saved VALUES (?1, 'Brandenburg Gate@52.516,13.378', ?2, 'Early', 1)",
                [id, text],
            )
            .unwrap();
        connection
            .execute(
                "INSERT INTO member VALUES ('83303ef6-a1cd-46b8-878b-b706cf8d8342', ?1)",
                [id],
            )
            .unwrap();

        let library = Library::new(connection).unwrap();
        let saved = library.all_saved().unwrap().remove(0);
        assert_eq!(saved.place.address.city, "Berlin");
        assert_eq!((&*saved.note, saved.favourite), ("Early", true));
        assert_eq!(serde_json::to_string(&saved.place).unwrap(), text);
        assert_eq!(key(&saved.place), "Brandenburg Gate@52.516,13.378");
        let collections = library.collections().unwrap();
        assert_eq!(collections[0].tint, Tint::Teal);
        assert_eq!(saved.collections, [collections[0].id]);
    }

    #[test]
    fn damaged_libraries_are_left_alone() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("library.sqlite3");
        let damaged = b"this is not a library, but it may still be worth something";
        std::fs::write(&path, damaged).unwrap();
        assert!(Library::open(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), damaged);
    }

    #[test]
    fn upgrades_that_fail_change_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("library.sqlite3");
        // The second step of the upgrade trips over this table.
        let connection = Connection::open(&path).unwrap();
        connection.execute_batch("CREATE TABLE member (a)").unwrap();
        assert!(Library::open(&path).is_err());
        let tables: i64 = connection
            .query_row("SELECT count(*) FROM sqlite_schema", [], |row| row.get(0))
            .unwrap();
        assert_eq!(tables, 1);
    }

    #[test]
    fn newer_libraries_are_left_alone() {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch("PRAGMA user_version = 99")
            .unwrap();
        assert!(matches!(Library::new(connection), Err(Error::TooNew)));
    }

    #[test]
    fn libraries_of_the_first_version_are_upgraded() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("library.sqlite3");
        let connection = Connection::open(&path).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE recent (id INTEGER PRIMARY KEY AUTOINCREMENT,
                     key TEXT NOT NULL UNIQUE, place TEXT NOT NULL);
                 PRAGMA user_version = 1;",
            )
            .unwrap();
        drop(connection);
        let library = Library::open(&path).unwrap();
        library.set_favourite(&place("a"), true).unwrap();
        assert_eq!(saved_names(library.favourites().unwrap()), ["a"]);
    }

    #[test]
    fn favourites_survive_a_restart_in_their_order() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("library.sqlite3");
        let library = Library::open(&path).unwrap();
        for name in ["b", "a", "c"] {
            library.set_favourite(&place(name), true).unwrap();
        }
        // Saving it again keeps its place in the list.
        library.set_favourite(&place("b"), true).unwrap();
        let id = library.find(&place("a")).unwrap().unwrap().id;
        library.set_note(id, "  Lunch on Sundays\n").unwrap();
        drop(library);

        let library = Library::open(&path).unwrap();
        assert_eq!(saved_names(library.favourites().unwrap()), ["b", "a", "c"]);
        let a = library.find(&place("a")).unwrap().unwrap();
        assert!(a.favourite);
        assert_eq!(a.note, "Lunch on Sundays");

        library.set_favourite(&place("a"), false).unwrap();
        assert!(library.find(&place("a")).unwrap().is_none());
        assert_eq!(saved_names(library.favourites().unwrap()), ["b", "c"]);
    }

    #[test]
    fn collections_hold_places_until_they_go() {
        let library = Library::in_memory().unwrap();
        let trip = library
            .create_collection("  Trip to\nRome ", Tint::Red)
            .unwrap();
        let food = library.create_collection("", Tint::Green).unwrap();
        let names: Vec<_> = library
            .collections()
            .unwrap()
            .into_iter()
            .map(|c| c.name)
            .collect();
        assert_eq!(names, ["Trip to Rome", "New collection"]);

        let a = library.add_to(trip, &place("a")).unwrap();
        library.add_to(trip, &place("b")).unwrap();
        assert_eq!(library.add_to(food, &place("a")).unwrap(), a);
        library.set_favourite(&place("b"), true).unwrap();
        assert_eq!(saved_names(library.places_in(trip).unwrap()), ["a", "b"]);
        let saved = library.saved(a).unwrap().unwrap();
        assert_eq!(saved.collections, [trip, food]);
        assert_eq!(library.collection(trip).unwrap().unwrap().size, 2);

        library.rename_collection(food, "Food").unwrap();
        library.rename_collection(food, " ").unwrap();
        library.set_tint(food, Tint::Pink).unwrap();
        let food_now = library.collection(food).unwrap().unwrap();
        assert_eq!((&*food_now.name, food_now.tint), ("Food", Tint::Pink));

        // "b" stays as a favourite, and "a" stays for the other collection.
        library.delete_collection(trip).unwrap();
        assert_eq!(saved_names(library.all_saved().unwrap()), ["b", "a"]);
        library.remove_from(food, a).unwrap();
        assert!(library.saved(a).unwrap().is_none());
        assert!(library.collection(trip).unwrap().is_none());
    }

    #[test]
    fn forgotten_places_leave_every_list() {
        let library = Library::in_memory().unwrap();
        let trip = library.create_collection("Trip", Tint::Blue).unwrap();
        let id = library.add_to(trip, &place("a")).unwrap();
        library.set_favourite(&place("a"), true).unwrap();
        library.forget(id).unwrap();
        assert!(library.all_saved().unwrap().is_empty());
        assert_eq!(library.collection(trip).unwrap().unwrap().size, 0);
    }

    #[test]
    fn tints_are_named_and_follow_each_other() {
        for tint in Tint::ALL {
            assert_eq!(tint.name().parse(), Ok(tint));
        }
        assert_eq!(Tint::Brown.next(), Tint::Red);
        assert_eq!(Tint::Red.next(), Tint::Orange);
    }
}
