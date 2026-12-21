//! Routes drawn over the map.
//!
//! The visible part of a route is built anew for every frame, in pixels on the screen. That
//! keeps long routes exact at every zoom level, and only a few points are visible at once.

use crate::theme::Theme;
use bytemuck::{Pod, Zeroable};
use glam::{DVec2, Vec2};
use rhumb_geo::{Projection, World};
use std::f32::consts::TAU;
use std::sync::Arc;

/// Points closer than this on the screen are skipped, in pixels.
const DETAIL: f64 = 1.5;
/// How far from a route a click still counts, in pixels.
const REACH: f32 = 9.0;
const WIDTH: f32 = 5.5;
const CASING: f32 = 1.5;

/// A way to get somewhere, or a part of it.
#[derive(Debug, Clone)]
pub struct RouteLine {
    /// May leave the unit square where the route crosses the edge of the map.
    pub path: Arc<[World]>,
    pub look: Look,
}

/// How a route is drawn. Later kinds are drawn above earlier ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Look {
    /// A route that was not chosen.
    Other,
    /// A part on foot, drawn as dots.
    Walk,
    /// The chosen route, which stands out.
    Chosen,
    /// A ride on a line of this colour, with rings where it is boarded and left.
    Ride([u8; 3]),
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
        projection: &Projection,
        theme: &Theme,
    ) -> Vec<RouteVertex> {
        let mut order: Vec<_> = routes.iter().enumerate().collect();
        order.sort_by_key(|(_, route)| route.look);
        self.visible = order
            .iter()
            .map(|(index, route)| (*index, pieces(&route.path, projection)))
            .collect();

        // Thinner when far away, so that a route does not bury the towns along it.
        let width = WIDTH * (projection.zoom as f32 / 12.0).clamp(0.65, 1.25);
        let c = &theme.colors;
        let mut out = Vec::new();
        let bytes =
            |color: crate::theme::Color| color.with_alpha(1.0).map(|v| (v * 255.0).round() as u8);
        for ((_, route), (_, pieces)) in order.iter().zip(&self.visible) {
            let (fill, casing) = match route.look {
                Look::Other => (bytes(c.other_route), bytes(c.other_route_casing)),
                Look::Chosen | Look::Walk => (bytes(c.route), bytes(c.route_casing)),
                Look::Ride([r, g, b]) => ([r, g, b, 255], darker([r, g, b])),
            };
            if route.look == Look::Walk {
                for piece in pieces {
                    dots(&mut out, piece, width * 0.42, CASING, fill, casing);
                }
                continue;
            }
            for (color, width) in [(casing, width + 2.0 * CASING), (fill, width)] {
                for piece in pieces {
                    stroke(&mut out, piece, width / 2.0, color);
                }
            }
            if let Look::Ride(_) = route.look {
                let ends = [route.path.first(), route.path.last()];
                for end in ends.into_iter().flatten() {
                    let Some(at) = screen_point(*end, &route.path, projection) else {
                        continue;
                    };
                    let mut push = |points: [Vec2; 3]| push_triangle(&mut out, points, casing);
                    circle(&mut push, at, width * 0.95 + CASING);
                    let mut push =
                        |points: [Vec2; 3]| push_triangle(&mut out, points, bytes(c.halo));
                    circle(&mut push, at, width * 0.55);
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
fn pieces(path: &[World], projection: &Projection) -> Pieces {
    let viewport = projection.viewport;
    let Some(first) = path.first() else {
        return Vec::new();
    };
    // Use the copy of the world that is closest to the view.
    let (left, right) = path.iter().fold((first.x, first.x), |(low, high), world| {
        (low.min(world.x), high.max(world.x))
    });
    let turns = (projection.centre.x - (left + right) / 2.0).round();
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
        // The far side of the globe breaks the line.
        let Some(at) = projection.project(world) else {
            if piece.len() > 1 {
                out.push(std::mem::take(&mut piece));
            }
            piece.clear();
            before = None;
            continue;
        };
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

/// A colour for the edge of a line of `color`.
fn darker([r, g, b]: [u8; 3]) -> [u8; 4] {
    let shade = |v: u8| (f32::from(v) * 0.62).round() as u8;
    [shade(r), shade(g), shade(b), 255]
}

fn push_triangle(out: &mut Vec<RouteVertex>, points: [Vec2; 3], color: [u8; 4]) {
    out.extend(points.map(|at| RouteVertex {
        at: at.into(),
        color,
    }));
}

/// Where a point of `path` is on the screen, using the same copy of the world as its pieces.
fn screen_point(point: World, path: &[World], projection: &Projection) -> Option<Vec2> {
    let (left, right) = path.iter().fold((point.x, point.x), |(low, high), world| {
        (low.min(world.x), high.max(world.x))
    });
    let turns = (projection.centre.x - (left + right) / 2.0).round();
    let world = World::new(point.x + turns, point.y);
    projection.project(world).map(|at| at.as_vec2())
}

/// Gaps between dots, in radii.
const DOT_SPACING: f32 = 3.2;

/// Adds evenly spaced dots along a line.
fn dots(
    out: &mut Vec<RouteVertex>,
    line: &[Vec2],
    radius: f32,
    edge: f32,
    fill: [u8; 4],
    casing: [u8; 4],
) {
    let spacing = radius * DOT_SPACING;
    let mut centres = Vec::new();
    // Distance until the next dot.
    let mut next = 0.0;
    for pair in line.windows(2) {
        let [from, to] = [pair[0], pair[1]];
        let length = from.distance(to);
        while next <= length {
            centres.push(from.lerp(to, next / length.max(f32::EPSILON)));
            next += spacing;
        }
        next -= length;
    }
    for (color, radius) in [(casing, radius + edge), (fill, radius)] {
        let mut push = |points: [Vec2; 3]| push_triangle(out, points, color);
        for at in &centres {
            circle(&mut push, *at, radius);
        }
    }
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
    use rhumb_geo::{Camera, LonLat, Viewport, project_path};

    const VIEW: Viewport = Viewport {
        width: 800.0,
        height: 600.0,
    };

    fn route(points: &[(f64, f64)], chosen: bool) -> RouteLine {
        let points: Vec<_> = points.iter().map(|(x, y)| LonLat::new(*x, *y)).collect();
        RouteLine {
            path: project_path(&points).into(),
            look: if chosen { Look::Chosen } else { Look::Other },
        }
    }

    #[test]
    fn walks_are_dotted_evenly() {
        let mut out = Vec::new();
        let line = [Vec2::ZERO, Vec2::new(10.0, 0.0), Vec2::new(10.0, 21.0)];
        dots(&mut out, &line, 1.0, 0.5, [0; 4], [0; 4]);
        // Every 3.2 pixels along 31 pixels: 10 dots, each drawn twice as 14 triangles.
        assert_eq!(out.len(), 10 * 2 * 14 * 3);
    }

    #[test]
    fn rides_are_drawn_above_walks_and_other_routes() {
        let mut looks = [Look::Ride([1, 2, 3]), Look::Other, Look::Chosen, Look::Walk];
        looks.sort();
        assert_eq!(looks[0], Look::Other);
        assert_eq!(looks[1], Look::Walk);
        assert!(matches!(looks[3], Look::Ride(_)));
    }

    #[test]
    fn the_route_under_the_pointer_is_found() {
        let camera = Camera::new(LonLat::new(10.0, 50.0), 8.0);
        let routes = [
            route(&[(9.0, 50.0), (11.0, 50.0)], true),
            route(&[(9.0, 50.0), (10.0, 50.3), (11.0, 50.0)], false),
        ];
        let mut painter = RoutePainter::default();
        let drawn = painter.draw(&routes, &camera.projection(VIEW), &Theme::daylight());
        assert!(!drawn.is_empty() && drawn.len().is_multiple_of(3));
        assert_eq!(painter.hit(Vec2::new(400.0, 302.0)), Some(0));
        let detour = LonLat::new(10.0, 50.3).to_world();
        let detour = camera.world_to_screen(detour, VIEW).unwrap().as_vec2();
        assert_eq!(painter.hit(detour), Some(1));
        assert_eq!(painter.hit(Vec2::new(400.0, 500.0)), None);
    }

    #[test]
    fn only_the_visible_part_is_built() {
        let points: Vec<_> = (0..20_000).map(|i| (f64::from(i) * 0.001, 50.0)).collect();
        let long = route(&points, true);
        let camera = Camera::new(LonLat::new(10.0, 50.0), 14.0);
        let pieces = pieces(&long.path, &camera.projection(VIEW));
        assert_eq!(pieces.len(), 1);
        assert!(pieces[0].len() < 100, "{}", pieces[0].len());
        let far = Camera::new(LonLat::new(10.0, 10.0), 14.0);
        assert!(super::pieces(&long.path, &far.projection(VIEW)).is_empty());
    }

    #[test]
    fn routes_over_the_edge_of_the_map_are_visible_from_both_sides() {
        let route = route(&[(179.0, 0.0), (-179.0, 0.0)], true);
        for lon in [179.9, -179.9] {
            let camera = Camera::new(LonLat::new(lon, 0.0), 6.0);
            assert_eq!(pieces(&route.path, &camera.projection(VIEW)).len(), 1);
        }
    }
}
