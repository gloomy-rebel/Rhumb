//! Draws the map with the GPU.
//!
//! [`Map`] holds everything that can be worked out without a GPU and produces a [`Frame`].
//! [`Renderer`] uploads and draws frames.

mod atlas;
mod gpu;
mod hillshade;
mod label;
mod map;
mod mesh;
mod placement;
mod route;
mod style;
mod text;
mod theme;

pub use gpu::{Area, GlassPanel, Renderer};
pub use hillshade::shade_terrarium;
pub use map::{Frame, Ground, Hit, ImageTile, Map, MapPlace, Pin, TileData};
pub use route::{Look, RouteLine};
pub use theme::{Color, Colors, Theme};
