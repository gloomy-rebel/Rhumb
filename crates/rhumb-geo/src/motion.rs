use crate::{Camera, MAX_ZOOM, Viewport, World, camera::normalise_angle, flight::Flight};
use glam::DVec2;

/// How quickly a zoom or turn settles, per second.
const EASING: f64 = 13.0;
/// How quickly a thrown map slows down, per second.
const FRICTION: f64 = 5.0;
/// Below this speed, in pixels per second, a thrown map stops.
const REST_SPEED: f64 = 8.0;

/// Smooth camera movement: eased zoom and turns, and inertia after a drag.
#[derive(Debug, Clone, Default)]
pub struct Motion {
    zoom: Option<(f64, DVec2)>,
    bearing: Option<f64>,
    pitch: Option<f64>,
    velocity: DVec2,
    flight: Option<Flight>,
    /// When set, every change happens at once.
    pub reduced: bool,
}

impl Motion {
    /// Creates a camera at rest. With `reduced` set, later changes happen at once.
    pub fn new(reduced: bool) -> Self {
        Self {
            reduced,
            ..Self::default()
        }
    }

    pub fn is_active(&self) -> bool {
        self.zoom.is_some()
            || self.bearing.is_some()
            || self.pitch.is_some()
            || self.velocity != DVec2::ZERO
            || self.flight.is_some()
    }

    pub fn stop(&mut self) {
        *self = Self::new(self.reduced);
    }

    /// Zooms by `delta` levels around a point on the screen. Repeated calls add up.
    pub fn zoom_by(&mut self, camera: &Camera, delta: f64, anchor: DVec2) {
        let from = self.zoom.map_or(camera.zoom, |(target, _)| target);
        self.zoom = Some(((from + delta).clamp(0.0, MAX_ZOOM), anchor));
        self.velocity = DVec2::ZERO;
        self.flight = None;
    }

    /// Travels to another place and zoom level.
    pub fn fly_to(&mut self, camera: &Camera, centre: World, zoom: f64, viewport: Viewport) {
        self.stop();
        self.flight = Some(Flight::new(camera, centre, zoom.min(MAX_ZOOM), viewport));
    }

    pub fn turn_to(&mut self, bearing: f64) {
        self.bearing = Some(normalise_angle(bearing));
    }

    /// Tilts to `pitch` radians from looking straight down.
    pub fn tilt_to(&mut self, pitch: f64) {
        self.pitch = Some(pitch.clamp(0.0, crate::MAX_PITCH));
    }

    /// The tilt the camera is heading for.
    pub fn target_pitch(&self, camera: &Camera) -> f64 {
        self.pitch.unwrap_or(camera.pitch)
    }

    /// Lets go of the map while it moves at `velocity` pixels per second.
    pub fn throw(&mut self, velocity: DVec2) {
        if !self.reduced && velocity.length() > 60.0 {
            self.velocity = velocity.clamp_length_max(4000.0);
            self.flight = None;
        }
    }

    /// Advances the camera by `seconds`.
    pub fn step(&mut self, camera: &mut Camera, viewport: Viewport, seconds: f64) {
        let blend = if self.reduced {
            1.0
        } else {
            1.0 - (-EASING * seconds).exp()
        };

        if let Some(flight) = &mut self.flight {
            let seconds = if self.reduced { f64::INFINITY } else { seconds };
            if flight.step(camera, seconds) {
                self.flight = None;
            }
        }

        if let Some((target, anchor)) = self.zoom {
            let remaining = target - camera.zoom;
            let before = camera.zoom;
            let arrived = remaining.abs() < 0.002;
            let next = if arrived {
                target
            } else {
                before + remaining * blend
            };
            camera.zoom_around(next, anchor, viewport);
            // The camera also refuses to move past its own limits.
            if arrived || camera.zoom == before {
                self.zoom = None;
            }
        }

        if let Some(target) = self.bearing {
            let remaining = normalise_angle(target - camera.bearing);
            let arrived = remaining.abs() < 0.001;
            let next = if arrived {
                target
            } else {
                camera.bearing + remaining * blend
            };
            camera.rotate_around(next, viewport.centre(), viewport);
            if arrived {
                self.bearing = None;
            }
        }

        if let Some(target) = self.pitch {
            let remaining = target - camera.pitch;
            let arrived = remaining.abs() < 0.001;
            camera.pitch = if arrived {
                target
            } else {
                camera.pitch + remaining * blend
            };
            if arrived {
                self.pitch = None;
            }
        }

        if self.velocity != DVec2::ZERO {
            let decay = (-FRICTION * seconds).exp();
            camera.pan(self.velocity * (1.0 - decay) / FRICTION, viewport);
            self.velocity *= decay;
            if self.velocity.length() < REST_SPEED {
                self.velocity = DVec2::ZERO;
            }
        }

        camera.constrain(viewport);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LonLat;

    const VIEW: Viewport = Viewport {
        width: 800.0,
        height: 600.0,
    };

    fn settle(motion: &mut Motion, camera: &mut Camera) {
        for _ in 0..600 {
            motion.step(camera, VIEW, 1.0 / 60.0);
        }
        assert!(!motion.is_active());
    }

    #[test]
    fn zoom_steps_add_up_and_settle() {
        let mut camera = Camera::new(LonLat::new(0.0, 0.0), 5.0);
        let mut motion = Motion::default();
        motion.zoom_by(&camera, 1.0, VIEW.centre());
        motion.zoom_by(&camera, 1.0, VIEW.centre());
        settle(&mut motion, &mut camera);
        assert!((camera.zoom - 7.0).abs() < 1e-9);
    }

    #[test]
    fn zooming_past_the_limit_settles() {
        let mut camera = Camera::new(LonLat::new(0.0, 0.0), 1.0);
        let mut motion = Motion::default();
        motion.zoom_by(&camera, -9.0, VIEW.centre());
        settle(&mut motion, &mut camera);
    }

    #[test]
    fn a_turn_takes_the_short_way() {
        let mut camera = Camera::new(LonLat::new(0.0, 0.0), 5.0);
        camera.bearing = 3.0;
        let mut motion = Motion::default();
        motion.turn_to(-3.0);
        motion.step(&mut camera, VIEW, 1.0 / 60.0);
        assert!(camera.bearing > 3.0 || camera.bearing < -3.0);
        settle(&mut motion, &mut camera);
    }

    #[test]
    fn a_thrown_map_glides_to_a_stop() {
        let mut camera = Camera::new(LonLat::new(0.0, 0.0), 5.0);
        let start = camera.centre.x;
        let mut motion = Motion::default();
        motion.throw(DVec2::new(900.0, 0.0));
        settle(&mut motion, &mut camera);
        assert!(camera.centre.x < start);
    }

    #[test]
    fn a_flight_rises_and_lands_at_its_destination() {
        let mut camera = Camera::new(LonLat::new(13.4, 52.5), 14.0);
        let tokyo = LonLat::new(139.7, 35.7).to_world();
        let mut motion = Motion::default();
        motion.fly_to(&camera, tokyo, 12.0, VIEW);
        let mut lowest = camera.zoom;
        let mut last = camera;
        while motion.is_active() {
            motion.step(&mut camera, VIEW, 1.0 / 60.0);
            lowest = lowest.min(camera.zoom);
            assert!((camera.zoom - last.zoom).abs() < 0.7, "{last:?} {camera:?}");
            last = camera;
        }
        assert!(lowest < 5.0);
        assert!((camera.zoom - 12.0).abs() < 1e-9 && (camera.centre.x - tokyo.x).abs() < 1e-9);
    }

    #[test]
    fn a_flight_crosses_the_date_line() {
        let mut camera = Camera::new(LonLat::new(179.0, 0.0), 6.0);
        let mut motion = Motion::default();
        motion.fly_to(&camera, LonLat::new(-179.0, 0.0).to_world(), 6.0, VIEW);
        while motion.is_active() {
            motion.step(&mut camera, VIEW, 1.0 / 60.0);
            assert!(camera.centre.to_lon_lat().lon.abs() > 178.0);
        }
    }

    #[test]
    fn reduced_motion_jumps() {
        let mut camera = Camera::new(LonLat::new(0.0, 0.0), 5.0);
        let mut motion = Motion::new(true);
        motion.zoom_by(&camera, 2.0, VIEW.centre());
        motion.step(&mut camera, VIEW, 1.0 / 60.0);
        assert!((camera.zoom - 7.0).abs() < 1e-9);
    }
}
