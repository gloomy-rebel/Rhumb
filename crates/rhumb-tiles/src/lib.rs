//! Fetches vector tiles, keeps them on disk and decodes them.

mod cache;
mod decode;
mod loader;
mod offline;
mod source;
mod wire;

pub use cache::{Cache, Cached};
pub use decode::{Feature, Geometry, Layer, Point, VectorTile};
pub use loader::{Loaded, TileLoader};
pub use offline::{Area, AreaState, Areas, Name, NameSet, names_in};
pub use source::{Download, Kept, Outcome};
pub use source::{Source, SourceConfig};

/// Why a tile could not be provided.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("network request failed: {0}")]
    Network(#[from] reqwest::Error),
    #[error("the map service sent an unexpected description: {0}")]
    Description(#[from] serde_json::Error),
    #[error("the map service lists no tiles")]
    NoTiles,
    #[error("tile cache: {0}")]
    Cache(#[from] rusqlite::Error),
    #[error("unreadable tile: {0}")]
    Decode(String),
    #[error("these areas were downloaded by a newer version of Rhumb")]
    TooNew,
    #[error("there is nowhere to keep downloaded areas")]
    NoAreas,
    #[error("file access failed: {0}")]
    Io(#[from] std::io::Error),
}
