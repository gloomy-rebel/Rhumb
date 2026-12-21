//! Turns tile geometry into triangles.

use crate::style::{Kind, Level, Road};
use bytemuck::{Pod, Zeroable};
use lyon::math::point;
use lyon::path::Path;
use lyon::tessellation::{
    BuffersBuilder, FillOptions, FillRule, FillTessellator, FillVertex, VertexBuffers,
};
use rhumb_tiles::{Feature, Geometry, Point, VectorTile};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};

/// Vertex positions are stored as integers, with this many steps across a tile.
pub(crate) const UNITS: f32 = 8192.0;

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub(crate) struct Vertex {
    pub position: [i16; 2],
    /// Direction in which lines grow, or zero for areas.
    pub normal: [i16; 2],
    /// Distance from the start of a line, in tile widths. For buildings, the height in
    /// metres.
    pub distance: f32,
}

/// All triangles of a tile, grouped by what they show.
#[derive(Debug, Default)]
pub struct TileMesh {
    /// Tells meshes apart once they are on the GPU.
    pub(crate) id: u64,
    pub(crate) vertices: Vec<Vertex>,
    pub(crate) indices: Vec<u32>,
    ranges: Vec<Range<u32>>,
}

/// Tiles up to this zoom level may be bent around the globe, so their triangles are kept
/// small.
const ROUND_UNTIL: u8 = 6;

impl TileMesh {
    /// Builds the triangles of a tile at zoom level `z`.
    pub fn build(tile: &VectorTile, z: u8) -> Self {
        let mut builder = Builder::new();
        builder.longest = match z {
            0..=2 => Some(UNITS / 32.0),
            3..=ROUND_UNTIL => Some(UNITS / 16.0),
            _ => None,
        };
        for layer in &tile.layers {
            for feature in &layer.features {
                builder.feature(&layer.name, feature);
            }
        }
        builder.finish()
    }

    /// Memory taken up by the triangles, in bytes.
    pub(crate) fn bytes(&self) -> usize {
        size_of_val(self.vertices.as_slice()) + size_of_val(self.indices.as_slice())
    }

    /// The indices that belong to `kind`.
    pub(crate) fn range(&self, kind: Kind) -> Range<u32> {
        self.ranges.get(kind.index()).cloned().unwrap_or(0..0)
    }
}

struct Builder {
    vertices: Vec<Vertex>,
    groups: Vec<Vec<u32>>,
    fill: FillTessellator,
    /// The longest edge allowed, in units, if triangles have to bend with the globe.
    longest: Option<f32>,
}

impl Builder {
    fn new() -> Self {
        Self {
            vertices: Vec::new(),
            groups: vec![Vec::new(); Kind::COUNT],
            fill: FillTessellator::new(),
            longest: None,
        }
    }

    fn finish(self) -> TileMesh {
        let mut indices = Vec::with_capacity(self.groups.iter().map(Vec::len).sum());
        let mut ranges = Vec::with_capacity(self.groups.len());
        for group in self.groups {
            let start = indices.len() as u32;
            indices.extend(group);
            ranges.push(start..indices.len() as u32);
        }
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        let mut vertices = self.vertices;
        vertices.shrink_to_fit();
        TileMesh {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            vertices,
            indices,
            ranges,
        }
    }

    fn feature(&mut self, layer: &str, feature: &Feature) {
        let Some(kind) = classify(layer, feature) else {
            return;
        };
        match &feature.geometry {
            Geometry::Rings(rings) if kind == Kind::Building => {
                let number = |key| feature.number(key).map_or(0.0, |v| v as f32);
                // Buildings without a height are given a typical one.
                let height = feature
                    .number("render_height")
                    .map_or(6.0, |v| v as f32)
                    .clamp(0.0, 1000.0);
                let base = number("render_min_height").clamp(0.0, height);
                self.area(kind, rings, height);
                self.walls(rings, base, height);
                for ring in rings {
                    self.line(Kind::BuildingEdge, ring, false);
                }
            }
            Geometry::Rings(rings) => self.area(kind, rings, 0.0),
            Geometry::Lines(lines) => {
                let round = !matches!(kind, Kind::Road(Level::Tunnel | Level::Bridge, _));
                for line in lines {
                    self.line(kind, line, round);
                }
            }
            Geometry::Points(_) => {}
        }
    }

    fn area(&mut self, kind: Kind, rings: &[Vec<Point>], height: f32) {
        let mut path = Path::builder();
        for ring in rings {
            let ring = match ring.as_slice() {
                [first, middle @ .., last] if first == last => &ring[..=middle.len()],
                ring => ring,
            };
            let mut points = ring.iter().map(|p| {
                let [x, y] = p.map(|v| within_reach(v) * UNITS);
                point(x, y)
            });
            let Some(first) = points.next().filter(|_| ring.len() >= 3) else {
                continue;
            };
            path.begin(first);
            for next in points {
                path.line_to(next);
            }
            path.end(true);
        }

        let mut buffers = VertexBuffers::<Vertex, u32>::new();
        let options = FillOptions::tolerance(1.0).with_fill_rule(FillRule::EvenOdd);
        let result = self.fill.tessellate_path(
            &path.build(),
            &options,
            &mut BuffersBuilder::new(&mut buffers, |vertex: FillVertex| Vertex {
                position: vertex.position().to_array().map(to_unit),
                normal: [0, 0],
                distance: height,
            }),
        );
        if let Err(error) = result {
            tracing::debug!(?kind, ?error, "skipped an area that could not be filled");
            return;
        }
        let base = self.vertices.len() as u32;
        self.vertices.extend(buffers.vertices);
        let indices = buffers.indices.into_iter().map(|index| base + index);
        match self.longest {
            Some(longest) => {
                let indices: Vec<u32> = indices.collect();
                let mut middles = HashMap::new();
                for triangle in indices.as_chunks::<3>().0 {
                    let [a, b, c] = [triangle[0], triangle[1], triangle[2]];
                    self.subdivide(kind, [a, b, c], longest, &mut middles);
                }
            }
            None => self.groups[kind.index()].extend(indices),
        }
    }

    /// Splits a triangle until no edge is longer than `longest`. Whether an edge is split
    /// depends on the edge alone, so neighbours split shared edges alike and no cracks open.
    fn subdivide(
        &mut self,
        kind: Kind,
        [a, b, c]: [u32; 3],
        longest: f32,
        middles: &mut HashMap<(u32, u32), u32>,
    ) {
        let long = |builder: &Self, from: u32, to: u32| {
            let [p, q] = [from, to].map(|i| builder.vertices[i as usize].position);
            let [dx, dy] = [0, 1].map(|axis| f32::from(p[axis]) - f32::from(q[axis]));
            dx.hypot(dy) > longest
        };
        let mut middle = |builder: &mut Self, from: u32, to: u32| {
            *middles
                .entry((from.min(to), from.max(to)))
                .or_insert_with(|| {
                    let [p, q] = [from, to].map(|i| builder.vertices[i as usize]);
                    let position = [0, 1].map(|axis| {
                        ((i32::from(p.position[axis]) + i32::from(q.position[axis])) / 2) as i16
                    });
                    builder.vertices.push(Vertex { position, ..p });
                    builder.vertices.len() as u32 - 1
                })
        };
        let split = [long(self, a, b), long(self, b, c), long(self, c, a)];
        let parts: Vec<[u32; 3]> = match split {
            [false, false, false] => {
                self.groups[kind.index()].extend([a, b, c]);
                return;
            }
            [true, true, true] => {
                let (ab, bc, ca) = (middle(self, a, b), middle(self, b, c), middle(self, c, a));
                vec![[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]
            }
            // Turn the triangle so that the split edges come first, then handle the rest.
            [true, false, false] => {
                let ab = middle(self, a, b);
                vec![[a, ab, c], [ab, b, c]]
            }
            [false, true, false] => {
                let bc = middle(self, b, c);
                vec![[b, bc, a], [bc, c, a]]
            }
            [false, false, true] => {
                let ca = middle(self, c, a);
                vec![[c, ca, b], [ca, a, b]]
            }
            [true, true, false] => {
                let (ab, bc) = (middle(self, a, b), middle(self, b, c));
                vec![[a, ab, c], [ab, bc, c], [ab, b, bc]]
            }
            [false, true, true] => {
                let (bc, ca) = (middle(self, b, c), middle(self, c, a));
                vec![[b, bc, a], [bc, ca, a], [bc, c, ca]]
            }
            [true, false, true] => {
                let (ca, ab) = (middle(self, c, a), middle(self, a, b));
                vec![[c, ca, b], [ca, ab, b], [ca, a, ab]]
            }
        };
        for part in parts {
            self.subdivide(kind, part, longest, middles);
        }
    }

    /// Adds the sides of a raised building, facing outwards.
    fn walls(&mut self, rings: &[Vec<Point>], base: f32, height: f32) {
        if height <= base {
            return;
        }
        let signed_area = |ring: &[Point]| {
            ring.windows(2)
                .map(|pair| pair[0][0] * pair[1][1] - pair[1][0] * pair[0][1])
                .sum::<f32>()
        };
        let outer = rings.first().map_or(1.0, |ring| signed_area(ring).signum());
        for ring in rings {
            let sign = signed_area(ring).signum();
            // Holes face into themselves, outer rings away from themselves.
            let flip = if sign == outer { -sign } else { sign };
            for pair in ring.windows(2) {
                let [from, to] = [pair[0], pair[1]];
                let delta = [to[0] - from[0], to[1] - from[1]];
                let length = delta[0].hypot(delta[1]);
                if length <= 0.0 {
                    continue;
                }
                let normal = [-delta[1] / length * flip, delta[0] / length * flip];
                let a = self.push(from, normal, base);
                let b = self.push(to, normal, base);
                let c = self.push(from, normal, height);
                let d = self.push(to, normal, height);
                self.groups[Kind::BuildingWall.index()].extend([a, b, c, c, b, d]);
            }
        }
    }

    /// Builds a line whose width is decided later, by moving vertices along their normals.
    fn line(&mut self, kind: Kind, line: &[Point], round_ends: bool) {
        // Vertices reach no further than this, so longer lines would only cost memory.
        let mut points: Vec<Point> = line.iter().map(|p| p.map(within_reach)).collect();
        points.dedup();
        if let Some(longest) = self.longest {
            points = densify(&points, longest / UNITS);
        }
        let mut distance = 0.0;
        let mut previous: Option<[f32; 2]> = None;
        let count = points.len();

        for (index, pair) in points.windows(2).enumerate() {
            let [from, to] = [pair[0], pair[1]];
            let delta = [to[0] - from[0], to[1] - from[1]];
            let length = delta[0].hypot(delta[1]);
            let along = [delta[0] / length, delta[1] / length];
            let side = [-along[1], along[0]];
            let opposite = side.map(|v| -v);

            match previous {
                Some(before) => self.join(kind, from, distance, before, side),
                None if round_ends => self.fan(kind, from, distance, side, opposite, 4),
                None => {}
            }

            let a = self.push(from, side, distance);
            let b = self.push(from, opposite, distance);
            distance += length;
            let c = self.push(to, side, distance);
            let d = self.push(to, opposite, distance);
            self.groups[kind.index()].extend([a, b, c, c, b, d]);

            if index + 2 == count && round_ends {
                self.fan(kind, to, distance, opposite, side, 4);
            }
            previous = Some(side);
        }
    }

    /// Fills the wedge on the outside of a bend.
    fn join(&mut self, kind: Kind, at: Point, distance: f32, before: [f32; 2], after: [f32; 2]) {
        let cross = before[0] * after[1] - before[1] * after[0];
        let dot = before[0] * after[0] + before[1] * after[1];
        if dot > 0.999 {
            return;
        }
        let steps = if dot > 0.9 { 1 } else { 3 };
        if cross > 0.0 {
            let flip = |v: [f32; 2]| v.map(|c| -c);
            self.fan(kind, at, distance, flip(before), flip(after), steps);
        } else {
            self.fan(kind, at, distance, after, before, steps);
        }
    }

    /// Adds triangles around `at`, turning clockwise on screen from one side to the other.
    fn fan(
        &mut self,
        kind: Kind,
        at: Point,
        distance: f32,
        from: [f32; 2],
        to: [f32; 2],
        steps: u32,
    ) {
        let start = from[1].atan2(from[0]);
        let sweep = (to[1].atan2(to[0]) - start).rem_euclid(std::f32::consts::TAU);
        let centre = self.push(at, [0.0, 0.0], distance);
        let mut last = self.push(at, from, distance);
        for step in 1..=steps {
            let angle = start + sweep * step as f32 / steps as f32;
            let next = self.push(at, [angle.cos(), angle.sin()], distance);
            self.groups[kind.index()].extend([centre, last, next]);
            last = next;
        }
    }

    fn push(&mut self, at: Point, normal: [f32; 2], distance: f32) -> u32 {
        let index = self.vertices.len() as u32;
        self.vertices.push(Vertex {
            position: at.map(|v| to_unit(v * UNITS)),
            normal: normal.map(|v| (v * 32767.0) as i16),
            distance,
        });
        index
    }
}

/// Adds points to a line so that no part of it is longer than `longest`.
fn densify(points: &[Point], longest: f32) -> Vec<Point> {
    let mut out = Vec::with_capacity(points.len());
    for pair in points.windows(2) {
        let [from, to] = [pair[0], pair[1]];
        let length = (to[0] - from[0]).hypot(to[1] - from[1]);
        let steps = (length / longest).ceil().max(1.0) as usize;
        for step in 0..steps {
            let t = step as f32 / steps as f32;
            out.push([
                from[0] + (to[0] - from[0]) * t,
                from[1] + (to[1] - from[1]) * t,
            ]);
        }
    }
    out.extend(points.last());
    out
}

/// Keeps a coordinate where a vertex can be, up to four tiles away.
fn within_reach(value: f32) -> f32 {
    const REACH: f32 = 32767.0 / UNITS;
    if value.is_finite() {
        value.clamp(-REACH, REACH)
    } else {
        0.0
    }
}

fn to_unit(value: f32) -> i16 {
    value.round().clamp(-32768.0, 32767.0) as i16
}

/// Decides how a feature is drawn, following the OpenMapTiles schema.
fn classify(layer: &str, feature: &Feature) -> Option<Kind> {
    let class = feature.text("class");
    let is_area = matches!(feature.geometry, Geometry::Rings(_));
    Some(match layer {
        "water" if feature.text("brunnel") != "tunnel" => Kind::Water,
        "waterway" if feature.text("brunnel") != "tunnel" => match class {
            "river" | "canal" => Kind::River,
            _ => Kind::Stream,
        },
        "landcover" => match class {
            "wood" => Kind::Wood,
            "grass" => Kind::Grass,
            "farmland" => Kind::Farmland,
            "sand" => Kind::Sand,
            "ice" => Kind::Ice,
            "wetland" => Kind::Wetland,
            _ => return None,
        },
        "landuse" => match class {
            "residential" | "suburb" | "neighbourhood" | "quarter" => Kind::Residential,
            "commercial" | "retail" => Kind::Commercial,
            "industrial" | "railway" | "garages" | "quarry" => Kind::Industrial,
            "school" | "university" | "college" | "kindergarten" | "library" => Kind::School,
            "hospital" => Kind::Hospital,
            "cemetery" => Kind::Cemetery,
            "pitch" | "playground" | "stadium" | "track" => Kind::Pitch,
            "zoo" | "theme_park" | "garden" => Kind::Grass,
            _ => return None,
        },
        "park" if is_area => Kind::Protected,
        "aeroway" => match (class, is_area) {
            ("aerodrome", _) => return None,
            (_, true) => Kind::Apron,
            ("runway", false) => Kind::Runway,
            (_, false) => Kind::Taxiway,
        },
        "building" => Kind::Building,
        "boundary" if !feature.flag("maritime") => match feature.number("admin_level") {
            Some(level) if level <= 2.0 => Kind::CountryBoundary,
            Some(level) if level <= 4.0 => Kind::RegionBoundary,
            _ => return None,
        },
        "transportation" if is_area => match class {
            "pier" => Kind::Pier,
            "bridge" => return None,
            _ => Kind::Pedestrian,
        },
        "transportation" => {
            let ramp = feature.flag("ramp");
            let road = match class {
                "motorway" | "trunk" | "primary" if ramp => Road::Link,
                "motorway" => Road::Motorway,
                "trunk" => Road::Trunk,
                "primary" => Road::Primary,
                "secondary" => Road::Secondary,
                "tertiary" => Road::Tertiary,
                "minor" | "busway" => Road::Minor,
                "service" | "track" | "raceway" => Road::Service,
                "path" if feature.text("subclass") == "corridor" => return None,
                "path" => Road::Path,
                "rail" | "transit" => Road::Rail,
                "pier" => Road::Service,
                "ferry" => return Some(Kind::Ferry),
                _ => return None,
            };
            let level = match feature.text("brunnel") {
                // Underground railways would cross out the streets above them.
                "tunnel" if road == Road::Rail => return None,
                "tunnel" => Level::Tunnel,
                "bridge" => Level::Bridge,
                _ => Level::Ground,
            };
            Kind::Road(level, road)
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::collection::vec;
    use proptest::prelude::*;
    use rhumb_tiles::Layer;

    fn mesh(layer: &str, geometry: Geometry, class: &str) -> TileMesh {
        mesh_at(layer, geometry, class, 14)
    }

    fn mesh_at(layer: &str, geometry: Geometry, class: &str, z: u8) -> TileMesh {
        TileMesh::build(
            &VectorTile {
                layers: vec![Layer {
                    name: layer.into(),
                    features: vec![Feature::new(geometry, [("class", class)])],
                }],
            },
            z,
        )
    }

    fn square(min: f32, max: f32) -> Vec<Point> {
        vec![[min, min], [max, min], [max, max], [min, max], [min, min]]
    }

    proptest! {
        /// Whatever a damaged tile says, building it neither fails nor runs away.
        #[test]
        fn any_shape_can_be_built(
            points in vec([any::<f32>(), any::<f32>()], 0..12),
            z in 0u8..=14,
        ) {
            for geometry in [
                Geometry::Lines(vec![points.clone()]),
                Geometry::Rings(vec![points.clone()]),
            ] {
                for layer in ["water", "transportation", "building"] {
                    let mesh = mesh_at(layer, geometry.clone(), "motorway", z);
                    prop_assert!(mesh.vertices.len() < 500_000);
                }
            }
        }
    }

    #[test]
    fn far_away_points_do_not_fill_the_memory() {
        let line = vec![[0.0, 0.0], [1e6, 1e6]];
        let mesh = mesh_at("transportation", Geometry::Lines(vec![line]), "motorway", 4);
        assert!(mesh.vertices.len() < 10_000, "{}", mesh.vertices.len());
    }

    #[test]
    fn edges_across_the_whole_range_are_split() {
        let mesh = mesh_at("water", Geometry::Rings(vec![square(-4.0, 4.0)]), "lake", 4);
        assert!(mesh.range(Kind::Water).len() / 3 > 1000);
    }

    #[test]
    fn tiles_for_the_globe_have_small_triangles_and_no_gaps() {
        let mesh = mesh_at("water", Geometry::Rings(vec![square(0.0, 1.0)]), "lake", 4);
        assert!((covered(&mesh, Kind::Water, 0.0) - 1.0).abs() < 1e-3);
        let range = mesh.range(Kind::Water);
        let indices = &mesh.indices[range.start as usize..range.end as usize];
        assert!(indices.len() / 3 >= 2 * 16 * 16);
        for triangle in indices.chunks(3) {
            for (i, j) in [(0, 1), (1, 2), (2, 0)] {
                let [p, q] = [triangle[i], triangle[j]].map(|v| mesh.vertices[v as usize].position);
                let length = f32::from(p[0] - q[0]).hypot(f32::from(p[1] - q[1]));
                assert!(length <= UNITS / 16.0 + 1.0, "{length}");
            }
        }
    }

    #[test]
    fn buildings_get_walls_that_face_outwards() {
        let feature = Feature::new(Geometry::Rings(vec![square(0.25, 0.75)]), [])
            .with_number("render_height", 30.0);
        let mesh = TileMesh::build(
            &VectorTile {
                layers: vec![Layer {
                    name: "building".into(),
                    features: vec![feature],
                }],
            },
            14,
        );
        let range = mesh.range(Kind::Building);
        let roof = mesh.vertices[mesh.indices[range.start as usize] as usize];
        assert_eq!(roof.distance, 30.0);
        let range = mesh.range(Kind::BuildingWall);
        assert_eq!(range.len(), 4 * 6);
        for &index in &mesh.indices[range.start as usize..range.end as usize] {
            let vertex = mesh.vertices[index as usize];
            let at = vertex.position.map(|v| f32::from(v) / UNITS - 0.5);
            let normal = vertex.normal.map(f32::from);
            assert!(at[0] * normal[0] + at[1] * normal[1] > 0.0, "{vertex:?}");
        }
    }

    /// Area covered by a kind, in tiles, after growing lines by `half_width`.
    fn covered(mesh: &TileMesh, kind: Kind, half_width: f32) -> f32 {
        let range = mesh.range(kind);
        mesh.indices[range.start as usize..range.end as usize]
            .chunks(3)
            .map(|triangle| {
                let [a, b, c] = [0, 1, 2].map(|i| {
                    let vertex = mesh.vertices[triangle[i] as usize];
                    [0, 1].map(|axis| {
                        f32::from(vertex.position[axis]) / UNITS
                            + f32::from(vertex.normal[axis]) / 32767.0 * half_width
                    })
                });
                ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs() / 2.0
            })
            .sum()
    }

    #[test]
    fn holes_are_left_out() {
        let rings = Geometry::Rings(vec![square(0.0, 1.0), square(0.25, 0.75)]);
        let mesh = mesh("water", rings, "lake");
        assert!((covered(&mesh, Kind::Water, 0.0) - 0.75).abs() < 1e-3);
    }

    #[test]
    fn lines_grow_to_the_requested_width() {
        let line = Geometry::Lines(vec![vec![[0.0, 0.5], [1.0, 0.5]]]);
        let mesh = mesh("boundary", line.clone(), "");
        assert_eq!(
            mesh.indices.len(),
            0,
            "a border without a level is not drawn"
        );

        let mesh = self::mesh("transportation", line, "primary");
        let kind = Kind::Road(Level::Ground, Road::Primary);
        let area = covered(&mesh, kind, 0.01);
        // The straight part plus two round ends.
        assert!((area - 0.02).abs() < 4e-4, "{area}");
    }

    #[test]
    fn bends_are_filled_on_the_outside() {
        for end in [[1.0, 1.0], [1.0, 0.0]] {
            let line = Geometry::Lines(vec![vec![[0.5, 0.5], [1.0, 0.5], end]]);
            let mesh = mesh("transportation", line, "primary");
            let kind = Kind::Road(Level::Ground, Road::Primary);
            let range = mesh.range(kind);
            // Where the outer corner of the bend is, at half width 0.1.
            let outside = [1.0 + 0.06, 0.5 - 0.06 * (end[1] - 0.5f32).signum()];
            let hit = mesh.indices[range.start as usize..range.end as usize]
                .chunks(3)
                .any(|triangle| {
                    let corners = [0, 1, 2].map(|i| {
                        let vertex = mesh.vertices[triangle[i] as usize];
                        [0, 1].map(|axis| {
                            f32::from(vertex.position[axis]) / UNITS
                                + f32::from(vertex.normal[axis]) / 32767.0 * 0.1
                        })
                    });
                    contains(corners, outside)
                });
            assert!(hit, "gap on the outside of a bend towards {end:?}");
        }
    }

    fn contains(corners: [[f32; 2]; 3], at: [f32; 2]) -> bool {
        let side = |a: [f32; 2], b: [f32; 2]| {
            (b[0] - a[0]) * (at[1] - a[1]) - (b[1] - a[1]) * (at[0] - a[0])
        };
        let [a, b, c] = corners;
        let sides = [side(a, b), side(b, c), side(c, a)];
        sides.iter().all(|s| *s >= 0.0) || sides.iter().all(|s| *s <= 0.0)
    }
}
