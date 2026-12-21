use crate::projection::{MAX_PITCH, Projection, globe_amount};
use crate::{LonLat, UnwrappedTile, World};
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
    /// Tilt in radians, from 0 when looking straight down up to [`MAX_PITCH`].
    pub pitch: f64,
}

impl Camera {
    pub fn new(centre: LonLat, zoom: f64) -> Self {
        Self {
            centre: centre.to_world(),
            zoom,
            bearing: 0.0,
            pitch: 0.0,
        }
    }

    /// Logical pixels spanned by the whole world.
    pub fn world_size(&self) -> f64 {
        TILE_SIZE * self.zoom.exp2()
    }

    /// How this camera places the world on a screen of the given size.
    pub fn projection(&self, viewport: Viewport) -> Projection {
        Projection::new(self, viewport)
    }

    /// Where a place appears on the screen, unless it is on the far side of the globe.
    pub fn world_to_screen(&self, world: World, viewport: Viewport) -> Option<DVec2> {
        self.projection(viewport).project(world)
    }

    /// The place seen at a point of the screen, unless the point shows space.
    pub fn screen_to_world(&self, point: DVec2, viewport: Viewport) -> Option<World> {
        self.projection(viewport).unproject(point)
    }

    /// Moves the map with a drag of `delta` screen pixels: the place in the middle of the
    /// screen ends up `delta` away from it.
    pub fn pan(&mut self, delta: DVec2, viewport: Viewport) {
        let centre = viewport.centre();
        let place = self.centre;
        match self.screen_to_world(centre - delta, viewport) {
            Some(world) => self.centre = world,
            None => {
                let delta = DVec2::from_angle(self.bearing).rotate(delta) / self.world_size();
                self.centre.x -= delta.x;
                self.centre.y -= delta.y;
                return;
            }
        }
        // A tilted or round view needs a few corrections.
        self.settle(place, centre + delta, viewport);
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
        camera.pan(at - viewport.centre(), viewport);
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
        if let Some(fixed) = fixed {
            self.settle(fixed, anchor, viewport);
        }
    }

    /// Moves the centre until `place` appears at `at`. Picking the place again and moving by
    /// the difference converges quickly, even where the view is tilted or round.
    fn settle(&mut self, place: World, at: DVec2, viewport: Viewport) {
        for _ in 0..4 {
            let Some(moved) = self.screen_to_world(at, viewport) else {
                return;
            };
            let (dx, dy) = (place.x - moved.x, place.y - moved.y);
            self.centre.x += dx;
            self.centre.y += dy;
            if dx.hypot(dy) * self.world_size() < 1e-4 {
                return;
            }
        }
    }

    /// Keeps the view inside the world and the centre in its main copy.
    pub fn constrain(&mut self, viewport: Viewport) {
        self.zoom = self.zoom.clamp(min_zoom(viewport), MAX_ZOOM);
        self.pitch = self.pitch.clamp(0.0, MAX_PITCH);
        self.centre.x = self.centre.x.rem_euclid(1.0);
        if globe_amount(self.zoom) > 0.0 {
            // The globe can be turned to any latitude the map has.
            self.centre.y = self.centre.y.clamp(0.0, 1.0);
            return;
        }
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
    pub fn metres_per_pixel(&self, viewport: Viewport) -> f64 {
        self.projection(viewport).metres_per_pixel()
    }

    /// Tiles needed to cover the view, nearest to the centre first.
    pub fn visible_tiles(&self, viewport: Viewport, max_tile_zoom: u8) -> Vec<UnwrappedTile> {
        self.projection(viewport).visible_tiles(max_tile_zoom)
    }
}

/// The zoom level at which the globe fills a little more than half of the view.
fn min_zoom(viewport: Viewport) -> f64 {
    (0.6 * viewport.height * std::f64::consts::PI / TILE_SIZE)
        .log2()
        .max(0.0)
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
        let at = camera.world_to_screen(east, VIEW).unwrap() - VIEW.centre();
        assert!(at.y < 0.0 && at.x.abs() < 1e-6);
    }

    #[test]
    fn constrain_wraps_longitude_and_limits_latitude() {
        let mut camera = camera(8.0, 0.0);
        camera.centre = World::new(1.25, -0.3);
        camera.constrain(VIEW);
        assert!((camera.centre.x - 0.25).abs() < 1e-12);
        assert!((camera.centre.y - 400.0 / camera.world_size()).abs() < 1e-12);
    }

    #[test]
    fn dragging_moves_the_map_with_the_pointer() {
        for pitch in [0.0, 0.8] {
            let mut camera = Camera {
                pitch,
                ..camera(12.0, 0.3)
            };
            let place = camera.centre;
            camera.pan(DVec2::new(40.0, -25.0), VIEW);
            let at = camera.world_to_screen(place, VIEW).unwrap();
            assert!((at - VIEW.centre() - DVec2::new(40.0, -25.0)).length() < 1e-3);
        }
    }

    proptest! {
        #[test]
        fn zooming_keeps_the_anchor(
            x in 0.0..1200.0, y in 0.0..800.0, from in 6.0..19.0, to in 6.0..19.0,
            pitch in 0.0..MAX_PITCH,
        ) {
            let mut camera = Camera { pitch, ..camera(from, 0.4) };
            let anchor = DVec2::new(x, y);
            let place = camera.screen_to_world(anchor, VIEW).unwrap();
            camera.zoom_around(to, anchor, VIEW);
            let back = camera.world_to_screen(place, VIEW).unwrap();
            prop_assert!((back - anchor).length() < 1e-2, "{back} {anchor}");
        }
    }
}
