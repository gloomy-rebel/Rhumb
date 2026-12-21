//! Where the computer is, shown as a dot on the map.

use crate::app::{App, Message};
use iced::widget::{container, space};
use iced::{Border, Color, Element, Fill, Padding, Shadow, Vector};
use rhumb_location::{Fix, Locator, Status};

/// How close to a found position the map flies.
const ZOOM: f64 = 16.0;
/// The dot that marks the position, in pixels.
const DOT: f32 = 16.0;
/// The blue of the position dot, the same in all styles.
const BLUE: Color = Color::from_rgb(0.04, 0.48, 1.0);

/// Set while Rhumb shows where the computer is.
pub struct Location {
    locator: Locator,
    pub status: Status,
    /// Whether the map has been to the first position yet.
    arrived: bool,
}

impl Location {
    pub fn fix(&self) -> Option<Fix> {
        match self.status {
            Status::Found(fix) => Some(fix),
            _ => None,
        }
    }
}

impl App {
    /// Starts showing the position, goes back to it, or stops when the map is already there.
    pub fn locate(&mut self) {
        let Some(location) = &mut self.location else {
            self.location = Some(Location {
                locator: Locator::start(),
                status: Status::Waiting,
                arrived: false,
            });
            self.located();
            return;
        };
        let fix = location.fix();
        let failed = matches!(
            location.status,
            Status::Denied | Status::Off | Status::Unavailable
        );
        match fix {
            Some(fix) if !self.is_centred_on(fix) => {
                self.motion.fly_to(
                    &self.camera,
                    fix.position.to_world(),
                    self.camera.zoom.max(ZOOM),
                    self.viewport,
                );
            }
            _ if failed || fix.is_some() => self.location = None,
            _ => {}
        }
    }

    /// Reads the latest answer of the system, and flies to the first position found.
    pub fn located(&mut self) {
        let Some(location) = &mut self.location else {
            return;
        };
        location.status = location.locator.status();
        if let (Some(fix), false) = (location.fix(), location.arrived) {
            location.arrived = true;
            let zoom = self.camera.zoom.max(ZOOM);
            self.motion
                .fly_to(&self.camera, fix.position.to_world(), zoom, self.viewport);
        }
    }

    /// Whether the system is still to answer.
    pub fn is_locating(&self) -> bool {
        self.location.is_some()
    }

    fn is_centred_on(&self, fix: Fix) -> bool {
        let at = self
            .camera
            .world_to_screen(fix.position.to_world(), self.viewport);
        at.is_some_and(|at| at.distance(self.viewport.centre()) < 20.0)
    }

    /// The dot, and around it how far off it may be.
    pub fn location_marker(&self) -> Option<Element<'_, Message>> {
        let fix = self.location.as_ref()?.fix()?;
        let world = fix.position.to_world();
        let centre = self.camera.world_to_screen(world, self.viewport)?;
        let radius = (fix.accuracy / self.camera.metres_per_pixel(self.viewport))
            .min(self.viewport.width.max(self.viewport.height)) as f32;
        let (x, y) = (centre.x as f32, centre.y as f32);
        let circle = |size: f32, style: container::Style| {
            container(space().width(size).height(size)).style(move |_| style)
        };
        let mut layers = iced::widget::stack![];
        if radius > DOT {
            let halo = container::Style::default()
                .background(Color { a: 0.14, ..BLUE })
                .border(
                    Border::default()
                        .rounded(radius)
                        .width(1)
                        .color(Color { a: 0.35, ..BLUE }),
                );
            layers = layers.push(
                container(circle(radius * 2.0, halo))
                    .padding(Padding::default().left(x - radius).top(y - radius)),
            );
        }
        let dot = container::Style {
            shadow: Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, 0.3),
                offset: Vector::new(0.0, 1.0),
                blur_radius: 4.0,
            },
            ..container::Style::default()
                .background(BLUE)
                .border(Border::default().rounded(DOT).width(3).color(Color::WHITE))
        };
        let half = DOT / 2.0;
        layers = layers.push(
            container(circle(DOT, dot)).padding(Padding::default().left(x - half).top(y - half)),
        );
        Some(layers.width(Fill).height(Fill).into())
    }

    /// Says why the position can't be shown.
    pub fn location_problem(&self) -> Option<&'static str> {
        match self.location.as_ref()?.status {
            Status::Denied => Some(tr!("location-denied")),
            Status::Off => Some(tr!("location-off")),
            Status::Unavailable => Some(tr!("location-unavailable")),
            Status::Waiting | Status::Found(_) => None,
        }
    }
}
