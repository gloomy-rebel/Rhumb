//! Places in GPX and GeoJSON files, which other map apps can read too.

use crate::{Error, Saved};
use geojson::{Feature, FeatureCollection, GeoJson, Geometry, GeometryValue, JsonObject};
use gpx::{Gpx, GpxVersion, Link, Metadata, Waypoint};
use rhumb_geo::LonLat;
use rhumb_services::{Address, OsmId, OsmKind, Place};
use serde_json::{Value, json};

/// Most places taken from one file.
const MAX_PLACES: usize = 10_000;
/// Northern and southern limit of the map.
const MAX_LAT: f64 = 85.0511;
const OSM: &str = "https://www.openstreetmap.org/";
const UNNAMED: &str = "Unnamed place";
const KIND: &str = "Imported place";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Gpx,
    GeoJson,
}

impl Format {
    pub const ALL: [Self; 2] = [Self::Gpx, Self::GeoJson];

    pub fn extension(self) -> &'static str {
        match self {
            Self::Gpx => "gpx",
            Self::GeoJson => "geojson",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Gpx => "GPX",
            Self::GeoJson => "GeoJSON",
        }
    }

    /// Tells the format from the first character that is not blank.
    fn of(content: &[u8]) -> Option<Self> {
        let content = content.strip_prefix(b"\xef\xbb\xbf").unwrap_or(content);
        match content.iter().find(|byte| !byte.is_ascii_whitespace()) {
            Some(b'<') => Some(Self::Gpx),
            Some(b'{') => Some(Self::GeoJson),
            _ => None,
        }
    }
}

/// What was read from a file.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Imported {
    /// The name the file gives its places, if any.
    pub name: Option<String>,
    /// Each place with its note.
    pub places: Vec<(Place, String)>,
    /// Lines, areas, tracks and broken entries, which are left out.
    pub skipped: usize,
}

impl Imported {
    fn add(&mut self, position: Option<LonLat>, place: impl FnOnce(LonLat) -> (Place, String)) {
        match position.filter(|_| self.places.len() < MAX_PLACES) {
            Some(position) => self.places.push(place(position)),
            None => self.skipped += 1,
        }
    }
}

/// A position that can be shown on the map.
fn valid(lon: f64, lat: f64) -> Option<LonLat> {
    let fits = lon.is_finite() && lat.is_finite() && lon.abs() <= 180.0 && lat.abs() <= MAX_LAT;
    fits.then(|| LonLat::new(lon, lat))
}

/// Writes places to a file, under the name of their collection.
pub fn export(format: Format, name: &str, places: &[Saved]) -> Result<Vec<u8>, Error> {
    match format {
        Format::Gpx => export_gpx(name, places),
        Format::GeoJson => export_geojson(name, places),
    }
}

/// Reads the places in a GPX or GeoJSON file.
pub fn import(content: &[u8]) -> Result<Imported, Error> {
    match Format::of(content) {
        Some(Format::Gpx) => import_gpx(content),
        Some(Format::GeoJson) => {
            let text = std::str::from_utf8(content).map_err(|_| Error::UnknownFormat)?;
            import_geojson(text.trim_start_matches('\u{feff}'))
        }
        None => Err(Error::UnknownFormat),
    }
}

fn osm_link(id: OsmId) -> String {
    format!("{OSM}{}/{}", id.kind, id.id)
}

/// Reads a link such as `https://www.openstreetmap.org/node/42` or `node/42`.
fn osm_id(text: &str) -> Option<OsmId> {
    let text = text.strip_prefix(OSM).unwrap_or(text);
    let (kind, id) = text.split_once('/')?;
    let kind = match kind {
        "node" => OsmKind::Node,
        "way" => OsmKind::Way,
        "relation" => OsmKind::Relation,
        _ => return None,
    };
    let id = id.split(['#', '?', '/']).next()?.parse().ok()?;
    Some(OsmId { kind, id })
}

fn export_gpx(name: &str, places: &[Saved]) -> Result<Vec<u8>, Error> {
    let mut waypoints = Vec::new();
    for saved in places {
        let place = &saved.place;
        let LonLat { lon, lat } = place.position;
        // The gpx crate takes its points from geojson, which knows how to make them.
        let mut waypoint = Waypoint::new(GeometryValue::new_point([lon, lat]).try_into()?);
        waypoint.name = Some(place.name.clone());
        waypoint.type_ = Some(place.kind.clone()).filter(|kind| !kind.is_empty());
        waypoint.description = Some(saved.note.clone()).filter(|note| !note.is_empty());
        let lines = place.address.lines();
        waypoint.comment = (!lines.is_empty()).then(|| lines.join(", "));
        if let Some(id) = place.osm {
            waypoint.links.push(Link {
                href: osm_link(id),
                text: Some("OpenStreetMap".to_owned()),
                type_: None,
            });
        }
        waypoints.push(waypoint);
    }
    let gpx = Gpx {
        version: GpxVersion::Gpx11,
        creator: Some("Rhumb".to_owned()),
        metadata: Some(Metadata {
            name: Some(name.to_owned()),
            ..Metadata::default()
        }),
        waypoints,
        ..Gpx::default()
    };
    let mut bytes = Vec::new();
    gpx::write(&gpx, &mut bytes)?;
    Ok(bytes)
}

/// A way from place to place, as directions show it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Way {
    pub name: String,
    /// The start, the places on the way and the destination.
    pub stops: Vec<(String, LonLat)>,
    /// The line to follow.
    pub path: Vec<LonLat>,
    /// What to do, and where.
    pub instructions: Vec<(String, LonLat)>,
}

/// Writes a way to a GPX file: its stops as waypoints, its line as a track, and its
/// instructions as a route, which devices can read out.
pub fn export_way(way: &Way) -> Result<Vec<u8>, Error> {
    let point = |position: LonLat| -> Result<Waypoint, Error> {
        Ok(Waypoint::new(
            GeometryValue::new_point([position.lon, position.lat]).try_into()?,
        ))
    };
    let named = |name: &str, position: LonLat| -> Result<Waypoint, Error> {
        let mut waypoint = point(position)?;
        waypoint.name = Some(name.to_owned()).filter(|name| !name.is_empty());
        Ok(waypoint)
    };
    let mut track = gpx::Track::new();
    track.name = Some(way.name.clone());
    track.segments.push(gpx::TrackSegment {
        points: way
            .path
            .iter()
            .map(|&p| point(p))
            .collect::<Result<_, _>>()?,
    });
    let mut route = gpx::Route::new();
    route.name = Some(way.name.clone());
    route.points = way
        .instructions
        .iter()
        .map(|(text, position)| named(text, *position))
        .collect::<Result<_, _>>()?;
    let gpx = Gpx {
        version: GpxVersion::Gpx11,
        creator: Some("Rhumb".to_owned()),
        metadata: Some(Metadata {
            name: Some(way.name.clone()),
            ..Metadata::default()
        }),
        waypoints: way
            .stops
            .iter()
            .map(|(name, position)| named(name, *position))
            .collect::<Result<_, _>>()?,
        tracks: vec![track],
        routes: if route.points.is_empty() {
            Vec::new()
        } else {
            vec![route]
        },
    };
    let mut bytes = Vec::new();
    gpx::write(&gpx, &mut bytes)?;
    Ok(bytes)
}

fn import_gpx(content: &[u8]) -> Result<Imported, Error> {
    let gpx = gpx::read(content)?;
    let mut imported = Imported {
        name: gpx.metadata.and_then(|metadata| metadata.name),
        skipped: gpx.tracks.len() + gpx.routes.len(),
        ..Imported::default()
    };
    for waypoint in gpx.waypoints {
        let point = waypoint.point();
        imported.add(valid(point.x(), point.y()), |position| {
            let name = waypoint.name.filter(|name| !name.trim().is_empty());
            let kind = waypoint.type_.filter(|kind| !kind.trim().is_empty());
            let mut place = Place::at(
                position,
                name.unwrap_or_else(|| UNNAMED.to_owned()),
                kind.unwrap_or_else(|| KIND.to_owned()),
            );
            place.osm = waypoint.links.iter().find_map(|link| osm_id(&link.href));
            // The comment holds the address, which the place already has.
            (place, waypoint.description.unwrap_or_default())
        });
    }
    Ok(imported)
}

fn export_geojson(name: &str, places: &[Saved]) -> Result<Vec<u8>, Error> {
    let features = places.iter().map(|saved| {
        let place = &saved.place;
        let LonLat { lon, lat } = place.position;
        let mut properties = JsonObject::new();
        properties.insert("name".to_owned(), json!(place.name));
        properties.insert("kind".to_owned(), json!(place.kind));
        if !saved.note.is_empty() {
            properties.insert("note".to_owned(), json!(saved.note));
        }
        if !place.address.is_empty() {
            let address = serde_json::to_value(&place.address).unwrap_or_default();
            properties.insert("address".to_owned(), address);
        }
        if let Some(id) = place.osm {
            properties.insert("osm".to_owned(), json!(osm_link(id)));
        }
        Feature {
            geometry: Some(Geometry::new_point([lon, lat])),
            properties: Some(properties),
            ..Feature::default()
        }
    });
    let mut collection = FeatureCollection::from_iter(features);
    let mut members = JsonObject::new();
    members.insert("name".to_owned(), json!(name));
    collection.foreign_members = Some(members);
    let mut bytes = serde_json::to_vec_pretty(&collection)?;
    bytes.push(b'\n');
    Ok(bytes)
}

fn import_geojson(text: &str) -> Result<Imported, Error> {
    let mut imported = Imported::default();
    match text.parse::<GeoJson>()? {
        GeoJson::FeatureCollection(collection) => {
            imported.name = collection
                .foreign_members
                .as_ref()
                .and_then(|members| text_of(members, &["name", "title"]));
            for feature in collection.features {
                add_feature(&mut imported, feature);
            }
        }
        GeoJson::Feature(feature) => add_feature(&mut imported, feature),
        GeoJson::Geometry(geometry) => {
            add_points(&mut imported, &geometry.value, &JsonObject::new())
        }
    }
    Ok(imported)
}

fn add_feature(imported: &mut Imported, feature: Feature) {
    let properties = feature.properties.unwrap_or_default();
    match feature.geometry {
        Some(geometry) => add_points(imported, &geometry.value, &properties),
        None => imported.skipped += 1,
    }
}

/// Adds every point of a geometry, each with the same properties.
fn add_points(imported: &mut Imported, value: &GeometryValue, properties: &JsonObject) {
    let mut add = |coordinates: &geojson::Position| {
        let position = match coordinates.as_slice() {
            [lon, lat, ..] => valid(*lon, *lat),
            _ => None,
        };
        imported.add(position, |position| place_from(position, properties));
    };
    match value {
        GeometryValue::Point { coordinates } => add(coordinates),
        GeometryValue::MultiPoint { coordinates } => coordinates.iter().for_each(add),
        GeometryValue::GeometryCollection { geometries } => {
            for geometry in geometries {
                add_points(imported, &geometry.value, properties);
            }
        }
        _ => imported.skipped += 1,
    }
}

/// The first of these properties that holds text.
fn text_of(properties: &JsonObject, names: &[&str]) -> Option<String> {
    names.iter().find_map(|name| match properties.get(*name) {
        Some(Value::String(text)) if !text.trim().is_empty() => Some(text.trim().to_owned()),
        _ => None,
    })
}

fn place_from(position: LonLat, properties: &JsonObject) -> (Place, String) {
    let name = text_of(properties, &["name", "title", "Name", "label"]);
    let kind = text_of(properties, &["kind", "category", "amenity"]);
    let mut place = Place::at(
        position,
        name.unwrap_or_else(|| UNNAMED.to_owned()),
        kind.unwrap_or_else(|| KIND.to_owned()),
    );
    if let Some(address) = properties.get("address").filter(|value| value.is_object()) {
        place.address = serde_json::from_value::<Address>(address.clone()).unwrap_or_default();
    }
    place.osm = text_of(properties, &["osm"]).and_then(|link| osm_id(&link));
    let note = text_of(properties, &["note", "description", "desc"]);
    (place, note.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Library, Tint};

    #[test]
    fn ways_become_tracks_that_other_apps_read() {
        let way = Way {
            name: "Berlin to Potsdam".into(),
            stops: vec![
                ("Berlin".into(), LonLat::new(13.4, 52.52)),
                ("Potsdam".into(), LonLat::new(13.06, 52.4)),
            ],
            path: vec![
                LonLat::new(13.4, 52.52),
                LonLat::new(13.2, 52.45),
                LonLat::new(13.06, 52.4),
            ],
            instructions: vec![("Turn right onto A 115".into(), LonLat::new(13.2, 52.45))],
        };
        let bytes = export_way(&way).unwrap();
        let read = gpx::read(bytes.as_slice()).unwrap();
        assert_eq!(
            read.metadata.unwrap().name.as_deref(),
            Some("Berlin to Potsdam")
        );
        assert_eq!(read.waypoints.len(), 2);
        assert_eq!(read.tracks[0].segments[0].points.len(), 3);
        let turn = &read.routes[0].points[0];
        assert_eq!(turn.name.as_deref(), Some("Turn right onto A 115"));
        assert_eq!((turn.point().x(), turn.point().y()), (13.2, 52.45));
        // Rhumb's own import takes the stops and leaves the line alone.
        let imported = import(&bytes).unwrap();
        assert_eq!((imported.places.len(), imported.skipped), (2, 2));
    }

    fn library_with_places() -> (Library, uuid::Uuid) {
        let library = Library::in_memory().unwrap();
        let trip = library
            .create_collection("Berlin & more", Tint::Teal)
            .unwrap();
        let mut gate = Place::at(LonLat::new(13.37770, 52.51628), "Brandenburger Tor", "Gate");
        gate.address.street = "Pariser Platz".into();
        gate.address.city = "Berlin".into();
        gate.osm = Some(OsmId {
            kind: OsmKind::Way,
            id: 518_071_791,
        });
        let pin = Place::at(LonLat::new(-0.1276, 51.5072), "Dropped <pin> \"1\"", "");
        let id = library.add_to(trip, &gate).unwrap();
        library.add_to(trip, &pin).unwrap();
        library.set_note(id, "Go early.\nTake the U5.").unwrap();
        (library, trip)
    }

    #[test]
    fn places_survive_a_round_trip_through_both_formats() {
        let (mut library, trip) = library_with_places();
        let saved = library.places_in(trip).unwrap();
        for format in Format::ALL {
            let file = export(format, "Berlin & more", &saved).unwrap();
            let imported = import(&file).unwrap();
            assert_eq!(
                imported.name.as_deref(),
                Some("Berlin & more"),
                "{format:?}"
            );
            assert_eq!(imported.skipped, 0);
            assert_eq!(imported.places.len(), 2);
            let (gate, note) = &imported.places[0];
            assert_eq!(note, "Go early.\nTake the U5.");
            assert_eq!(gate.name, "Brandenburger Tor");
            assert_eq!(gate.kind, "Gate");
            assert_eq!(gate.osm, saved[0].place.osm);
            assert!(gate.position.distance_to(saved[0].place.position) < 0.01);
            if format == Format::GeoJson {
                assert_eq!(gate.address, saved[0].place.address);
            }
            assert_eq!(imported.places[1].0.name, "Dropped <pin> \"1\"");

            // Importing again finds the same places, so nothing is saved twice.
            let copy = library.add_imported(&imported, Tint::Red).unwrap();
            assert_eq!(library.places_in(copy).unwrap().len(), 2);
            assert_eq!(library.all_saved().unwrap().len(), 2);
            assert_eq!(
                library.collection(copy).unwrap().unwrap().name,
                "Berlin & more"
            );
        }
    }

    #[test]
    fn other_apps_files_are_read() {
        let gpx = br#"<?xml version="1.0"?>
            <gpx version="1.1" creator="x" xmlns="http://www.topografix.com/GPX/1/1">
              <wpt lat="48.8584" lon="2.2945"><name>Tour Eiffel</name><desc>Top</desc></wpt>
              <wpt lat="89" lon="2"><name>Off the map</name></wpt>
              <wpt lat="48.86" lon="2.33"></wpt>
              <trk><trkseg><trkpt lat="48.1" lon="2.1"/></trkseg></trk>
            </gpx>"#;
        let imported = import(gpx).unwrap();
        assert_eq!(imported.name, None);
        assert_eq!(imported.skipped, 2);
        let names: Vec<_> = imported
            .places
            .iter()
            .map(|(place, _)| &*place.name)
            .collect();
        assert_eq!(names, ["Tour Eiffel", UNNAMED]);
        assert_eq!(imported.places[0].1, "Top");

        let geojson = "\u{feff}\n{\"type\":\"FeatureCollection\",\"features\":[
            {\"type\":\"Feature\",\"properties\":{\"title\":\"Café\",\"description\":\"Nice\"},
             \"geometry\":{\"type\":\"Point\",\"coordinates\":[2.35,48.85,35]}},
            {\"type\":\"Feature\",\"properties\":null,
             \"geometry\":{\"type\":\"MultiPoint\",\"coordinates\":[[1,2],[3,4]]}},
            {\"type\":\"Feature\",\"properties\":{},
             \"geometry\":{\"type\":\"LineString\",\"coordinates\":[[1,2],[3,4]]}},
            {\"type\":\"Feature\",\"properties\":{},\"geometry\":null}]}";
        let imported = import(geojson.as_bytes()).unwrap();
        assert_eq!(imported.places.len(), 3);
        assert_eq!(imported.skipped, 2);
        assert_eq!(imported.places[0].0.name, "Café");
        assert_eq!(imported.places[0].0.kind, KIND);
        assert_eq!(imported.places[0].1, "Nice");
    }

    #[test]
    fn other_files_are_refused() {
        assert!(matches!(import(b"name,lat,lon"), Err(Error::UnknownFormat)));
        assert!(matches!(import(b""), Err(Error::UnknownFormat)));
        assert!(matches!(import(b"<gpx"), Err(Error::Gpx(_))));
        assert!(matches!(import(b"{\"type\":1}"), Err(Error::GeoJson(_))));
    }

    #[test]
    fn links_to_openstreetmap_are_understood() {
        let id = osm_id("https://www.openstreetmap.org/node/42#map=17/1/2").unwrap();
        assert_eq!((id.kind, id.id), (OsmKind::Node, 42));
        assert_eq!(osm_id("way/7").map(|id| id.id), Some(7));
        assert_eq!(osm_id("https://example.com/node/42"), None);
        assert_eq!(osm_id("node/x"), None);
    }
}
