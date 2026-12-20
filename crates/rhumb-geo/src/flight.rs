//! A camera path that zooms out and back in on its way to a distant place.

use crate::{Camera, Viewport, World};
use glam::DVec2;

/// How strongly the path curves upwards.
const CURVE: f64 = 1.42;
/// Path lengths covered per second.
const SPEED: f64 = 2.2;

/// Follows "Smooth and efficient zooming and panning" by van Wijk and Nuij.
#[derive(Debug, Clone)]
pub(crate) struct Flight {
    from: World,
    from_zoom: f64,
    to: World,
    to_zoom: f64,
    /// The shortest way to the destination, which may cross the 180th meridian.
    way: DVec2,
    distance: f64,
    /// Width of the view at the start, in world units.
    width: f64,
    start: f64,
    length: f64,
    duration: f64,
    elapsed: f64,
}

impl Flight {
    pub fn new(camera: &Camera, to: World, zoom: f64, viewport: Viewport) -> Self {
        let from = camera.centre;
        let across = (to.x - from.x + 0.5).rem_euclid(1.0) - 0.5;
        let way = DVec2::new(across, to.y - from.y);
        let distance = way.length();
        let width = viewport.width.max(viewport.height) / camera.world_size();
        let final_width = width * (camera.zoom - zoom).exp2();

        let curve = CURVE * CURVE;
        let (start, length) = if distance / width < 1e-3 {
            (0.0, (final_width / width).ln() / CURVE)
        } else {
            let change = final_width.powi(2) - width.powi(2);
            let angle = |width: f64, sign: f64| {
                let b =
                    (change + sign * (curve * distance).powi(2)) / (2.0 * width * curve * distance);
                (-b).asinh()
            };
            let start = angle(width, 1.0);
            let end = angle(final_width, -1.0);
            (start, (end - start) / CURVE)
        };
        Self {
            from,
            from_zoom: camera.zoom,
            to,
            to_zoom: zoom,
            way,
            distance,
            width,
            start,
            length,
            duration: (length.abs() / SPEED).clamp(0.35, 2.4),
            elapsed: 0.0,
        }
    }

    /// Moves the camera and returns whether it has arrived.
    pub fn step(&mut self, camera: &mut Camera, seconds: f64) -> bool {
        self.elapsed += seconds;
        let time = self.elapsed / self.duration;
        if time >= 1.0 {
            camera.centre = self.to;
            camera.zoom = self.to_zoom;
            return true;
        }
        let eased = time * time * (3.0 - 2.0 * time);
        let along = eased * self.length;
        if self.distance / self.width < 1e-3 {
            let way = self.way * eased;
            camera.centre = World::new(self.from.x + way.x, self.from.y + way.y);
            camera.zoom = self.from_zoom + (self.to_zoom - self.from_zoom) * eased;
            return false;
        }
        let angle = self.start + CURVE * along;
        let scale = self.start.cosh() / angle.cosh();
        let moved =
            self.width / (CURVE * CURVE) * (self.start.cosh() * angle.tanh() - self.start.sinh());
        let way = self.way * (moved / self.distance);
        camera.centre = World::new(self.from.x + way.x, self.from.y + way.y);
        camera.zoom = self.from_zoom - scale.log2();
        false
    }
}
