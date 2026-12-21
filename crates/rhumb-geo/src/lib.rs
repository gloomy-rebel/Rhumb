//! Projections, camera and tile maths.
//!
//! Positions on the map are stored as [`World`] coordinates: Web Mercator scaled so the
//! whole world is the unit square, with `x` growing east and `y` growing south.

mod camera;
mod flight;
mod motion;
mod plus_code;
mod position;
mod projection;
mod tile;
mod units;

pub use camera::{Camera, MAX_ZOOM, Viewport};
pub use motion::Motion;
pub use plus_code::{parse_plus_code, plus_code};
pub use position::parse_position;
pub use projection::{FIELD_OF_VIEW, MAX_PITCH, Projection, globe_amount};
pub use tile::{TileId, UnwrappedTile};
pub use units::{ScaleBar, Units, scale_bar};

use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

/// The latitude at which Web Mercator becomes square.
pub const MAX_LATITUDE: f64 = 85.051_128_779_806_6;

/// Length of the equator in metres, for the WGS 84 sphere used by Web Mercator.
pub const EQUATOR_METRES: f64 = 40_075_016.685_578_5;

/// A geographic position in degrees.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LonLat {
    pub lon: f64,
    pub lat: f64,
}

impl LonLat {
    pub const fn new(lon: f64, lat: f64) -> Self {
        Self { lon, lat }
    }

    pub fn to_world(self) -> World {
        let lat = self.lat.clamp(-MAX_LATITUDE, MAX_LATITUDE).to_radians();
        World {
            x: self.lon / 360.0 + 0.5,
            y: 0.5 - (PI / 4.0 + lat / 2.0).tan().ln() / (2.0 * PI),
        }
    }
}

/// A position in unit Web Mercator.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct World {
    pub x: f64,
    pub y: f64,
}

impl World {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    pub fn to_lon_lat(self) -> LonLat {
        LonLat {
            lon: (self.x - 0.5) * 360.0,
            lat: (2.0 * ((0.5 - self.y) * 2.0 * PI).exp().atan() - PI / 2.0).to_degrees(),
        }
    }
}

/// Projects a path. Where it crosses the edge of the map, it goes on into the next copy of
/// the world instead of jumping back.
pub fn project_path(path: &[LonLat]) -> Vec<World> {
    let mut turns = 0.0;
    let mut before: Option<f64> = None;
    path.iter()
        .map(|position| {
            let World { x, y } = position.to_world();
            if let Some(before) = before {
                turns -= (x - before).round();
            }
            before = Some(x);
            World::new(x + turns, y)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn origin_is_the_centre_of_the_world() {
        let world = LonLat::new(0.0, 0.0).to_world();
        assert!((world.x - 0.5).abs() < 1e-12 && (world.y - 0.5).abs() < 1e-12);
    }

    #[test]
    fn paths_continue_over_the_edge() {
        let path = [179.0, -179.0, -178.0, 179.5].map(|lon| LonLat::new(lon, 0.0));
        let path = project_path(&path);
        assert!(
            path.windows(2)
                .all(|pair| (pair[1].x - pair[0].x).abs() < 0.02)
        );
    }

    #[test]
    fn north_is_up() {
        assert!(LonLat::new(0.0, 60.0).to_world().y < 0.5);
    }

    proptest! {
        #[test]
        fn projection_round_trips(lon in -180.0..180.0, lat in -85.0..85.0) {
            let back = LonLat::new(lon, lat).to_world().to_lon_lat();
            prop_assert!((back.lon - lon).abs() < 1e-9);
            prop_assert!((back.lat - lat).abs() < 1e-9);
        }
    }
}
