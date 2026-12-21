use crate::Error;
use crate::wire::{Message, Wire, zigzag};
use flate2::read::GzDecoder;
use std::borrow::Cow;
use std::io::Read;
use std::sync::Arc;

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
    /// Pairs of positions in the table's keys and values.
    tags: Vec<[u32; 2]>,
    table: Arc<Table>,
}

/// The property names and values of a layer. Its features share them, because tiles repeat
/// the same few values and carry every name in dozens of languages.
#[derive(Debug, Default, Clone)]
struct Table {
    keys: Vec<Box<str>>,
    values: Vec<Value>,
}

#[derive(Debug, Clone)]
enum Value {
    Text(Box<str>),
    Number(f64),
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
        let data = unpack(data)?;
        let mut tile = Message(&data);
        let mut layers = Vec::new();
        while let Some(field) = tile.field()? {
            if let (3, Wire::Bytes(layer)) = field {
                layers.push(decode_layer(layer)?);
            }
        }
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
        let (keys, values): (Vec<_>, Vec<_>) = text
            .into_iter()
            .map(|(key, value)| (key.into(), Value::Text(value.into())))
            .unzip();
        Self {
            geometry,
            tags: (0..keys.len() as u32).map(|at| [at, at]).collect(),
            table: Arc::new(Table { keys, values }),
        }
    }

    /// Adds a number property.
    pub fn with_number(mut self, key: &str, number: f64) -> Self {
        let table = Arc::make_mut(&mut self.table);
        table.keys.push(key.into());
        table.values.push(Value::Number(number));
        let at = table.keys.len() as u32 - 1;
        self.tags.push([at, table.values.len() as u32 - 1]);
        self
    }

    fn value(&self, key: &str) -> Option<&Value> {
        let [_, value] = self.tags.iter().find(|[name, _]| {
            let name = self.table.keys.get(*name as usize);
            name.is_some_and(|name| **name == *key)
        })?;
        self.table.values.get(*value as usize)
    }

    /// A text property, or an empty string.
    pub fn text(&self, key: &str) -> &str {
        match self.value(key) {
            Some(Value::Text(text)) => text,
            _ => "",
        }
    }

    pub fn number(&self, key: &str) -> Option<f64> {
        match *self.value(key)? {
            Value::Number(number) => Some(number),
            Value::Text(_) => None,
        }
    }

    /// Whether a property is set to `1` or `true`.
    pub fn flag(&self, key: &str) -> bool {
        self.number(key) == Some(1.0)
    }
}

fn text(bytes: &[u8]) -> Box<str> {
    String::from_utf8_lossy(bytes).into()
}

fn decode_layer(data: &[u8]) -> Result<Layer, Error> {
    let mut name = String::new();
    let mut extent = 4096;
    let mut table = Table::default();
    let mut features = Vec::new();
    let mut layer = Message(data);
    while let Some(field) = layer.field()? {
        match field {
            (1, Wire::Bytes(bytes)) => name = text(bytes).into(),
            (2, Wire::Bytes(feature)) => features.push(feature),
            (3, Wire::Bytes(key)) => table.keys.push(text(key)),
            (4, Wire::Bytes(value)) => table.values.push(decode_value(value)?),
            (5, Wire::Varint(value)) => extent = value.max(1),
            _ => {}
        }
    }
    // Features come first, but need the table and the extent.
    let table = Arc::new(table);
    let scale = 1.0 / extent as f32;
    let features = features
        .into_iter()
        .filter_map(|feature| decode_feature(feature, scale, &table).transpose())
        .collect::<Result<_, _>>()?;
    Ok(Layer { name, features })
}

fn decode_value(data: &[u8]) -> Result<Value, Error> {
    let mut value = Value::Text("".into());
    let mut message = Message(data);
    while let Some(field) = message.field()? {
        value = match field {
            (1, Wire::Bytes(bytes)) => Value::Text(text(bytes)),
            (2, Wire::Fixed32(bytes)) => Value::Number(f32::from_le_bytes(bytes).into()),
            (3, Wire::Fixed64(bytes)) => Value::Number(f64::from_le_bytes(bytes)),
            (4, Wire::Varint(number)) => Value::Number(number as i64 as f64),
            (5 | 7, Wire::Varint(number)) => Value::Number(number as f64),
            (6, Wire::Varint(number)) => Value::Number(zigzag(number) as f64),
            _ => value,
        };
    }
    Ok(value)
}

/// Returns `None` for features of an unknown type or without a shape.
fn decode_feature(data: &[u8], scale: f32, table: &Arc<Table>) -> Result<Option<Feature>, Error> {
    let mut tags = Vec::new();
    let mut kind = 0;
    let mut shape: &[u8] = &[];
    let mut message = Message(data);
    while let Some(field) = message.field()? {
        match field {
            (2, Wire::Bytes(pairs)) => {
                let mut pairs = Message(pairs);
                while let (Some(key), Some(value)) = (pairs.varint()?, pairs.varint()?) {
                    tags.push([key, value].map(|at| u32::try_from(at).unwrap_or(u32::MAX)));
                }
            }
            (3, Wire::Varint(value)) => kind = value,
            (4, Wire::Bytes(commands)) => shape = commands,
            _ => {}
        }
    }
    let mut parts = decode_shape(shape, scale)?;
    let geometry = match kind {
        1 => Geometry::Points(parts.concat()),
        2 => {
            parts.retain(|line| line.len() >= 2);
            Geometry::Lines(parts)
        }
        3 => Geometry::Rings(parts),
        _ => return Ok(None),
    };
    let empty = match &geometry {
        Geometry::Points(points) => points.is_empty(),
        Geometry::Lines(parts) | Geometry::Rings(parts) => parts.is_empty(),
    };
    Ok((!empty).then(|| Feature {
        geometry,
        tags,
        table: Arc::clone(table),
    }))
}

/// Follows the drawing commands of a feature. Every "move" starts a new part, and closed
/// parts end where they began.
fn decode_shape(commands: &[u8], scale: f32) -> Result<Vec<Vec<Point>>, Error> {
    const MOVE: u64 = 1;
    const LINE: u64 = 2;
    const CLOSE: u64 = 7;

    let mut commands = Message(commands);
    let mut parts: Vec<Vec<Point>> = Vec::new();
    let (mut x, mut y) = (0_i64, 0_i64);
    while let Some(command) = commands.varint()? {
        match command & 7 {
            action @ (MOVE | LINE) => {
                for _ in 0..command >> 3 {
                    x = x.wrapping_add(commands.signed()?);
                    y = y.wrapping_add(commands.signed()?);
                    let point = [x as f32 * scale, y as f32 * scale];
                    match parts.last_mut() {
                        Some(part) if action == LINE => part.push(point),
                        _ => parts.push(vec![point]),
                    }
                }
            }
            CLOSE => {
                if let Some(part) = parts.last_mut() {
                    part.extend(part.first().copied());
                }
            }
            _ => return Err(Error::Decode("unknown drawing command".to_owned())),
        }
    }
    Ok(parts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        /// A damaged tile is refused or read in part, but never stops the app.
        #[test]
        fn any_bytes_can_be_decoded(data in proptest::collection::vec(any::<u8>(), 0..400)) {
            let _ = VectorTile::decode(&data);
            let _ = decode_layer(&data);
            let _ = decode_feature(&data, 1.0, &Arc::default());
            let _ = decode_shape(&data, 1.0);
        }
    }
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
    fn follows_drawing_commands() {
        // A square with a hole: move, three lines, close, and the same again.
        let square = |start: u8| [0x09, start, start, 0x1a, 4, 0, 0, 4, 3, 0, 0x0f];
        let rings = decode_shape(&[square(0), square(2)].concat(), 1.0).unwrap();
        assert_eq!(
            rings[0],
            [[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0], [0.0, 0.0]]
        );
        // Positions carry on from the last point that was drawn.
        assert_eq!(rings[1][0], [1.0, 3.0]);
        assert_eq!(rings.len(), 2);

        // Two points in a single move.
        let points = decode_shape(&[0x11, 2, 2, 2, 2], 0.5).unwrap().concat();
        assert_eq!(points, [[0.5, 0.5], [1.0, 1.0]]);

        // More points promised than there are.
        assert!(decode_shape(&[0xfa, 0xff, 0xff, 0x7f, 0, 0], 1.0).is_err());
    }

    #[test]
    fn reads_every_type_of_number() {
        let number = |data: &[u8]| match decode_value(data).unwrap() {
            Value::Number(number) => number,
            Value::Text(text) => panic!("{text} is not a number"),
        };
        assert_eq!(number(&[0x15, 0, 0, 0xc0, 0x3f]), 1.5);
        assert_eq!(number(&[0x19, 0, 0, 0, 0, 0, 0, 0xf8, 0x3f]), 1.5);
        let minus_one = [0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01];
        assert_eq!(number(&[&[0x20], &minus_one[..]].concat()), -1.0);
        assert_eq!(number(&[0x28, 7]), 7.0);
        assert_eq!(number(&[0x30, 3]), -2.0);
        assert_eq!(number(&[0x38, 1]), 1.0);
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
