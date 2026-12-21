//! Areas of the map kept on disk for use without a network.

use crate::{Cached, Error, Geometry, VectorTile};
use rhumb_geo::{LonLat, TileId, World};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The layout of the file. Versions before 0.9.1 did not write it down.
const VERSION: i64 = 1;

/// The layers whose names can be searched, and what to call their features.
const NAMED_LAYERS: [(&str, Option<&str>); 7] = [
    ("place", None),
    ("poi", None),
    ("transportation_name", Some("Street")),
    ("water_name", Some("Water")),
    ("mountain_peak", Some("Peak")),
    ("aerodrome_label", Some("Airport")),
    ("park", Some("Park")),
];

/// Names closer than this to one with the same name and kind are the same place.
const SAME_PLACE: f64 = 1_500.0;

/// The areas that were downloaded, with their tiles and the names in them.
#[derive(Debug)]
pub struct Areas {
    connection: Mutex<Connection>,
}

/// One downloaded area.
#[derive(Debug, Clone, PartialEq)]
pub struct Area {
    pub id: i64,
    pub name: String,
    /// Opposite corners.
    pub corners: [LonLat; 2],
    /// Tiles stored for it so far, not counting the description of the service.
    pub tiles: u32,
    pub bytes: u64,
    pub state: AreaState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AreaState {
    Downloading,
    Ready,
    /// The download stopped early, because it was interrupted or grew too large.
    Incomplete,
}

/// A named place found in a downloaded area.
#[derive(Debug, Clone, PartialEq)]
pub struct Name {
    pub name: String,
    /// What it is, such as "Museum" or "Street".
    pub kind: String,
    pub position: LonLat,
}

impl Areas {
    pub fn open(path: &Path) -> Result<Self, Error> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let areas = Self::new(Connection::open(path)?)?;
        // Downloads that were running when Rhumb last closed did not finish.
        areas.lock().execute(
            "UPDATE areas SET state = ?1 WHERE state = ?2",
            params![
                state_number(AreaState::Incomplete),
                state_number(AreaState::Downloading)
            ],
        )?;
        Ok(areas)
    }

    pub fn in_memory() -> Result<Self, Error> {
        Self::new(Connection::open_in_memory()?)
    }

    fn new(connection: Connection) -> Result<Self, Error> {
        connection.busy_timeout(Duration::from_secs(2))?;
        let version: i64 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if version > VERSION {
            return Err(Error::TooNew);
        }
        connection.execute_batch(
            "PRAGMA auto_vacuum = INCREMENTAL;
             PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             CREATE TABLE IF NOT EXISTS areas (
                 id INTEGER PRIMARY KEY,
                 name TEXT NOT NULL,
                 west REAL NOT NULL,
                 south REAL NOT NULL,
                 east REAL NOT NULL,
                 north REAL NOT NULL,
                 created INTEGER NOT NULL,
                 state INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS tiles (
                 key TEXT PRIMARY KEY,
                 data BLOB NOT NULL,
                 stored_at INTEGER NOT NULL
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS area_tiles (
                 area INTEGER NOT NULL,
                 key TEXT NOT NULL,
                 PRIMARY KEY (area, key)
             ) WITHOUT ROWID;
             CREATE INDEX IF NOT EXISTS area_tiles_by_key ON area_tiles (key);
             CREATE VIRTUAL TABLE IF NOT EXISTS names USING fts5 (
                 name, kind UNINDEXED, area UNINDEXED, lon UNINDEXED, lat UNINDEXED,
                 tokenize = 'unicode61 remove_diacritics 2'
             );",
        )?;
        if version < VERSION {
            connection.pragma_update(None, "user_version", VERSION)?;
        }
        Ok(Self {
            connection: Mutex::new(connection),
        })
    }

    /// Starts a new area. Its tiles and names are added while it downloads.
    pub fn create(&self, name: &str, corners: [LonLat; 2]) -> Result<i64, Error> {
        let [a, b] = corners;
        let connection = self.lock();
        connection.execute(
            "INSERT INTO areas (name, west, south, east, north, created, state)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                name,
                a.lon.min(b.lon),
                a.lat.min(b.lat),
                a.lon.max(b.lon),
                a.lat.max(b.lat),
                now(),
                state_number(AreaState::Downloading),
            ],
        )?;
        Ok(connection.last_insert_rowid())
    }

    /// Every area, newest first.
    pub fn list(&self) -> Result<Vec<Area>, Error> {
        let connection = self.lock();
        let mut statement = connection.prepare_cached(
            "SELECT a.id, a.name, a.west, a.south, a.east, a.north, a.state,
                    count(t.key) FILTER (WHERE instr(t.key, '#') > 0),
                    coalesce(sum(length(t.data)), 0)
             FROM areas a
             LEFT JOIN area_tiles l ON l.area = a.id
             LEFT JOIN tiles t ON t.key = l.key
             GROUP BY a.id
             ORDER BY a.created DESC, a.id DESC",
        )?;
        let areas = statement.query_map([], |row| {
            Ok(Area {
                id: row.get(0)?,
                name: row.get(1)?,
                corners: [
                    LonLat::new(row.get(2)?, row.get(3)?),
                    LonLat::new(row.get(4)?, row.get(5)?),
                ],
                state: state_of(row.get(6)?),
                tiles: row.get(7)?,
                bytes: u64::try_from(row.get::<_, i64>(8)?).unwrap_or(0),
            })
        })?;
        Ok(areas.collect::<Result<_, _>>()?)
    }

    /// Keeps a tile for an area. Areas that overlap share their tiles.
    pub fn add_tile(&self, area: i64, key: &str, data: &[u8]) -> Result<(), Error> {
        let mut connection = self.lock();
        let transaction = connection.transaction()?;
        transaction
            .prepare_cached(
                "INSERT OR REPLACE INTO tiles (key, data, stored_at) VALUES (?1, ?2, ?3)",
            )?
            .execute(params![key, data, now()])?;
        transaction
            .prepare_cached("INSERT OR IGNORE INTO area_tiles (area, key) VALUES (?1, ?2)")?
            .execute(params![area, key])?;
        transaction.commit()?;
        Ok(())
    }

    /// Whether an area already has a tile, so that a resumed download can skip it.
    pub fn has_tile(&self, area: i64, key: &str) -> Result<bool, Error> {
        Ok(self
            .lock()
            .prepare_cached("SELECT 1 FROM area_tiles WHERE area = ?1 AND key = ?2")?
            .query_row(params![area, key], |_| Ok(()))
            .optional()?
            .is_some())
    }

    /// A kept tile, if any area has it.
    pub fn get(&self, key: &str) -> Result<Option<Cached>, Error> {
        let found: Option<(Vec<u8>, i64)> = self
            .lock()
            .prepare_cached("SELECT data, stored_at FROM tiles WHERE key = ?1")?
            .query_row([key], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?;
        Ok(found.map(|(data, stored_at)| Cached {
            data,
            age: Duration::from_secs(u64::try_from(now() - stored_at).unwrap_or(0)),
        }))
    }

    /// Replaces a kept tile with a newer copy. Tiles that no area keeps are left alone.
    pub fn refresh(&self, key: &str, data: &[u8]) -> Result<(), Error> {
        self.lock()
            .prepare_cached("UPDATE tiles SET data = ?2, stored_at = ?3 WHERE key = ?1")?
            .execute(params![key, data, now()])?;
        Ok(())
    }

    /// Makes names searchable for an area, in place of those it had.
    pub fn replace_names(&self, area: i64, names: &[Name]) -> Result<(), Error> {
        let mut connection = self.lock();
        let transaction = connection.transaction()?;
        transaction.execute("DELETE FROM names WHERE area = ?1", [area])?;
        {
            let mut insert = transaction.prepare_cached(
                "INSERT INTO names (name, kind, area, lon, lat) VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for name in names {
                insert.execute(params![
                    name.name,
                    name.kind,
                    area,
                    name.position.lon,
                    name.position.lat
                ])?;
            }
        }
        transaction.commit()?;
        Ok(())
    }

    pub fn set_state(&self, area: i64, state: AreaState) -> Result<(), Error> {
        self.lock().execute(
            "UPDATE areas SET state = ?2 WHERE id = ?1",
            params![area, state_number(state)],
        )?;
        Ok(())
    }

    pub fn rename(&self, area: i64, name: &str) -> Result<(), Error> {
        self.lock().execute(
            "UPDATE areas SET name = ?2 WHERE id = ?1",
            params![area, name],
        )?;
        Ok(())
    }

    /// Removes an area, and the tiles that no other area keeps.
    pub fn delete(&self, area: i64) -> Result<(), Error> {
        let mut connection = self.lock();
        let transaction = connection.transaction()?;
        transaction.execute("DELETE FROM area_tiles WHERE area = ?1", [area])?;
        transaction.execute("DELETE FROM names WHERE area = ?1", [area])?;
        transaction.execute("DELETE FROM areas WHERE id = ?1", [area])?;
        transaction.execute(
            "DELETE FROM tiles WHERE key NOT IN (SELECT key FROM area_tiles)",
            [],
        )?;
        transaction.commit()?;
        // Give the space back to the system. Each step frees one page.
        connection
            .prepare("PRAGMA incremental_vacuum")?
            .query_map([], |_| Ok(()))?
            .collect::<Result<Vec<()>, _>>()?;
        Ok(())
    }

    /// Names that start with the words of `text`, the best matches first and then those
    /// closest to `near`.
    pub fn search(&self, text: &str, near: LonLat, limit: usize) -> Result<Vec<Name>, Error> {
        let words: Vec<String> = text
            .split_whitespace()
            .map(|word| word.replace('"', ""))
            .filter(|word| !word.is_empty())
            .map(|word| format!("\"{word}\"*"))
            .collect();
        if words.is_empty() {
            return Ok(Vec::new());
        }
        let connection = self.lock();
        let mut statement = connection.prepare_cached(
            "SELECT name, kind, lon, lat FROM names WHERE names MATCH ?1
             ORDER BY rank LIMIT 500",
        )?;
        let mut names: Vec<Name> = statement
            .query_map([words.join(" ")], |row| {
                Ok(Name {
                    name: row.get(0)?,
                    kind: row.get(1)?,
                    position: LonLat::new(row.get(2)?, row.get(3)?),
                })
            })?
            .collect::<Result<_, _>>()?;
        let wanted = text.trim().to_lowercase();
        let closeness = |name: &Name| {
            let lower = name.name.to_lowercase();
            let fit = if lower == wanted {
                0
            } else if lower.starts_with(&wanted) {
                1
            } else {
                2
            };
            (fit, name.position.distance_to(near))
        };
        names.sort_by(|a, b| {
            let (a, b) = (closeness(a), closeness(b));
            a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
        });
        // Overlapping areas hold the same names.
        let mut found: Vec<Name> = Vec::new();
        for name in names {
            if found.len() == limit {
                break;
            }
            if !found.iter().any(|other| same_place(other, &name)) {
                found.push(name);
            }
        }
        Ok(found)
    }

    fn lock(&self) -> MutexGuard<'_, Connection> {
        self.connection
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// The named places of a tile, for searching. Places that lie outside the tile are left
/// to the tile they belong to.
pub fn names_in(tile: &VectorTile, id: TileId) -> Vec<Name> {
    let tiles = f64::from(1u32 << id.z);
    let mut names = Vec::new();
    for (layer, kind) in NAMED_LAYERS {
        for feature in tile.layer(layer) {
            let name = feature.text("name").trim();
            if name.is_empty() {
                continue;
            }
            let Some([x, y]) = anchor(&feature.geometry) else {
                continue;
            };
            if !(0.0..1.0).contains(&x) || !(0.0..1.0).contains(&y) {
                continue;
            }
            let kind = match kind {
                Some(kind) => kind.to_owned(),
                None => {
                    let subclass = feature.text("subclass");
                    let class = if subclass.is_empty() {
                        feature.text("class")
                    } else {
                        subclass
                    };
                    readable(class)
                }
            };
            let world = World::new(
                (f64::from(id.x) + f64::from(x)) / tiles,
                (f64::from(id.y) + f64::from(y)) / tiles,
            );
            names.push(Name {
                name: name.to_owned(),
                kind,
                position: world.to_lon_lat(),
            });
        }
    }
    names
}

/// Names gathered from many tiles, without repeats of the same place, such as a street
/// that crosses several tiles.
#[derive(Debug, Default)]
pub struct NameSet {
    by_name: HashMap<(String, String), Vec<LonLat>>,
}

impl NameSet {
    pub fn add(&mut self, names: Vec<Name>) {
        for Name {
            name,
            kind,
            position,
        } in names
        {
            let positions = self.by_name.entry((name, kind)).or_default();
            if !positions
                .iter()
                .any(|other| other.distance_to(position) < SAME_PLACE)
            {
                positions.push(position);
            }
        }
    }

    pub fn len(&self) -> usize {
        self.by_name.values().map(Vec::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.by_name.is_empty()
    }

    /// The name of the largest place nearest to `centre`, to name an area after.
    pub fn main_place(&self, centre: LonLat) -> Option<&str> {
        const SIZES: [&str; 6] = ["City", "Town", "Village", "Suburb", "Island", "Hamlet"];
        self.by_name
            .iter()
            .filter_map(|((name, kind), positions)| {
                let size = SIZES.iter().position(|size| size == kind)?;
                let distance = positions
                    .iter()
                    .map(|position| position.distance_to(centre))
                    .fold(f64::INFINITY, f64::min);
                Some((size, distance, name.as_str()))
            })
            .min_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)))
            .map(|(_, _, name)| name)
    }

    pub fn into_names(self) -> Vec<Name> {
        self.by_name
            .into_iter()
            .flat_map(|((name, kind), positions)| {
                positions.into_iter().map(move |position| Name {
                    name: name.clone(),
                    kind: kind.clone(),
                    position,
                })
            })
            .collect()
    }
}

fn same_place(a: &Name, b: &Name) -> bool {
    a.name == b.name && a.kind == b.kind && a.position.distance_to(b.position) < SAME_PLACE
}

/// Where a feature's name belongs.
fn anchor(geometry: &Geometry) -> Option<[f32; 2]> {
    match geometry {
        Geometry::Points(points) => points.first().copied(),
        Geometry::Lines(lines) => {
            let line = lines.iter().max_by_key(|line| line.len())?;
            line.get(line.len() / 2).copied()
        }
        Geometry::Rings(rings) => {
            let ring = rings.first().filter(|ring| !ring.is_empty())?;
            let count = ring.len() as f32;
            let [x, y] = ring
                .iter()
                .fold([0.0, 0.0], |[x, y], point| [x + point[0], y + point[1]]);
            Some([x / count, y / count])
        }
    }
}

/// `"bus_stop"` becomes `"Bus stop"`.
fn readable(class: &str) -> String {
    let text = class.replace('_', " ");
    let mut letters = text.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => "Place".to_owned(),
    }
}

fn state_number(state: AreaState) -> i64 {
    match state {
        AreaState::Downloading => 0,
        AreaState::Ready => 1,
        AreaState::Incomplete => 2,
    }
}

fn state_of(number: i64) -> AreaState {
    match number {
        0 => AreaState::Downloading,
        1 => AreaState::Ready,
        _ => AreaState::Incomplete,
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Feature, Layer};

    #[test]
    fn files_without_a_version_are_kept_and_newer_ones_left_alone() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("offline.sqlite3");
        let corners = [LonLat::new(13.0, 52.0), LonLat::new(13.1, 52.1)];
        Areas::open(&path)
            .unwrap()
            .create("Potsdam", corners)
            .unwrap();
        let version = |version: i64| {
            let connection = Connection::open(&path).unwrap();
            connection
                .pragma_update(None, "user_version", version)
                .unwrap();
        };
        version(0);
        assert_eq!(Areas::open(&path).unwrap().list().unwrap().len(), 1);
        version(VERSION + 1);
        assert!(matches!(Areas::open(&path), Err(Error::TooNew)));
        version(VERSION);
        assert_eq!(Areas::open(&path).unwrap().list().unwrap().len(), 1);
    }

    fn name(text: &str, lon: f64, lat: f64) -> Name {
        Name {
            name: text.to_owned(),
            kind: "Museum".to_owned(),
            position: LonLat::new(lon, lat),
        }
    }

    #[test]
    fn areas_share_tiles_and_give_them_back() {
        let areas = Areas::in_memory().unwrap();
        let corners = [LonLat::new(13.3, 52.4), LonLat::new(13.5, 52.6)];
        let a = areas.create("Berlin", corners).unwrap();
        let b = areas.create("Mitte", corners).unwrap();
        areas.add_tile(a, "t#14/1/1", &[1; 10]).unwrap();
        areas.add_tile(a, "t#14/1/2", &[2; 20]).unwrap();
        areas.add_tile(b, "t#14/1/2", &[2; 20]).unwrap();
        areas.set_state(a, AreaState::Ready).unwrap();

        let list = areas.list().unwrap();
        assert_eq!(list.len(), 2);
        let berlin = list.iter().find(|area| area.id == a).unwrap();
        assert_eq!(
            (berlin.tiles, berlin.bytes, berlin.state),
            (2, 30, AreaState::Ready)
        );
        assert!(areas.has_tile(b, "t#14/1/2").unwrap());
        assert!(!areas.has_tile(b, "t#14/1/1").unwrap());

        areas.delete(a).unwrap();
        assert!(areas.get("t#14/1/1").unwrap().is_none());
        assert_eq!(areas.get("t#14/1/2").unwrap().unwrap().data, [2; 20]);
        areas.delete(b).unwrap();
        assert!(areas.get("t#14/1/2").unwrap().is_none());
    }

    #[test]
    fn only_kept_tiles_are_refreshed() {
        let areas = Areas::in_memory().unwrap();
        let area = areas.create("Here", [LonLat::new(0.0, 0.0); 2]).unwrap();
        areas.add_tile(area, "kept", &[1]).unwrap();
        areas.refresh("kept", &[2]).unwrap();
        areas.refresh("other", &[3]).unwrap();
        assert_eq!(areas.get("kept").unwrap().unwrap().data, [2]);
        assert!(areas.get("other").unwrap().is_none());
    }

    #[test]
    fn names_are_found_by_the_start_of_their_words() {
        let areas = Areas::in_memory().unwrap();
        let area = areas
            .create("Berlin", [LonLat::new(13.0, 52.0); 2])
            .unwrap();
        areas
            .replace_names(
                area,
                &[
                    name("Pergamonmuseum", 13.396, 52.521),
                    name("Jüdisches Museum", 13.395, 52.502),
                    name("Museum für Naturkunde", 13.379, 52.530),
                    name("Museum", 14.43, 50.09),
                ],
            )
            .unwrap();
        let here = LonLat::new(13.4, 52.5);
        let found = |text| {
            areas
                .search(text, here, 10)
                .unwrap()
                .into_iter()
                .map(|name| name.name)
                .collect::<Vec<_>>()
        };
        // The exact name first, then names that start with it, then the rest by distance.
        assert_eq!(
            found("museum"),
            ["Museum", "Museum für Naturkunde", "Jüdisches Museum"]
        );
        assert_eq!(found("judisches mus"), ["Jüdisches Museum"]);
        assert!(found("\"").is_empty());
        assert!(found("Louvre").is_empty());
    }

    #[test]
    fn deleted_areas_give_their_space_back() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("areas.sqlite3");
        let areas = Areas::open(&path).unwrap();
        let area = areas.create("Big", [LonLat::new(0.0, 0.0); 2]).unwrap();
        for tile in 0..100 {
            areas
                .add_tile(area, &format!("t#{tile}"), &[7; 20_000])
                .unwrap();
        }
        areas.delete(area).unwrap();
        let free: i64 = areas
            .lock()
            .query_row("PRAGMA freelist_count", [], |row| row.get(0))
            .unwrap();
        assert_eq!(free, 0);
    }

    #[test]
    fn interrupted_downloads_are_marked_incomplete() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("areas.sqlite3");
        let area = {
            let areas = Areas::open(&path).unwrap();
            areas.create("Half", [LonLat::new(1.0, 1.0); 2]).unwrap()
        };
        let areas = Areas::open(&path).unwrap();
        let list = areas.list().unwrap();
        assert_eq!((list[0].id, list[0].state), (area, AreaState::Incomplete));
    }

    #[test]
    fn tiles_give_their_names_once() {
        let feature = |geometry, text: &[(&'static str, &'static str)]| {
            Feature::new(geometry, text.iter().copied())
        };
        let tile = VectorTile {
            layers: vec![
                Layer {
                    name: "poi".into(),
                    features: vec![
                        feature(
                            Geometry::Points(vec![[0.5, 0.5]]),
                            &[("name", "Bode-Museum"), ("class", "museum")],
                        ),
                        // Outside the tile: its neighbour names it.
                        feature(
                            Geometry::Points(vec![[1.2, 0.5]]),
                            &[("name", "Elsewhere"), ("class", "museum")],
                        ),
                        feature(
                            Geometry::Points(vec![[0.2, 0.2]]),
                            &[("name", "Stop"), ("class", "bus"), ("subclass", "bus_stop")],
                        ),
                    ],
                },
                Layer {
                    name: "transportation_name".into(),
                    features: vec![feature(
                        Geometry::Lines(vec![vec![[0.1, 0.1], [0.3, 0.3], [0.5, 0.5]]]),
                        &[("name", "Unter den Linden"), ("class", "primary")],
                    )],
                },
            ],
        };
        let names = names_in(&tile, TileId::new(14, 8802, 5373));
        let kinds: Vec<_> = names
            .iter()
            .map(|name| (name.name.as_str(), name.kind.as_str()))
            .collect();
        assert_eq!(
            kinds,
            [
                ("Bode-Museum", "Museum"),
                ("Stop", "Bus stop"),
                ("Unter den Linden", "Street")
            ]
        );
        let berlin = LonLat::new(13.4, 52.52);
        assert!(names[0].position.distance_to(berlin) < 5_000.0);

        let mut set = NameSet::default();
        set.add(names.clone());
        set.add(names);
        let mut town = name("Mitte", 13.40, 52.52);
        town.kind = "Suburb".into();
        set.add(vec![town]);
        assert_eq!(set.len(), 4);
        assert_eq!(set.main_place(berlin), Some("Mitte"));
    }
}
