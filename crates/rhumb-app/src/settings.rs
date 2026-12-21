//! Choices that are remembered between launches.

use anyhow::{Context, Result};
use rhumb_geo::{Camera, LonLat, MAX_PITCH};
use rhumb_render::{Ground, Theme};
use rhumb_services::{Avoid, Travel};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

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
            ..Camera::new(centre, or(self.zoom, default.zoom))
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

/// Reads and writes the settings file.
#[derive(Debug)]
pub struct SettingsFile {
    path: PathBuf,
    /// Set when the file could not be understood, so that it is not overwritten.
    protected: bool,
}

impl SettingsFile {
    /// Opens the settings, falling back to the defaults if there are none.
    pub fn open(path: PathBuf) -> (Self, Settings) {
        let (settings, protected) = match read(&path) {
            Ok(settings) => (settings.unwrap_or_default(), false),
            Err(error) => {
                tracing::error!(%error, "using default settings");
                (Settings::default(), true)
            }
        };
        (Self { path, protected }, settings)
    }

    pub fn save(&self, settings: &Settings) -> Result<()> {
        if self.protected {
            return Ok(());
        }
        let folder = self.path.parent().context("settings need a folder")?;
        std::fs::create_dir_all(folder)?;
        // Replacing the file in one step keeps it whole if the app is stopped midway.
        let draft = self.path.with_extension("toml.new");
        std::fs::write(&draft, toml::to_string_pretty(settings)?)?;
        std::fs::rename(&draft, &self.path)?;
        Ok(())
    }
}

fn read(path: &Path) -> Result<Option<Settings>> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("cannot read {}", path.display())),
    };
    let settings =
        toml::from_str(&text).with_context(|| format!("cannot understand {}", path.display()))?;
    Ok(Some(settings))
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

    #[test]
    fn a_damaged_file_is_left_alone() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.toml");
        std::fs::write(&path, "style = 7").unwrap();
        let (file, settings) = SettingsFile::open(path.clone());
        assert_eq!(settings, Settings::default());
        file.save(&settings).unwrap();
        assert_eq!(std::fs::read_to_string(path).unwrap(), "style = 7");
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
