//! The widget that shows the map and turns pointer input into movement.

use iced::advanced::mouse::{Click, click};
use iced::keyboard::{self, Modifiers};
use iced::widget::shader::{self, Action, Viewport};
use iced::{Event, Point, Rectangle, Size, Vector, mouse, window};
use rhumb_render::{Area, Frame, GlassPanel, Renderer};
use rhumb_ui::GlassLayer;
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Only movement this recent decides how fast the map is thrown.
const THROW_WINDOW: Duration = Duration::from_millis(80);
/// A pointer that moved less than this, in pixels, was only meant to click.
const CLICK_RANGE: f32 = 4.0;

/// What the user did to the map. Positions are relative to the map.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Input {
    Resized(Size),
    Grabbed,
    Dragged(Vector),
    /// Let go while moving, in pixels per second.
    Thrown(Vector),
    /// Dragged with the other button: across turns the map, up and down tilts it.
    Swivelled(Vector),
    Clicked(Point),
    /// Clicked with the other button.
    PinDropped(Point),
    /// Zoom levels and the point that stays in place.
    Zoomed(f32, Point),
}

/// The map as a widget.
pub struct MapView {
    pub frame: Option<Arc<Frame>>,
    pub glass: GlassLayer,
}

#[derive(Debug, Default)]
pub struct State {
    size: Size,
    modifiers: Modifiers,
    drag: Option<Drag>,
    last_click: Option<Click>,
}

#[derive(Debug)]
struct Drag {
    turning: bool,
    start: Point,
    /// Whether the pointer has left the spot where it went down.
    moved: bool,
    last: Point,
    recent: VecDeque<(Instant, Point)>,
}

impl Drag {
    fn velocity(&self, now: Instant) -> Vector {
        let recent = || {
            self.recent
                .iter()
                .filter(|(time, _)| now.duration_since(*time) < THROW_WINDOW)
        };
        match (recent().next(), recent().next_back()) {
            (Some((start, from)), Some((end, to))) if end > start => {
                (*to - *from) * (1.0 / end.duration_since(*start).as_secs_f32().max(0.008))
            }
            _ => Vector::ZERO,
        }
    }
}

impl shader::Program<Input> for MapView {
    type State = State;
    type Primitive = MapPrimitive;

    fn update(
        &self,
        state: &mut State,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<Input>> {
        if state.size != bounds.size() {
            state.size = bounds.size();
            return Some(Action::publish(Input::Resized(state.size)));
        }
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                state.modifiers = *modifiers;
                None
            }
            Event::Window(window::Event::Unfocused) => {
                state.drag = None;
                None
            }
            Event::Mouse(event) => self.pointer(state, event, bounds, cursor),
            _ => None,
        }
    }

    fn draw(&self, _: &State, _: mouse::Cursor, _: Rectangle) -> MapPrimitive {
        self.glass.clear();
        MapPrimitive {
            frame: self.frame.clone(),
            glass: self.glass.clone(),
        }
    }

    fn mouse_interaction(
        &self,
        state: &State,
        _: Rectangle,
        _: mouse::Cursor,
    ) -> mouse::Interaction {
        if state.drag.is_some() {
            mouse::Interaction::Grabbing
        } else {
            mouse::Interaction::Idle
        }
    }
}

impl MapView {
    fn pointer(
        &self,
        state: &mut State,
        event: &mouse::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<Input>> {
        let now = Instant::now();
        match *event {
            mouse::Event::ButtonPressed(button @ (mouse::Button::Left | mouse::Button::Right)) => {
                let position = cursor.position_in(bounds)?;
                let turning = button == mouse::Button::Right || state.modifiers.command();
                let click = Click::new(position, button, state.last_click);
                state.last_click = Some(click);
                if click.kind() == click::Kind::Double && !turning {
                    return Some(Action::publish(Input::Zoomed(1.0, position)).and_capture());
                }
                state.drag = Some(Drag {
                    turning,
                    start: position,
                    moved: false,
                    last: position,
                    recent: VecDeque::from([(now, position)]),
                });
                Some(Action::publish(Input::Grabbed).and_capture())
            }
            mouse::Event::CursorMoved { position } => {
                let drag = state.drag.as_mut()?;
                let position = position - Vector::new(bounds.x, bounds.y);
                if !drag.moved && position.distance(drag.start) < CLICK_RANGE {
                    return None;
                }
                drag.moved = true;
                let delta = position - drag.last;
                let input = if drag.turning {
                    Input::Swivelled(delta)
                } else {
                    Input::Dragged(delta)
                };
                drag.last = position;
                drag.recent.push_back((now, position));
                if drag.recent.len() > 32 {
                    drag.recent.pop_front();
                }
                Some(Action::publish(input).and_capture())
            }
            mouse::Event::ButtonReleased(mouse::Button::Left | mouse::Button::Right) => {
                let drag = state.drag.take()?;
                if !drag.moved {
                    let input = if drag.turning {
                        Input::PinDropped(drag.start)
                    } else {
                        Input::Clicked(drag.start)
                    };
                    return Some(Action::publish(input).and_capture());
                }
                let velocity = if drag.turning {
                    Vector::ZERO
                } else {
                    drag.velocity(now)
                };
                Some(Action::publish(Input::Thrown(velocity)).and_capture())
            }
            mouse::Event::WheelScrolled { delta } => {
                let position = cursor.position_in(bounds)?;
                let levels = match delta {
                    mouse::ScrollDelta::Lines { y, .. } => y * 0.35,
                    mouse::ScrollDelta::Pixels { y, .. } => y / 140.0,
                };
                let input = Input::Zoomed(levels.clamp(-1.5, 1.5), position);
                Some(Action::publish(input).and_capture())
            }
            _ => None,
        }
    }
}

/// One drawing of the map.
#[derive(Debug)]
pub struct MapPrimitive {
    frame: Option<Arc<Frame>>,
    glass: GlassLayer,
}

/// Keeps the map renderer alive between frames.
#[derive(Debug)]
pub struct MapPipeline {
    renderer: Renderer,
    position: (f32, f32),
}

impl shader::Pipeline for MapPipeline {
    fn new(
        device: &iced::wgpu::Device,
        queue: &iced::wgpu::Queue,
        format: iced::wgpu::TextureFormat,
    ) -> Self {
        Self {
            renderer: Renderer::new(device, queue, format),
            position: (0.0, 0.0),
        }
    }
}

impl shader::Primitive for MapPrimitive {
    type Pipeline = MapPipeline;

    fn prepare(
        &self,
        pipeline: &mut MapPipeline,
        device: &iced::wgpu::Device,
        queue: &iced::wgpu::Queue,
        bounds: &Rectangle,
        viewport: &Viewport,
    ) {
        let Some(frame) = &self.frame else {
            return;
        };
        let scale = viewport.scale_factor();
        let panels: Vec<_> = self
            .glass
            .panes()
            .into_iter()
            .map(|pane| GlassPanel {
                x: pane.bounds.x - bounds.x,
                y: pane.bounds.y - bounds.y,
                width: pane.bounds.width,
                height: pane.bounds.height,
                radius: pane.radius,
            })
            .collect();
        let area = Area {
            width: bounds.width,
            height: bounds.height,
            scale,
        };
        pipeline.position = (bounds.x * scale, bounds.y * scale);
        pipeline
            .renderer
            .prepare(device, queue, frame, area, &panels);
    }

    fn render(
        &self,
        pipeline: &MapPipeline,
        encoder: &mut iced::wgpu::CommandEncoder,
        target: &iced::wgpu::TextureView,
        clip: &Rectangle<u32>,
    ) {
        if self.frame.is_some() {
            pipeline.renderer.render(
                encoder,
                target,
                pipeline.position,
                (clip.x, clip.y, clip.width, clip.height),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Presses a button, moves the pointer and lets go. Returns the last input.
    fn press(button: mouse::Button, to: Point) -> Option<Input> {
        let view = MapView {
            frame: None,
            glass: GlassLayer::default(),
        };
        let mut state = State::default();
        let bounds = Rectangle::with_size(Size::new(400.0, 300.0));
        let from = Point::new(100.0, 100.0);
        let events = [
            (mouse::Event::ButtonPressed(button), from),
            (mouse::Event::CursorMoved { position: to }, to),
            (mouse::Event::ButtonReleased(button), to),
        ];
        let mut last = None;
        for (event, at) in events {
            let cursor = mouse::Cursor::Available(at);
            last = view.pointer(&mut state, &event, bounds, cursor);
        }
        last.and_then(|action| action.into_inner().0)
    }

    #[test]
    fn clicks_differ_from_drags() {
        use mouse::Button::{Left, Right};
        let (near, far) = (Point::new(102.0, 101.0), Point::new(150.0, 100.0));
        assert!(matches!(press(Left, near), Some(Input::Clicked(_))));
        assert!(matches!(press(Right, near), Some(Input::PinDropped(_))));
        assert!(matches!(press(Left, far), Some(Input::Thrown(_))));
        assert!(matches!(press(Right, far), Some(Input::Thrown(_))));
    }

    #[test]
    fn dragging_with_the_other_button_turns_and_tilts() {
        let view = MapView {
            frame: None,
            glass: GlassLayer::default(),
        };
        let mut state = State::default();
        let bounds = Rectangle::with_size(Size::new(400.0, 300.0));
        let (from, to) = (Point::new(100.0, 100.0), Point::new(150.0, 80.0));
        let mut send = |event, at| {
            let cursor = mouse::Cursor::Available(at);
            view.pointer(&mut state, &event, bounds, cursor)
                .and_then(|action| action.into_inner().0)
        };
        send(mouse::Event::ButtonPressed(mouse::Button::Right), from);
        let moved = send(mouse::Event::CursorMoved { position: to }, to);
        assert!(
            matches!(moved, Some(Input::Swivelled(delta)) if delta == Vector::new(50.0, -20.0))
        );
    }

    #[test]
    fn only_recent_movement_throws_the_map() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let drag = Drag {
            turning: false,
            start: Point::ORIGIN,
            moved: true,
            last: Point::ORIGIN,
            recent: VecDeque::from([
                (at(0), Point::ORIGIN),
                (at(100), Point::new(50.0, 0.0)),
                (at(150), Point::new(100.0, 0.0)),
            ]),
        };
        assert!((drag.velocity(at(160)).x - 1000.0).abs() < 1.0);
        assert_eq!(drag.velocity(at(400)), Vector::ZERO);
    }
}
