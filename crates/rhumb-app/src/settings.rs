//! Choices that are remembered between launches.

use anyhow::{Context, Result};
use rhumb_geo::{Camera, LonLat, MAX_PITCH, MAX_ZOOM};
use rhumb_render::{Ground, Theme};
use rhumb_services::{Avoid, Travel};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use toml::{Table, Value};

/// Address of the default map service.
const MAP_SERVICE: &str = "https://tiles.openfreemap.org/planet";
const SEARCH_SERVICE: &str = "https://photon.komoot.io";
const DETAILS_SERVICE: &str = "https://overpass-api.de/api/interpreter";
const ROUTE_SERVICE: &str = "https://valhalla1.openstreetmap.de";
const TRANSIT_SERVICE: &str = "https://api.transitous.org";
/// Sentinel-2 cloudless 2016, which is CC BY 4.0. Later years may not be used commercially,
/// and the 2017 layer has no imagery in many places.
const IMAGERY_SERVICE: &str =
    "https://tiles.maps.eox.at/wmts/1.0.0/s2cloudless_3857/default/g/{z}/{y}/{x}.jpg";
const TERRAIN_SERVICE: &str = "https://tiles.mapterhorn.com/{z}/{x}/{y}.webp";
const WIKIPEDIA: &str = "https://{language}.wikipedia.org";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub style: MapStyle,
    /// TileJSON address of a vector tile service that follows the OpenMapTiles schema.
    pub map_service: String,
    /// Address of image tiles with `{z}`, `{x}` and `{y}`, for the satellite styles. Like the
    /// services below, it is turned off when empty.
    pub imagery_service: String,
    /// Address of elevation tiles in the Terrarium encoding, with `{z}`, `{x}` and `{y}`,
    /// for shading hills.
    pub terrain_service: String,
    /// Address of a Photon server.
    pub search_service: String,
    /// Address of an Overpass server, for opening hours and websites.
    pub details_service: String,
    /// Address of a Valhalla server, for directions.
    pub route_service: String,
    /// Address of a MOTIS server, for public transport.
    pub transit_service: String,
    pub wikipedia: String,
    /// Asks the search service while typing. Public servers do not want that, so only turn
    /// it on with a server of your own.
    pub search_while_typing: bool,
    /// Remembers the places that were opened.
    pub keep_recent: bool,
    /// Skips animations.
    pub reduce_motion: bool,
    /// How much larger than usual the interface is drawn, from 0.8 to 1.6.
    pub interface_size: f32,
    /// A language code such as `de` for the interface, search and directions. Empty for
    /// the language of the system.
    pub language: String,
    pub directions: Preferences,
    pub view: View,
}

/// How the user likes to travel.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub travel: Travel,
    pub avoid: Avoid,
}

/// Where the map was left.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct View {
    pub longitude: f64,
    pub latitude: f64,
    pub zoom: f64,
    /// Degrees clockwise from north.
    pub bearing: f64,
    /// Degrees away from looking straight down.
    pub tilt: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MapStyle {
    /// Follows the system appearance.
    #[default]
    Automatic,
    Daylight,
    Midnight,
    Quiet,
    /// Imagery alone.
    Satellite,
    /// Imagery with roads and names.
    Hybrid,
}

impl MapStyle {
    pub const ALL: [Self; 6] = [
        Self::Automatic,
        Self::Daylight,
        Self::Midnight,
        Self::Quiet,
        Self::Satellite,
        Self::Hybrid,
    ];

    pub fn theme(self, system_is_dark: bool) -> Theme {
        match self {
            Self::Automatic if system_is_dark => Theme::midnight(),
            Self::Automatic | Self::Daylight => Theme::daylight(),
            Self::Midnight => Theme::midnight(),
            Self::Quiet => Theme::quiet(),
            Self::Satellite | Self::Hybrid => Theme::satellite(),
        }
    }

    pub fn ground(self) -> Ground {
        match self {
            Self::Satellite => Ground::Satellite,
            Self::Hybrid => Ground::Hybrid,
            _ => Ground::Map,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Automatic => tr!("style-automatic"),
            Self::Daylight => tr!("style-daylight"),
            Self::Midnight => tr!("style-midnight"),
            Self::Quiet => tr!("style-quiet"),
            Self::Satellite => tr!("style-satellite"),
            Self::Hybrid => tr!("style-hybrid"),
        }
    }
}

/// Sizes the interface can be drawn at.
pub const INTERFACE_SIZES: [f32; 7] = [0.8, 0.9, 1.0, 1.15, 1.3, 1.45, 1.6];

impl Settings {
    /// The size of the interface, kept to one that works.
    pub fn interface_size(&self) -> f32 {
        let size = self.interface_size;
        if size.is_finite() {
            size.clamp(
                INTERFACE_SIZES[0],
                INTERFACE_SIZES[INTERFACE_SIZES.len() - 1],
            )
        } else {
            1.0
        }
    }

    /// Makes the interface a size larger, or smaller, or brings it back to normal.
    pub fn resize_interface(&mut self, steps: i32) {
        let now = self.interface_size();
        self.interface_size = match steps.signum() {
            1 => INTERFACE_SIZES.into_iter().find(|&size| size > now + 0.01),
            -1 => INTERFACE_SIZES
                .into_iter()
                .rev()
                .find(|&size| size < now - 0.01),
            _ => Some(1.0),
        }
        .unwrap_or(now);
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            style: MapStyle::default(),
            map_service: MAP_SERVICE.to_owned(),
            imagery_service: IMAGERY_SERVICE.to_owned(),
            terrain_service: TERRAIN_SERVICE.to_owned(),
            search_service: SEARCH_SERVICE.to_owned(),
            details_service: DETAILS_SERVICE.to_owned(),
            route_service: ROUTE_SERVICE.to_owned(),
            transit_service: TRANSIT_SERVICE.to_owned(),
            wikipedia: WIKIPEDIA.to_owned(),
            search_while_typing: false,
            keep_recent: true,
            reduce_motion: false,
            interface_size: 1.0,
            language: String::new(),
            directions: Preferences::default(),
            view: View::default(),
        }
    }
}

impl Default for View {
    fn default() -> Self {
        Self {
            longitude: 10.0,
            latitude: 34.0,
            zoom: 2.2,
            bearing: 0.0,
            tilt: 0.0,
        }
    }
}

impl View {
    pub fn camera(self) -> Camera {
        let default = Self::default();
        let or = |value: f64, default: f64| if value.is_finite() { value } else { default };
        let centre = LonLat::new(
            or(self.longitude, default.longitude),
            or(self.latitude, default.latitude),
        );
        Camera {
            bearing: or(self.bearing, 0.0).to_radians(),
            pitch: or(self.tilt, 0.0).to_radians().clamp(0.0, MAX_PITCH),
            ..Camera::new(centre, or(self.zoom, default.zoom).clamp(0.0, MAX_ZOOM))
        }
    }
}

impl From<&Camera> for View {
    fn from(camera: &Camera) -> Self {
        let centre = camera.centre.to_lon_lat();
        Self {
            longitude: centre.lon,
            latitude: centre.lat,
            zoom: camera.zoom,
            bearing: camera.bearing.to_degrees(),
            tilt: camera.pitch.to_degrees(),
        }
    }
}

/// Services that stay off when their address cannot be read, rather than going back to a
/// public server the user may have turned away from.
const OPTIONAL_SERVICES: [&str; 7] = [
    "imagery_service",
    "terrain_service",
    "search_service",
    "details_service",
    "route_service",
    "transit_service",
    "wikipedia",
];

/// What was wrong with the settings file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Damage {
    /// The file could not be read at all.
    Unreadable,
    /// These entries could not be understood.
    Entries(Vec<String>),
}

/// Reads and writes the settings file.
#[derive(Debug)]
pub struct SettingsFile {
    path: PathBuf,
    /// Set when the file could not be understood, so that it is not overwritten.
    damage: Option<Damage>,
    /// Entries this version does not know, which are kept for the version that does.
    unknown: Table,
}

impl SettingsFile {
    /// Opens the settings, with the defaults for whatever is missing.
    pub fn open(path: PathBuf) -> (Self, Settings) {
        let (settings, unknown, damage) = match std::fs::read(&path) {
            Ok(data) => {
                let (settings, unknown, bad) = understand(&String::from_utf8_lossy(&data));
                let damage = (!bad.is_empty()).then_some(Damage::Entries(bad));
                (settings, unknown, damage)
            }
            Err(error) if error.kind() == ErrorKind::NotFound => Default::default(),
            Err(error) => {
                tracing::error!(%error, "using default settings");
                (Settings::default(), Table::new(), Some(Damage::Unreadable))
            }
        };
        if let Some(damage) = &damage {
            tracing::error!(?damage, "the settings file is left alone");
        }
        let file = Self {
            path,
            damage,
            unknown,
        };
        (file, settings)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn damage(&self) -> Option<&Damage> {
        self.damage.as_ref()
    }

    pub fn save(&self, settings: &Settings) -> Result<()> {
        if self.damage.is_some() {
            return Ok(());
        }
        let mut text = toml::to_string_pretty(settings)?;
        if !self.unknown.is_empty() {
            let mut table: Table = toml::from_str(&text)?;
            merge(&mut table, self.unknown.clone());
            text = toml::to_string_pretty(&table)?;
        }
        let folder = self.path.parent().context("settings need a folder")?;
        std::fs::create_dir_all(folder)?;
        // Replacing the file in one step keeps it whole if the app is stopped midway, and
        // writing it out first does so if the power fails.
        let draft = self.path.with_extension("toml.new");
        let mut file = File::create(&draft)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&draft, &self.path)?;
        Ok(())
    }
}

/// Reads as much as possible. Returns the settings, the entries this version does not know
/// and the names of those that make no sense.
fn understand(text: &str) -> (Settings, Table, Vec<String>) {
    let (table, mut bad) = match toml::from_str::<Table>(text) {
        Ok(table) => (table, Vec::new()),
        Err(_) => read_lines(text),
    };
    let mut entries = Vec::new();
    flatten(table, &mut Vec::new(), &mut entries);

    let known = Table::try_from(Settings::default()).unwrap_or_default();
    let mut good = Table::new();
    let mut unknown = Table::new();
    for (path, value) in entries {
        if !knows(&known, &path) {
            merge(&mut unknown, nest(&path, value));
            continue;
        }
        let mut next = good.clone();
        merge(&mut next, nest(&path, value));
        if next.clone().try_into::<Settings>().is_ok() {
            good = next;
        } else {
            bad.push(path.join("."));
        }
    }

    let mut settings: Table = good;
    for name in &bad {
        let careful = match name.as_str() {
            name if OPTIONAL_SERVICES.contains(&name) => Value::String(String::new()),
            "keep_recent" => Value::Boolean(false),
            _ => continue,
        };
        settings.insert(name.clone(), careful);
    }
    (settings.try_into().unwrap_or_default(), unknown, bad)
}

/// Reads a file that is not valid TOML line by line, leaving out the lines that are wrong.
fn read_lines(text: &str) -> (Table, Vec<String>) {
    let mut table = Table::new();
    let mut bad = Vec::new();
    let mut section = "";
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            section = line;
            if toml::from_str::<Table>(line).is_err() {
                bad.push(line.to_owned());
            }
            continue;
        }
        match toml::from_str::<Table>(&format!("{section}\n{line}")) {
            Ok(entry) => merge(&mut table, entry),
            Err(_) => {
                let name = line.split('=').next().unwrap_or(line).trim();
                let section = section.trim_matches(['[', ']']);
                bad.push(match section {
                    "" => name.to_owned(),
                    section => format!("{section}.{name}"),
                });
            }
        }
    }
    (table, bad)
}

/// Lists every value with the names that lead to it.
fn flatten(table: Table, path: &mut Vec<String>, entries: &mut Vec<(Vec<String>, Value)>) {
    for (name, value) in table {
        path.push(name);
        match value {
            Value::Table(inner) => flatten(inner, path, entries),
            value => entries.push((path.clone(), value)),
        }
        path.pop();
    }
}

/// Whether `path` leads to a setting, or to something in the place of one.
fn knows(known: &Table, path: &[String]) -> bool {
    match path {
        [] => true,
        [name, rest @ ..] => match known.get(name) {
            Some(Value::Table(inner)) => knows(inner, rest),
            Some(_) => true,
            None => false,
        },
    }
}

/// Wraps `value` in a table for each of the names that lead to it.
fn nest(path: &[String], value: Value) -> Table {
    let mut names = path.iter().rev();
    let mut table = Table::new();
    if let Some(last) = names.next() {
        table.insert(last.clone(), value);
    }
    for name in names {
        table = Table::from_iter([(name.clone(), Value::Table(table))]);
    }
    table
}

/// Adds the entries of `from`, which go before those already in `into`.
fn merge(into: &mut Table, from: Table) {
    for (name, value) in from {
        match (into.get_mut(&name), value) {
            (Some(Value::Table(into)), Value::Table(from)) => merge(into, from),
            (_, value) => {
                into.insert(name, value);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_interface_grows_and_shrinks_in_steps() {
        let mut settings = Settings::default();
        settings.resize_interface(1);
        assert_eq!(settings.interface_size, 1.15);
        for _ in 0..10 {
            settings.resize_interface(1);
        }
        assert_eq!(settings.interface_size, 1.6);
        settings.resize_interface(0);
        assert_eq!(settings.interface_size, 1.0);
        for _ in 0..10 {
            settings.resize_interface(-1);
        }
        assert_eq!(settings.interface_size, 0.8);
        // Sizes typed into the file are kept within reason.
        settings.interface_size = 9.0;
        assert_eq!(settings.interface_size(), 1.6);
        settings.interface_size = f32::NAN;
        assert_eq!(settings.interface_size(), 1.0);
        settings.resize_interface(-1);
        assert_eq!(settings.interface_size, 0.9);
    }

    #[test]
    fn settings_round_trip() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config/settings.toml");
        let (file, mut settings) = SettingsFile::open(path.clone());
        assert_eq!(settings, Settings::default());
        settings.style = MapStyle::Quiet;
        settings.directions.travel = Travel::Cycle;
        settings.directions.avoid.ferries = true;
        settings.view.zoom = 11.5;
        file.save(&settings).unwrap();
        assert_eq!(SettingsFile::open(path).1, settings);
    }

    /// The settings are fixed from 1.0.0 on. New ones may be added here, but none renamed or
    /// taken away. They are described in `docs/FILES.md`.
    #[test]
    fn the_format_stays_the_same() {
        let text = r#"style = "hybrid"
map_service = "a"
imagery_service = "b"
terrain_service = "c"
search_service = "d"
details_service = "e"
route_service = "f"
transit_service = "g"
wikipedia = "h"
search_while_typing = true
keep_recent = false
reduce_motion = true
interface_size = 1.15
language = "de"

[directions]
travel = "cycle"

[directions.avoid]
tolls = true
highways = true
ferries = true

[view]
longitude = 1.0
latitude = 2.0
zoom = 3.0
bearing = 4.0
tilt = 5.0
"#;
        let (settings, unknown, bad) = understand(text);
        assert!(unknown.is_empty() && bad.is_empty(), "{unknown:?} {bad:?}");
        assert_eq!(toml::to_string_pretty(&settings).unwrap(), text);
    }

    /// Opens a file with `text` and checks that saving leaves it alone.
    fn open_damaged(text: &str) -> (Settings, Vec<String>) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.toml");
        std::fs::write(&path, text).unwrap();
        let (file, settings) = SettingsFile::open(path.clone());
        file.save(&settings).unwrap();
        assert_eq!(std::fs::read_to_string(path).unwrap(), text);
        match file.damage {
            Some(Damage::Entries(bad)) => (settings, bad),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn one_wrong_entry_does_not_reset_the_others() {
        let (settings, bad) = open_damaged(
            "style = 7\nsearch_service = \"\"\n[directions]\ntravel = \"walk\"\n\
             [directions.avoid]\ntolls = 3\nferries = true\n[view]\nzoom = \"near\"",
        );
        assert_eq!(bad, ["directions.avoid.tolls", "style", "view.zoom"]);
        assert_eq!(settings.style, MapStyle::default());
        assert_eq!(settings.search_service, "");
        assert_eq!(settings.directions.travel, Travel::Walk);
        assert!(settings.directions.avoid.ferries);
        assert_eq!(settings.view, View::default());
    }

    #[test]
    fn files_that_are_not_toml_are_read_as_far_as_possible() {
        let (settings, bad) = open_damaged(
            "style = \"quiet\"\nroute_service = \"\nwikipedia = \"\"\nnonsense\n\
             [view]\nzoom = 9.0\ntilt = = 3",
        );
        assert_eq!(bad, ["route_service", "nonsense", "view.tilt"]);
        assert_eq!(settings.style, MapStyle::Quiet);
        assert_eq!(settings.wikipedia, "");
        assert_eq!(settings.view.zoom, 9.0);
    }

    #[test]
    fn a_wrong_entry_never_turns_a_service_on() {
        for name in OPTIONAL_SERVICES {
            let (settings, bad) = open_damaged(&format!("{name} = false"));
            assert_eq!(bad, [name]);
            let table = Table::try_from(settings).unwrap();
            assert_eq!(table[name].as_str(), Some(""));
        }
        assert!(!open_damaged("keep_recent = \"no\"").0.keep_recent);
    }

    #[test]
    fn entries_of_newer_versions_are_kept() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.toml");
        std::fs::write(&path, "future = [1, 2]\n[view]\nroll = 5\nzoom = 3.0").unwrap();
        let (file, mut settings) = SettingsFile::open(path.clone());
        assert_eq!(file.damage(), None);
        settings.view.zoom = 4.0;
        settings.interface_size = 1.15;
        file.save(&settings).unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.contains("interface_size = 1.15\n"), "{saved}");
        let table: Table = toml::from_str(&saved).unwrap();
        assert_eq!(table["future"].as_array().unwrap().len(), 2);
        assert_eq!(table["view"]["roll"].as_integer(), Some(5));
        assert_eq!(SettingsFile::open(path).1, settings);
    }

    proptest::proptest! {
        #[test]
        fn any_text_can_be_opened(text in "[a-z_=\\[\\]\"'.0-9 \n{}#]{0,80}") {
            understand(&text);
        }
    }

    #[test]
    fn missing_entries_use_defaults() {
        let settings: Settings = toml::from_str("style = \"midnight\"").unwrap();
        assert_eq!(settings.style, MapStyle::Midnight);
        assert_eq!(settings.map_service, MAP_SERVICE);
    }

    #[test]
    fn views_survive_odd_numbers() {
        let view = View {
            zoom: f64::NAN,
            tilt: 400.0,
            ..View::default()
        };
        assert_eq!(view.camera().zoom, View::default().zoom);
        assert_eq!(view.camera().pitch, MAX_PITCH);
    }
}
