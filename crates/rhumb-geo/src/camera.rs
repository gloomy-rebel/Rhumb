use crate::{EQUATOR_METRES, LonLat, TileId, UnwrappedTile, World};
use glam::DVec2;

/// The closest zoom level the camera can reach.
pub const MAX_ZOOM: f64 = 20.0;

/// Edge length in logical pixels of a tile at its own zoom level.
const TILE_SIZE: f64 = 512.0;

/// Size of the map view in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    pub width: f64,
    pub height: f64,
}

impl Viewport {
    pub fn new(width: f64, height: f64) -> Self {
        Self {
            width: width.max(1.0),
            height: height.max(1.0),
        }
    }

    pub fn centre(self) -> DVec2 {
        DVec2::new(self.width, self.height) / 2.0
    }
}

/// The point of view from which the map is seen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub centre: World,
    pub zoom: f64,
    /// Compass direction at the top of the screen, in radians clockwise from north.
    pub bearing: f64,
}

impl Camera {
    pub fn new(centre: LonLat, zoom: f64) -> Self {
        Self {
            centre: centre.to_world(),
            zoom,
            bearing: 0.0,
        }
    }

    /// Logical pixels spanned by the whole world.
    pub fn world_size(&self) -> f64 {
        TILE_SIZE * self.zoom.exp2()
    }

    /// Screen pixels from the centre of the view to `world`, with `y` pointing down.
    pub fn offset_of(&self, world: World) -> DVec2 {
        let delta = DVec2::new(world.x - self.centre.x, world.y - self.centre.y);
        DVec2::from_angle(-self.bearing).rotate(delta * self.world_size())
    }

    pub fn world_to_screen(&self, world: World, viewport: Viewport) -> DVec2 {
        self.offset_of(world) + viewport.centre()
    }

    pub fn screen_to_world(&self, point: DVec2, viewport: Viewport) -> World {
        let delta =
            DVec2::from_angle(self.bearing).rotate(point - viewport.centre()) / self.world_size();
        World::new(self.centre.x + delta.x, self.centre.y + delta.y)
    }

    /// Moves the map with a drag of `delta` screen pixels.
    pub fn pan(&mut self, delta: DVec2) {
        let delta = DVec2::from_angle(self.bearing).rotate(delta) / self.world_size();
        self.centre.x -= delta.x;
        self.centre.y -= delta.y;
    }

    /// The zoom level at which an area just fits into `width` by `height` pixels.
    pub fn zoom_to_fit(corner: World, opposite: World, width: f64, height: f64) -> f64 {
        let fit = |size: f64, room: f64| (room.max(1.0) / size.abs().max(1e-9) / TILE_SIZE).log2();
        let across = fit(opposite.x - corner.x, width);
        let down = fit(opposite.y - corner.y, height);
        across.min(down).clamp(0.0, MAX_ZOOM)
    }

    /// The centre that shows `world` at a point on the screen when zoomed to `zoom`.
    pub fn centre_for(&self, world: World, zoom: f64, at: DVec2, viewport: Viewport) -> World {
        let mut camera = Self {
            centre: world,
            zoom,
            ..*self
        };
        camera.pan(at - viewport.centre());
        camera.centre
    }

    /// Changes the zoom level, keeping the place under `anchor` where it is.
    pub fn zoom_around(&mut self, zoom: f64, anchor: DVec2, viewport: Viewport) {
        self.change_around(anchor, viewport, |camera| {
            camera.zoom = zoom.clamp(min_zoom(viewport), MAX_ZOOM);
        });
    }

    /// Changes the bearing, keeping the place under `anchor` where it is.
    pub fn rotate_around(&mut self, bearing: f64, anchor: DVec2, viewport: Viewport) {
        self.change_around(anchor, viewport, |camera| {
            camera.bearing = normalise_angle(bearing);
        });
    }

    fn change_around(&mut self, anchor: DVec2, viewport: Viewport, change: impl FnOnce(&mut Self)) {
        let fixed = self.screen_to_world(anchor, viewport);
        change(self);
        let moved = self.screen_to_world(anchor, viewport);
        self.centre.x += fixed.x - moved.x;
        self.centre.y += fixed.y - moved.y;
    }

    /// Keeps the view inside the world and the centre in its main copy.
    pub fn constrain(&mut self, viewport: Viewport) {
        self.zoom = self.zoom.clamp(min_zoom(viewport), MAX_ZOOM);
        self.centre.x = self.centre.x.rem_euclid(1.0);
        let (sin, cos) = self.bearing.sin_cos();
        let half =
            (viewport.width * sin.abs() + viewport.height * cos.abs()) / 2.0 / self.world_size();
        self.centre.y = if half >= 0.5 {
            0.5
        } else {
            self.centre.y.clamp(half, 1.0 - half)
        };
    }

    /// Ground distance covered by one logical pixel at the centre of the view.
    pub fn metres_per_pixel(&self) -> f64 {
        let lat = self.centre.to_lon_lat().lat.to_radians();
        EQUATOR_METRES * lat.cos() / self.world_size()
    }

    /// Tiles needed to cover the view, nearest to the centre first.
    pub fn visible_tiles(&self, viewport: Viewport, max_tile_zoom: u8) -> Vec<UnwrappedTile> {
        // Switching a little early keeps tiles from being stretched past 1.5 times their size.
        let z = (self.zoom + 0.4)
            .floor()
            .clamp(0.0, f64::from(max_tile_zoom)) as u8;
        let count = f64::from(1u32 << z);
        let corners = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)].map(|(x, y)| {
            self.screen_to_world(
                DVec2::new(x * viewport.width, y * viewport.height),
                viewport,
            )
        });
        let range = |values: [f64; 4]| {
            let min = values.iter().copied().fold(f64::INFINITY, f64::min);
            let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            ((min * count).floor() as i64, (max * count).floor() as i64)
        };
        let (x0, x1) = range(corners.map(|c| c.x));
        let (y0, y1) = range(corners.map(|c| c.y));
        let n = 1i64 << z;

        let half_tile = self.world_size() / count / 2.0;
        let (sin, cos) = self.bearing.sin_cos();
        let reach = half_tile * (sin.abs() + cos.abs());
        let half_view = viewport.centre();

        let mut tiles = Vec::new();
        for y in y0.max(0)..=y1.min(n - 1) {
            for x in x0..=x1 {
                let centre = World::new((x as f64 + 0.5) / count, (y as f64 + 0.5) / count);
                let offset = self.offset_of(centre).abs();
                if offset.x > half_view.x + reach || offset.y > half_view.y + reach {
                    continue;
                }
                let tile = UnwrappedTile {
                    id: TileId::new(z, x.rem_euclid(n) as u32, y as u32),
                    wrap: x.div_euclid(n) as i32,
                };
                tiles.push((offset.length_squared(), tile));
            }
        }
        tiles.sort_by(|a, b| a.0.total_cmp(&b.0));
        tiles.into_iter().map(|(_, tile)| tile).collect()
    }
}

/// The zoom level at which the world just fills the height of the view.
fn min_zoom(viewport: Viewport) -> f64 {
    (viewport.height / TILE_SIZE).log2().max(0.0)
}

/// Brings an angle into `-π..=π`.
pub(crate) fn normalise_angle(angle: f64) -> f64 {
    use std::f64::consts::PI;
    (angle + PI).rem_euclid(2.0 * PI) - PI
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const VIEW: Viewport = Viewport {
        width: 1200.0,
        height: 800.0,
    };

    fn camera(zoom: f64, bearing: f64) -> Camera {
        Camera {
            bearing,
            ..Camera::new(LonLat::new(13.4, 52.5), zoom)
        }
    }

    #[test]
    fn turning_east_up_puts_east_at_the_top() {
        let camera = camera(10.0, std::f64::consts::FRAC_PI_2);
        let east = World::new(camera.centre.x + 1e-4, camera.centre.y);
        let offset = camera.offset_of(east);
        assert!(offset.y < 0.0 && offset.x.abs() < 1e-6);
    }

    #[test]
    fn constrain_wraps_longitude_and_limits_latitude() {
        let mut camera = camera(3.0, 0.0);
        camera.centre = World::new(1.25, -0.3);
        camera.constrain(VIEW);
        assert!((camera.centre.x - 0.25).abs() < 1e-12);
        assert!((camera.centre.y - 400.0 / camera.world_size()).abs() < 1e-12);
    }

    #[test]
    fn world_repeats_when_zoomed_out() {
        let mut camera = camera(0.0, 0.0);
        camera.constrain(Viewport::new(2400.0, 600.0));
        let tiles = camera.visible_tiles(Viewport::new(2400.0, 600.0), 14);
        let wraps: std::collections::HashSet<_> = tiles.iter().map(|t| t.wrap).collect();
        assert!(wraps.len() >= 3, "{wraps:?}");
    }

    proptest! {
        #[test]
        fn screen_round_trips(x in 0.0..1200.0, y in 0.0..800.0, zoom in 2.0..20.0, bearing in -3.0..3.0) {
            let camera = camera(zoom, bearing);
            let point = DVec2::new(x, y);
            let back = camera.world_to_screen(camera.screen_to_world(point, VIEW), VIEW);
            prop_assert!((back - point).length() < 1e-4);
        }

        #[test]
        fn zooming_keeps_the_anchor(x in 0.0..1200.0, y in 0.0..800.0, from in 2.0..19.0, to in 2.0..19.0) {
            let mut camera = camera(from, 0.4);
            let anchor = DVec2::new(x, y);
            let place = camera.screen_to_world(anchor, VIEW);
            camera.zoom_around(to, anchor, VIEW);
            prop_assert!((camera.world_to_screen(place, VIEW) - anchor).length() < 1e-3);
        }

        #[test]
        fn every_pixel_is_covered(x in 0.0..1200.0, y in 0.0..800.0, zoom in 2.0..20.0, bearing in -3.0..3.0) {
            let camera = camera(zoom, bearing);
            let world = camera.screen_to_world(DVec2::new(x, y), VIEW);
            prop_assume!((0.0..1.0).contains(&world.y));
            let covered = camera.visible_tiles(VIEW, 14).into_iter().any(|tile| {
                let (origin, size) = (tile.origin(), tile.size());
                (origin.x..=origin.x + size).contains(&world.x)
                    && (origin.y..=origin.y + size).contains(&world.y)
            });
            prop_assert!(covered);
        }
    }
}
