//! Routes drawn over the map.
//!
//! The visible part of a route is built anew for every frame, in pixels on the screen. That
//! keeps long routes exact at every zoom level, and only a few points are visible at once.

use crate::theme::Theme;
use bytemuck::{Pod, Zeroable};
use glam::{DVec2, Vec2};
use rhumb_geo::{Camera, Viewport, World};
use std::f32::consts::TAU;
use std::sync::Arc;

/// Points closer than this on the screen are skipped, in pixels.
const DETAIL: f64 = 1.5;
/// How far from a route a click still counts, in pixels.
const REACH: f32 = 9.0;
const WIDTH: f32 = 5.5;
const CASING: f32 = 1.5;

/// A way to get somewhere.
#[derive(Debug, Clone)]
pub struct RouteLine {
    /// May leave the unit square where the route crosses the edge of the map.
    pub path: Arc<[World]>,
    /// The chosen route is drawn above the others and stands out.
    pub chosen: bool,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub(crate) struct RouteVertex {
    at: [f32; 2],
    color: [u8; 4],
}

/// The visible pieces of a route on the screen.
type Pieces = Vec<Vec<Vec2>>;

/// Builds the triangles for all routes, and remembers where they are for clicks.
#[derive(Debug, Default)]
pub(crate) struct RoutePainter {
    visible: Vec<(usize, Pieces)>,
}

impl RoutePainter {
    pub fn draw(
        &mut self,
        routes: &[RouteLine],
        camera: &Camera,
        viewport: Viewport,
        theme: &Theme,
    ) -> Vec<RouteVertex> {
        let mut order: Vec<_> = routes.iter().enumerate().collect();
        order.sort_by_key(|(_, route)| route.chosen);
        self.visible = order
            .iter()
            .map(|(index, route)| (*index, pieces(&route.path, camera, viewport)))
            .collect();

        // Thinner when far away, so that a route does not bury the towns along it.
        let width = WIDTH * (camera.zoom as f32 / 12.0).clamp(0.65, 1.25);
        let c = &theme.colors;
        let mut out = Vec::new();
        for ((_, route), (_, pieces)) in order.iter().zip(&self.visible) {
            let (fill, casing) = if route.chosen {
                (c.route, c.route_casing)
            } else {
                (c.other_route, c.other_route_casing)
            };
            for (color, width) in [(casing, width + 2.0 * CASING), (fill, width)] {
                let color = color.with_alpha(1.0).map(|v| (v * 255.0).round() as u8);
                for piece in pieces {
                    stroke(&mut out, piece, width / 2.0, color);
                }
            }
        }
        out
    }

    /// The route at a point on the screen.
    pub fn hit(&self, at: Vec2) -> Option<usize> {
        let near = |pieces: &Pieces| {
            pieces.iter().any(|piece| {
                piece
                    .windows(2)
                    .any(|pair| distance(at, pair[0], pair[1]) < REACH)
            })
        };
        let topmost_first = self.visible.iter().rev();
        topmost_first
            .filter(|(_, pieces)| near(pieces))
            .map(|(index, _)| *index)
            .next()
    }
}

fn distance(at: Vec2, from: Vec2, to: Vec2) -> f32 {
    let along = to - from;
    let length = along.length_squared().max(f32::EPSILON);
    let share = ((at - from).dot(along) / length).clamp(0.0, 1.0);
    at.distance(from + along * share)
}

/// Projects a path and leaves out what cannot be seen.
fn pieces(path: &[World], camera: &Camera, viewport: Viewport) -> Pieces {
    let Some(first) = path.first() else {
        return Vec::new();
    };
    // Use the copy of the world that is closest to the view.
    let (left, right) = path.iter().fold((first.x, first.x), |(low, high), world| {
        (low.min(world.x), high.max(world.x))
    });
    let turns = (camera.centre.x - (left + right) / 2.0).round();
    let margin = 20.0;
    let hidden = |a: DVec2, b: DVec2| {
        let (low, high) = (a.min(b), a.max(b));
        high.x < -margin
            || high.y < -margin
            || low.x > viewport.width + margin
            || low.y > viewport.height + margin
    };

    let mut out = Vec::new();
    let mut piece: Vec<Vec2> = Vec::new();
    let mut before: Option<DVec2> = None;
    for (index, world) in path.iter().enumerate() {
        let world = World::new(world.x + turns, world.y);
        let at = camera.world_to_screen(world, viewport);
        let Some(from) = before else {
            before = Some(at);
            continue;
        };
        let is_last = index + 1 == path.len();
        if from.distance(at) < DETAIL && !is_last {
            continue;
        }
        before = Some(at);
        if hidden(from, at) {
            if !piece.is_empty() {
                out.push(std::mem::take(&mut piece));
            }
            continue;
        }
        if piece.is_empty() {
            piece.push(from.as_vec2());
        }
        if from != at {
            piece.push(at.as_vec2());
        }
    }
    if piece.len() > 1 {
        out.push(piece);
    }
    out
}

/// Adds a line with round corners and ends.
fn stroke(out: &mut Vec<RouteVertex>, line: &[Vec2], radius: f32, color: [u8; 4]) {
    let mut push = |points: [Vec2; 3]| {
        out.extend(points.map(|at| RouteVertex {
            at: at.into(),
            color,
        }));
    };
    let mut before: Option<Vec2> = None;
    for pair in line.windows(2) {
        let [from, to] = [pair[0], pair[1]];
        let Some(along) = (to - from).try_normalize() else {
            continue;
        };
        let side = along.perp() * radius;
        push([from + side, from - side, to + side]);
        push([to + side, from - side, to - side]);
        // Gentle bends leave no visible gap.
        if before.is_none_or(|before| before.dot(along) < 0.995) {
            circle(&mut push, from, radius);
        }
        before = Some(along);
    }
    if let Some(end) = line.last() {
        circle(&mut push, *end, radius);
    }
}

fn circle(push: &mut impl FnMut([Vec2; 3]), at: Vec2, radius: f32) {
    const SIDES: u8 = 14;
    let corner =
        |side: u8| at + Vec2::from_angle(TAU * f32::from(side) / f32::from(SIDES)) * radius;
    for side in 0..SIDES {
        push([at, corner(side), corner(side + 1)]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rhumb_geo::{LonLat, project_path};

    const VIEW: Viewport = Viewport {
        width: 800.0,
        height: 600.0,
    };

    fn route(points: &[(f64, f64)], chosen: bool) -> RouteLine {
        let points: Vec<_> = points.iter().map(|(x, y)| LonLat::new(*x, *y)).collect();
        RouteLine {
            path: project_path(&points).into(),
            chosen,
        }
    }

    #[test]
    fn the_route_under_the_pointer_is_found() {
        let camera = Camera::new(LonLat::new(10.0, 50.0), 8.0);
        let routes = [
            route(&[(9.0, 50.0), (11.0, 50.0)], true),
            route(&[(9.0, 50.0), (10.0, 50.3), (11.0, 50.0)], false),
        ];
        let mut painter = RoutePainter::default();
        let drawn = painter.draw(&routes, &camera, VIEW, &Theme::daylight());
        assert!(!drawn.is_empty() && drawn.len().is_multiple_of(3));
        assert_eq!(painter.hit(Vec2::new(400.0, 302.0)), Some(0));
        let detour = LonLat::new(10.0, 50.3).to_world();
        let detour = camera.world_to_screen(detour, VIEW).as_vec2();
        assert_eq!(painter.hit(detour), Some(1));
        assert_eq!(painter.hit(Vec2::new(400.0, 500.0)), None);
    }

    #[test]
    fn only_the_visible_part_is_built() {
        let points: Vec<_> = (0..20_000).map(|i| (f64::from(i) * 0.001, 50.0)).collect();
        let long = route(&points, true);
        let camera = Camera::new(LonLat::new(10.0, 50.0), 14.0);
        let pieces = pieces(&long.path, &camera, VIEW);
        assert_eq!(pieces.len(), 1);
        assert!(pieces[0].len() < 100, "{}", pieces[0].len());
        let far = Camera::new(LonLat::new(10.0, 10.0), 14.0);
        assert!(super::pieces(&long.path, &far, VIEW).is_empty());
    }

    #[test]
    fn routes_over_the_edge_of_the_map_are_visible_from_both_sides() {
        let route = route(&[(179.0, 0.0), (-179.0, 0.0)], true);
        for lon in [179.9, -179.9] {
            let camera = Camera::new(LonLat::new(lon, 0.0), 6.0);
            assert_eq!(pieces(&route.path, &camera, VIEW).len(), 1);
        }
    }
}
