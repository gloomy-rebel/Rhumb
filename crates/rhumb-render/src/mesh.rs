//! Turns tile geometry into triangles.

use crate::style::{Kind, Level, Road};
use bytemuck::{Pod, Zeroable};
use lyon::math::point;
use lyon::path::Path;
use lyon::tessellation::{
    BuffersBuilder, FillOptions, FillRule, FillTessellator, FillVertex, VertexBuffers,
};
use rhumb_tiles::{Feature, Geometry, Point, VectorTile};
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
    /// Distance from the start of a line, in tile widths.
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

impl TileMesh {
    pub fn build(tile: &VectorTile) -> Self {
        let mut builder = Builder::new();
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
}

impl Builder {
    fn new() -> Self {
        Self {
            vertices: Vec::new(),
            groups: vec![Vec::new(); Kind::COUNT],
            fill: FillTessellator::new(),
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
            Geometry::Rings(rings) => {
                self.area(kind, rings);
                if kind == Kind::Building {
                    for ring in rings {
                        self.line(Kind::BuildingEdge, ring, false);
                    }
                }
            }
            Geometry::Lines(lines) => {
                let round = !matches!(kind, Kind::Road(Level::Tunnel | Level::Bridge, _));
                for line in lines {
                    self.line(kind, line, round);
                }
            }
            Geometry::Points(_) => {}
        }
    }

    fn area(&mut self, kind: Kind, rings: &[Vec<Point>]) {
        let mut path = Path::builder();
        for ring in rings {
            let ring = match ring.as_slice() {
                [first, middle @ .., last] if first == last => &ring[..=middle.len()],
                ring => ring,
            };
            let mut points = ring.iter().map(|p| point(p[0] * UNITS, p[1] * UNITS));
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
                distance: 0.0,
            }),
        );
        if let Err(error) = result {
            tracing::debug!(?kind, ?error, "skipped an area that could not be filled");
            return;
        }
        let base = self.vertices.len() as u32;
        self.vertices.extend(buffers.vertices);
        self.groups[kind.index()].extend(buffers.indices.into_iter().map(|index| base + index));
    }

    /// Builds a line whose width is decided later, by moving vertices along their normals.
    fn line(&mut self, kind: Kind, line: &[Point], round_ends: bool) {
        let mut points = line.to_vec();
        points.dedup();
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
    use rhumb_tiles::Layer;

    fn mesh(layer: &str, geometry: Geometry, class: &str) -> TileMesh {
        TileMesh::build(&VectorTile {
            layers: vec![Layer {
                name: layer.into(),
                features: vec![Feature::new(geometry, [("class", class)])],
            }],
        })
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
        let square =
            |min: f32, max: f32| vec![[min, min], [max, min], [max, max], [min, max], [min, min]];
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
