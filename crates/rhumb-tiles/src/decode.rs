use crate::Error;
use flate2::read::GzDecoder;
use mvt_reader::feature::Value;
use std::borrow::Cow;
use std::collections::HashMap;
use std::io::Read;

/// The most a single tile may expand to, to guard against hostile responses.
const MAX_TILE_BYTES: u64 = 64 * 1024 * 1024;

/// A position inside a tile, where `0.0..1.0` is the tile itself.
pub type Point = [f32; 2];

/// A decoded Mapbox Vector Tile.
#[derive(Debug, Clone, Default)]
pub struct VectorTile {
    pub layers: Vec<Layer>,
}

#[derive(Debug, Clone)]
pub struct Layer {
    pub name: String,
    pub features: Vec<Feature>,
}

#[derive(Debug, Clone)]
pub struct Feature {
    pub geometry: Geometry,
    properties: HashMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Geometry {
    Points(Vec<Point>),
    Lines(Vec<Vec<Point>>),
    /// Every ring of every polygon, to be filled with the even-odd rule.
    Rings(Vec<Vec<Point>>),
}

impl VectorTile {
    /// Decodes a tile, which may be compressed with gzip.
    pub fn decode(data: &[u8]) -> Result<Self, Error> {
        if data.is_empty() {
            return Ok(Self::default());
        }
        let data = unpack(data)?.into_owned();
        let unreadable = |error: mvt_reader::error::ParserError| Error::Decode(error.to_string());
        let reader = mvt_reader::Reader::new(data).map_err(unreadable)?;
        let layers = reader
            .get_layer_metadata()
            .map_err(unreadable)?
            .into_iter()
            .map(|meta| {
                let scale = 1.0 / meta.extent.max(1) as f32;
                let features = reader
                    .get_features(meta.layer_index)
                    .map_err(unreadable)?
                    .into_iter()
                    .filter_map(|feature| {
                        Some(Feature {
                            geometry: convert(feature.geometry, scale)?,
                            properties: feature.properties.unwrap_or_default(),
                        })
                    })
                    .collect();
                Ok(Layer {
                    name: meta.name,
                    features,
                })
            })
            .collect::<Result<_, Error>>()?;
        Ok(Self { layers })
    }

    pub fn layer(&self, name: &str) -> &[Feature] {
        self.layers
            .iter()
            .find(|layer| layer.name == name)
            .map_or(&[], |layer| &layer.features)
    }
}

/// Undoes gzip compression, if there is any.
pub(crate) fn unpack(data: &[u8]) -> Result<Cow<'_, [u8]>, Error> {
    if !data.starts_with(&[0x1f, 0x8b]) {
        return Ok(Cow::Borrowed(data));
    }
    let mut plain = Vec::with_capacity(data.len() * 3);
    GzDecoder::new(data)
        .take(MAX_TILE_BYTES)
        .read_to_end(&mut plain)?;
    Ok(Cow::Owned(plain))
}

impl Feature {
    pub fn new<'a>(geometry: Geometry, text: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        Self {
            geometry,
            properties: text
                .into_iter()
                .map(|(key, value)| (key.to_owned(), Value::String(value.to_owned())))
                .collect(),
        }
    }

    /// A text property, or an empty string.
    pub fn text(&self, key: &str) -> &str {
        match self.properties.get(key) {
            Some(Value::String(text)) => text,
            _ => "",
        }
    }

    pub fn number(&self, key: &str) -> Option<f64> {
        match *self.properties.get(key)? {
            Value::Float(value) => Some(f64::from(value)),
            Value::Double(value) => Some(value),
            Value::Int(value) | Value::SInt(value) => Some(value as f64),
            Value::UInt(value) => Some(value as f64),
            Value::Bool(value) => Some(f64::from(u8::from(value))),
            Value::String(_) | Value::Null => None,
        }
    }

    /// Whether a property is set to `1` or `true`.
    pub fn flag(&self, key: &str) -> bool {
        self.number(key) == Some(1.0)
    }
}

fn convert(geometry: geo::Geometry<f32>, scale: f32) -> Option<Geometry> {
    use geo::Geometry as G;
    let line = |line: geo::LineString<f32>| -> Vec<Point> {
        line.0.iter().map(|c| [c.x * scale, c.y * scale]).collect()
    };
    let rings = |polygon: geo::Polygon<f32>| {
        let (outer, inner) = polygon.into_inner();
        std::iter::once(outer).chain(inner)
    };
    Some(match geometry {
        G::Point(point) => Geometry::Points(vec![[point.x() * scale, point.y() * scale]]),
        G::MultiPoint(points) => Geometry::Points(
            points
                .iter()
                .map(|point| [point.x() * scale, point.y() * scale])
                .collect(),
        ),
        G::LineString(string) => Geometry::Lines(vec![line(string)]),
        G::MultiLineString(strings) => Geometry::Lines(strings.0.into_iter().map(line).collect()),
        G::Polygon(polygon) => Geometry::Rings(rings(polygon).map(line).collect()),
        G::MultiPolygon(polygons) => {
            Geometry::Rings(polygons.0.into_iter().flat_map(rings).map(line).collect())
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::GzEncoder};
    use std::io::Write;

    /// A layer `road` with one line from (0, 0) to (2048, 4096) and `class = "path"`.
    const TILE: &[u8] = &[
        0x1a, 0x2f, 0x78, 0x02, 0x0a, 0x04, b'r', b'o', b'a', b'd', 0x12, 0x10, 0x12, 0x02, 0x00,
        0x00, 0x18, 0x02, 0x22, 0x08, 0x09, 0x00, 0x00, 0x0a, 0x80, 0x20, 0x80, 0x40, 0x1a, 0x05,
        b'c', b'l', b'a', b's', b's', 0x22, 0x06, 0x0a, 0x04, b'p', b'a', b't', b'h', 0x28, 0x80,
        0x20,
    ];

    fn tile() -> Vec<u8> {
        // The second byte is the length of the layer that follows.
        let mut tile = TILE.to_vec();
        tile[1] = (TILE.len() - 2) as u8;
        tile
    }

    fn check(tile: &VectorTile) {
        let [feature] = tile.layer("road") else {
            panic!("expected one road: {tile:?}");
        };
        assert_eq!(feature.text("class"), "path");
        assert_eq!(
            feature.geometry,
            Geometry::Lines(vec![vec![[0.0, 0.0], [0.5, 1.0]]])
        );
    }

    #[test]
    fn decodes_plain_and_compressed_tiles() {
        check(&VectorTile::decode(&tile()).unwrap());

        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(&tile()).unwrap();
        check(&VectorTile::decode(&encoder.finish().unwrap()).unwrap());
    }

    #[test]
    fn an_empty_tile_has_no_layers() {
        assert!(VectorTile::decode(&[]).unwrap().layers.is_empty());
    }

    #[test]
    fn damaged_tiles_are_errors() {
        assert!(VectorTile::decode(&[0x1f, 0x8b, 1, 2, 3]).is_err());
        assert!(VectorTile::decode(&[0xff; 40]).is_err());
    }
}
