//! How the camera sees the world: a perspective view of the flat map that can be tilted,
//! and that bends into a globe when zoomed out.
//!
//! Points are placed in a *frame* measured in logical pixels at the current zoom level, with
//! its origin on the ground at the centre of the view, `x` pointing east, `y` south and `z`
//! up. The flat map lies in the plane `z = 0`. The globe touches that plane at the origin and
//! has the same scale there, so the two can be blended without a jump.

use crate::{Camera, EQUATOR_METRES, UnwrappedTile, Viewport, World};
use glam::{DMat3, DMat4, DVec2, DVec3, DVec4};
use std::f64::consts::{PI, TAU};

/// Vertical field of view of the camera.
pub const FIELD_OF_VIEW: f64 = 0.643_501_108_793_284_4;
/// The steepest tilt, in radians from looking straight down.
pub const MAX_PITCH: f64 = PI / 3.0;
/// Fully a globe up to this zoom level…
const GLOBE_UNTIL: f64 = 5.0;
/// …and fully flat from this one.
const FLAT_FROM: f64 = 6.0;
/// Edge length in logical pixels of a tile at its own zoom level.
const TILE_SIZE: f64 = 512.0;
/// Tiles are replaced by their children once they would be drawn larger than this.
const SPLIT_SIZE: f64 = TILE_SIZE * 1.515_716_566_510_398;
const EARTH_RADIUS: f64 = EQUATOR_METRES / TAU;

/// How much the world is a globe at a zoom level, from 0 (flat) to 1.
pub fn globe_amount(zoom: f64) -> f64 {
    let t = ((FLAT_FROM - zoom) / (FLAT_FROM - GLOBE_UNTIL)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Everything needed to place points of the world on the screen for one view.
#[derive(Debug, Clone, PartialEq)]
pub struct Projection {
    pub viewport: Viewport,
    /// Centre of the view.
    pub centre: World,
    pub zoom: f64,
    /// Logical pixels spanned by the flat world.
    pub world_size: f64,
    /// How much the world is a globe, from 0 to 1.
    pub globe: f64,
    /// Radius of the globe in logical pixels.
    pub radius: f64,
    /// Turns a direction from the centre of the earth into east, south and up at the centre.
    basis: DMat3,
    /// Camera position in the frame.
    pub eye: DVec3,
    /// Distance from the camera to the centre of the view.
    distance: f64,
    /// Turns frame positions into camera space: right, down and depth.
    view: DMat4,
    near: f64,
    far: f64,
}

impl Projection {
    pub fn new(camera: &Camera, viewport: Viewport) -> Self {
        let world_size = camera.world_size();
        let globe = globe_amount(camera.zoom);
        let lon_lat = camera.centre.to_lon_lat();
        let (lon, lat) = (lon_lat.lon.to_radians(), lon_lat.lat.to_radians());
        // The globe keeps its size while it is one, and grows to the scale of the flat map
        // at the centre of the view while it flattens.
        let radius = world_size / TAU / (globe + (1.0 - globe) * lat.cos()).max(1e-6);
        let (sin_lon, cos_lon) = lon.sin_cos();
        let (sin_lat, cos_lat) = lat.sin_cos();
        let east = DVec3::new(-sin_lon, cos_lon, 0.0);
        let north = DVec3::new(-sin_lat * cos_lon, -sin_lat * sin_lon, cos_lat);
        let up = DVec3::new(cos_lat * cos_lon, cos_lat * sin_lon, sin_lat);
        let basis = DMat3::from_cols(east, -north, up).transpose();

        let distance = viewport.height / 2.0 / (FIELD_OF_VIEW / 2.0).tan();
        let pitch = camera.pitch.clamp(0.0, MAX_PITCH);
        let (sin_pitch, cos_pitch) = pitch.sin_cos();
        // The camera stands back towards the bottom of the screen and looks at the centre.
        let behind =
            DVec2::from_angle(camera.bearing).rotate(DVec2::new(0.0, distance * sin_pitch));
        let eye = DVec3::new(behind.x, behind.y, distance * cos_pitch);
        let turn = DMat4::from_rotation_z(camera.bearing);
        let right = turn.transform_vector3(DVec3::X);
        let down = turn.transform_vector3(DVec3::new(0.0, cos_pitch, -sin_pitch));
        let forward = turn.transform_vector3(DVec3::new(0.0, -sin_pitch, -cos_pitch));
        let view = DMat4::from_cols(
            right.extend(0.0),
            down.extend(0.0),
            forward.extend(0.0),
            DVec4::W,
        )
        .transpose()
            * DMat4::from_translation(-eye);

        // The farthest ground seen through the top of the screen, or the back of the globe.
        let top = (pitch + FIELD_OF_VIEW / 2.0).min(1.45);
        let flat_far = distance * cos_pitch / top.cos() * 1.5;
        let far = if globe > 0.0 {
            flat_far.max(distance + 2.0 * radius)
        } else {
            flat_far
        };
        Self {
            viewport,
            centre: camera.centre,
            zoom: camera.zoom,
            world_size,
            globe,
            radius,
            basis,
            eye,
            distance,
            view,
            near: distance * 0.01,
            far,
        }
    }

    /// Where a point `height` pixels above the ground goes in the frame, and whether it faces
    /// the camera. Only the globe can face away.
    pub fn frame_position(&self, world: World, height: f64) -> (DVec3, bool) {
        let flat = DVec3::new(
            (world.x - self.centre.x) * self.world_size,
            (world.y - self.centre.y) * self.world_size,
            height,
        );
        if self.globe <= 0.0 {
            return (flat, true);
        }
        let normal = self.basis * direction(world);
        let round = normal * (self.radius + height) - DVec3::Z * self.radius;
        let facing = normal.dot(self.eye - round) > 0.0;
        (flat.lerp(round, self.globe), facing)
    }

    /// How squarely the ground at `world` faces the camera: 1 when seen straight on, falling
    /// to 0 at the edge of the globe. The flat map always counts as facing it.
    pub fn facing(&self, world: World) -> f64 {
        if self.globe <= 0.0 {
            return 1.0;
        }
        let normal = self.basis * direction(world);
        let round = normal * self.radius - DVec3::Z * self.radius;
        let towards = (self.eye - round).normalize_or_zero();
        // Partly flattened, the ground turns away less.
        let facing = normal.dot(towards).max(0.0);
        1.0 - self.globe * (1.0 - facing)
    }

    /// Camera-space position: right and down in pixels on the image plane, and depth.
    fn to_camera(&self, position: DVec3) -> DVec3 {
        self.view.transform_point3(position)
    }

    /// Where a point of the ground appears on the screen, unless it is hidden.
    pub fn project(&self, world: World) -> Option<DVec2> {
        self.project_raised(world, 0.0)
    }

    /// Where a point `height` pixels above the ground appears on the screen.
    pub fn project_raised(&self, world: World, height: f64) -> Option<DVec2> {
        let (position, facing) = self.frame_position(world, height);
        if !facing {
            return None;
        }
        self.screen_of(position)
    }

    fn screen_of(&self, position: DVec3) -> Option<DVec2> {
        let camera = self.to_camera(position);
        (camera.z > self.near).then(|| {
            self.viewport.centre() + DVec2::new(camera.x, camera.y) * self.distance / camera.z
        })
    }

    /// The point of the ground seen at a point on the screen.
    pub fn unproject(&self, point: DVec2) -> Option<World> {
        let offset = (point - self.viewport.centre()) / self.distance;
        let inverse = self.view.inverse();
        let ray = inverse
            .transform_vector3(DVec3::new(offset.x, offset.y, 1.0))
            .normalize();
        let flat = (ray.z < -1e-9).then(|| {
            let along = -self.eye.z / ray.z;
            let hit = self.eye + ray * along;
            World::new(
                self.centre.x + hit.x / self.world_size,
                self.centre.y + hit.y / self.world_size,
            )
        });
        if self.globe <= 0.0 {
            return flat;
        }
        let round = self.hit_globe(ray);
        if self.globe >= 1.0 {
            return round;
        }
        // In between, refine a first guess until it lands on the point.
        let mut world = (if self.globe < 0.5 {
            flat.or(round)
        } else {
            round.or(flat)
        })?;
        for _ in 0..6 {
            let at = self.project(world)?;
            let miss = point - at;
            if miss.length() < 1e-3 {
                break;
            }
            let step = 1.0 / self.world_size;
            let dx = (self.project(World::new(world.x + step, world.y))? - at) / step;
            let dy = (self.project(World::new(world.x, world.y + step))? - at) / step;
            let determinant = dx.perp_dot(dy);
            if determinant.abs() < 1e-12 {
                return None;
            }
            world.x += miss.perp_dot(dy) / determinant;
            world.y += dx.perp_dot(miss) / determinant;
        }
        Some(world)
    }

    fn hit_globe(&self, ray: DVec3) -> Option<World> {
        let centre = -DVec3::Z * self.radius;
        let to_eye = self.eye - centre;
        let b = to_eye.dot(ray);
        let c = to_eye.length_squared() - self.radius * self.radius;
        let disc = b * b - c;
        if disc < 0.0 {
            return None;
        }
        let along = -b - disc.sqrt();
        if along < 0.0 {
            return None;
        }
        let hit = self.eye + ray * along - centre;
        let v = self.basis.transpose() * (hit / self.radius);
        let lon = v.y.atan2(v.x);
        let lat = v.z.clamp(-1.0, 1.0).asin();
        // The map ends short of the poles.
        if lat.abs() > crate::MAX_LATITUDE.to_radians() {
            return None;
        }
        let mut world = World::new(
            lon / TAU + 0.5,
            0.5 - ((PI / 4.0 + lat / 2.0).tan().ln()) / TAU,
        );
        world.x += (self.centre.x - world.x).round();
        Some(world)
    }

    /// Turns frame positions into clip space for the GPU, with depth from 0 to 1.
    pub fn clip_from_frame(&self) -> DMat4 {
        let (width, height) = (self.viewport.width, self.viewport.height);
        let (near, far) = (self.near, self.far);
        let range = far / (far - near);
        let perspective = DMat4::from_cols(
            DVec4::new(2.0 * self.distance / width, 0.0, 0.0, 0.0),
            DVec4::new(0.0, -2.0 * self.distance / height, 0.0, 0.0),
            DVec4::new(0.0, 0.0, range, 1.0),
            DVec4::new(0.0, 0.0, -near * range, 0.0),
        );
        perspective * self.view
    }

    /// Rows that turn a direction from the centre of the earth into east, south and up.
    pub fn basis(&self) -> [DVec3; 3] {
        let columns = self.basis.transpose();
        [columns.x_axis, columns.y_axis, columns.z_axis]
    }

    /// Logical pixels per metre on the flat map near a point.
    pub fn pixels_per_metre(&self, world: World) -> f64 {
        let lat = world.to_lon_lat().lat.to_radians();
        let flat = self.world_size / (EQUATOR_METRES * lat.cos().max(1e-6));
        let round = self.radius / EARTH_RADIUS;
        flat + (round - flat) * self.globe
    }

    /// Ground distance covered by one logical pixel at the centre of the view.
    pub fn metres_per_pixel(&self) -> f64 {
        let centre = self.viewport.centre();
        let (Some(a), Some(b)) = (
            self.unproject(centre - DVec2::X * 0.5),
            self.unproject(centre + DVec2::X * 0.5),
        ) else {
            return 1.0 / self.pixels_per_metre(self.centre);
        };
        let lat = self.centre.to_lon_lat().lat.to_radians();
        (b.x - a.x).hypot(b.y - a.y) * EQUATOR_METRES * lat.cos()
    }

    /// Tiles needed to cover the view, the deepest no deeper than `max_tile_zoom`, nearest
    /// to the centre first. Far parts of a tilted view get coarser tiles.
    pub fn visible_tiles(&self, max_tile_zoom: u8) -> Vec<UnwrappedTile> {
        let mut found = Vec::new();
        if self.globe > 0.0 {
            let wraps = if self.globe >= 1.0 { 0..=0 } else { -1..=1 };
            for wrap in wraps {
                let root = UnwrappedTile {
                    id: crate::TileId::new(0, 0, 0),
                    wrap: wrap + self.centre.x.floor() as i32,
                };
                self.visit_round(root, max_tile_zoom, &mut found);
            }
        } else if let Some(ground) = self.ground() {
            let (left, right) = ground
                .iter()
                .fold((f64::MAX, f64::MIN), |(l, r), p| (l.min(p.x), r.max(p.x)));
            let closest = ground
                .iter()
                .map(|world| self.depth_of(*world))
                .fold(f64::MAX, f64::min);
            for wrap in left.floor() as i32..=right.floor() as i32 {
                let root = UnwrappedTile {
                    id: crate::TileId::new(0, 0, 0),
                    wrap,
                };
                self.visit_flat(root, max_tile_zoom, &ground, closest, &mut found);
            }
        }
        let centre = self.viewport.centre();
        let mut found: Vec<_> = found
            .into_iter()
            .map(|tile| {
                let middle = tile_point(tile, 0.5, 0.5);
                let distance = self
                    .project(middle)
                    .map_or(f64::MAX, |at| at.distance_squared(centre));
                (distance, tile)
            })
            .collect();
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        found.into_iter().map(|(_, tile)| tile).collect()
    }

    /// The ground seen in the corners of the screen, when the world is flat.
    fn ground(&self) -> Option<[World; 4]> {
        let (width, height) = (self.viewport.width, self.viewport.height);
        let corner = |x, y| self.unproject(DVec2::new(x, y));
        Some([
            corner(0.0, 0.0)?,
            corner(width, 0.0)?,
            corner(width, height)?,
            corner(0.0, height)?,
        ])
    }

    fn depth_of(&self, world: World) -> f64 {
        self.to_camera(self.frame_position(world, 0.0).0).z
    }

    fn visit_flat(
        &self,
        tile: UnwrappedTile,
        deepest: u8,
        ground: &[World; 4],
        closest: f64,
        found: &mut Vec<UnwrappedTile>,
    ) {
        let corners =
            [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].map(|(x, y)| tile_point(tile, x, y));
        if !overlaps(&corners, ground) {
            return;
        }
        let depth = corners
            .iter()
            .map(|corner| self.depth_of(*corner))
            .fold(f64::MAX, f64::min)
            .max(closest);
        let size = tile.size() * self.world_size * self.distance / depth;
        if tile.id.z < deepest && size > SPLIT_SIZE {
            for id in tile.id.children() {
                let child = UnwrappedTile { id, ..tile };
                self.visit_flat(child, deepest, ground, closest, found);
            }
        } else {
            found.push(tile);
        }
    }

    fn visit_round(&self, tile: UnwrappedTile, deepest: u8, found: &mut Vec<UnwrappedTile>) {
        const STEPS: usize = 6;
        let margin = 48.0;
        let (width, height) = (self.viewport.width, self.viewport.height);
        let on_screen = |at: DVec2| {
            (-margin..width + margin).contains(&at.x) && (-margin..height + margin).contains(&at.y)
        };
        let mut visible = false;
        let mut largest: f64 = 0.0;
        let step = tile.size() / 64.0;
        for row in 0..=STEPS {
            for column in 0..=STEPS {
                let (x, y) = (column as f64 / STEPS as f64, row as f64 / STEPS as f64);
                let world = tile_point(tile, x, y);
                let Some(at) = self.project(world) else {
                    continue;
                };
                if !on_screen(at) {
                    continue;
                }
                visible = true;
                let across = self.project(World::new(world.x + step, world.y));
                let down = self.project(World::new(world.x, world.y + step));
                for other in [across, down].into_iter().flatten() {
                    largest = largest.max(other.distance(at) / step * tile.size());
                }
            }
        }
        // A tile larger than the screen may have no sample on it.
        if !visible {
            visible = (0..=4).any(|row| {
                (0..=4).any(|column| {
                    let point = DVec2::new(
                        width * f64::from(column) / 4.0,
                        height * f64::from(row) / 4.0,
                    );
                    self.unproject(point).is_some_and(|world| {
                        // On the whole globe every copy of the world is the same; while it
                        // is partly flat, only the copy in view counts.
                        if self.globe >= 1.0 {
                            contains(tile, world)
                        } else {
                            contains_unwrapped(tile, world)
                        }
                    })
                })
            });
            largest = f64::MAX;
        }
        if !visible {
            return;
        }
        if tile.id.z < deepest && largest > SPLIT_SIZE {
            for id in tile.id.children() {
                self.visit_round(UnwrappedTile { id, ..tile }, deepest, found);
            }
        } else {
            found.push(tile);
        }
    }
}

/// A point of an unwrapped tile, from its top-left corner (0, 0) to its bottom-right (1, 1).
fn tile_point(tile: UnwrappedTile, x: f64, y: f64) -> World {
    let (origin, size) = (tile.origin(), tile.size());
    World::new(origin.x + x * size, origin.y + y * size)
}

/// Whether a point lies in a tile, in any copy of the world.
fn contains(tile: UnwrappedTile, world: World) -> bool {
    let (origin, size) = (tile.origin(), tile.size());
    let x = world.x - (world.x - origin.x).div_euclid(1.0);
    (origin.x..=origin.x + size).contains(&x) && (origin.y..=origin.y + size).contains(&world.y)
}

/// Whether a point lies in this copy of a tile.
fn contains_unwrapped(tile: UnwrappedTile, world: World) -> bool {
    let (origin, size) = (tile.origin(), tile.size());
    (origin.x..=origin.x + size).contains(&world.x)
        && (origin.y..=origin.y + size).contains(&world.y)
}

/// The direction from the centre of the earth to a point of the world.
fn direction(world: World) -> DVec3 {
    let lon = (world.x - 0.5) * TAU;
    let lat = 2.0 * ((0.5 - world.y) * TAU).exp().atan() - PI / 2.0;
    let (sin_lat, cos_lat) = lat.sin_cos();
    DVec3::new(cos_lat * lon.cos(), cos_lat * lon.sin(), sin_lat)
}

/// Whether two convex polygons overlap, by looking for an edge that separates them.
fn overlaps(a: &[World; 4], b: &[World; 4]) -> bool {
    let to = |world: &World| DVec2::new(world.x, world.y);
    let a = a.map(|world| to(&world));
    let b = b.map(|world| to(&world));
    let separated = |shape: &[DVec2; 4], other: &[DVec2; 4]| {
        (0..4).any(|i| {
            let edge = shape[(i + 1) % 4] - shape[i];
            let normal = edge.perp();
            let range = |points: &[DVec2; 4]| {
                points.iter().fold((f64::MAX, f64::MIN), |(low, high), p| {
                    let value = normal.dot(*p);
                    (low.min(value), high.max(value))
                })
            };
            let (a_low, a_high) = range(shape);
            let (b_low, b_high) = range(other);
            a_high < b_low || b_high < a_low
        })
    };
    !separated(&a, &b) && !separated(&b, &a)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LonLat;
    use proptest::prelude::*;

    const VIEW: Viewport = Viewport {
        width: 1200.0,
        height: 800.0,
    };

    fn camera(zoom: f64, bearing: f64, pitch: f64) -> Camera {
        Camera {
            bearing,
            pitch,
            ..Camera::new(LonLat::new(13.4, 52.5), zoom)
        }
    }

    #[test]
    fn looking_straight_down_keeps_the_old_flat_map() {
        let camera = camera(12.0, 0.7, 0.0);
        let projection = Projection::new(&camera, VIEW);
        let world = World::new(camera.centre.x + 0.001, camera.centre.y - 0.0004);
        let delta = DVec2::new(0.001, -0.0004) * camera.world_size();
        let expected = DVec2::from_angle(-0.7).rotate(delta) + VIEW.centre();
        let at = projection.project(world).unwrap();
        assert!(at.distance(expected) < 1e-6, "{at} {expected}");
    }

    #[test]
    fn tilting_moves_far_places_up_and_shrinks_them() {
        let flat = Projection::new(&camera(14.0, 0.0, 0.0), VIEW);
        let tilted = Projection::new(&camera(14.0, 0.0, 0.9), VIEW);
        let north = World::new(flat.centre.x, flat.centre.y - 100.0 / flat.world_size);
        let flat_at = flat.project(north).unwrap();
        let tilted_at = tilted.project(north).unwrap();
        assert!(tilted_at.y > flat_at.y && tilted_at.y < VIEW.centre().y);
        // The centre stays where it was.
        let centre = tilted.project(tilted.centre).unwrap();
        assert!(centre.distance(VIEW.centre()) < 1e-6);
    }

    #[test]
    fn the_globe_and_the_flat_map_meet() {
        let before = Projection::new(&camera(FLAT_FROM - 1e-6, 0.3, 0.4), VIEW);
        let after = Projection::new(&camera(FLAT_FROM, 0.3, 0.4), VIEW);
        assert!(before.globe > 0.0 && after.globe == 0.0);
        let place = World::new(before.centre.x + 0.004, before.centre.y + 0.002);
        let (a, b) = (
            before.project(place).unwrap(),
            after.project(place).unwrap(),
        );
        assert!(a.distance(b) < 0.01, "{a} {b}");
    }

    #[test]
    fn a_partly_flat_globe_asks_for_coarse_tiles_only() {
        for zoom in [5.1, 5.4, 5.7] {
            let camera = Camera::new(LonLat::new(-115.776, 22.4466), zoom);
            for viewport in [
                VIEW,
                Viewport::new(1180.0, 780.0),
                Viewport::new(1728.0, 1080.0),
            ] {
                let tiles = camera.projection(viewport).visible_tiles(14);
                assert!(!tiles.is_empty());
                assert!(
                    tiles.iter().all(|tile| tile.id.z <= 7),
                    "zoom {zoom}: {tiles:?}"
                );
            }
        }
    }

    #[test]
    fn the_edge_of_the_globe_faces_away() {
        let camera = Camera::new(LonLat::new(0.0, 0.0), 1.5);
        let projection = camera.projection(VIEW);
        let at = |lon| projection.facing(LonLat::new(lon, 0.0).to_world());
        assert!(at(0.0) > 0.99);
        assert!(at(60.0) > at(80.0) && at(80.0) < 0.3);
        let flat = Camera::new(LonLat::new(0.0, 0.0), 8.0).projection(VIEW);
        assert_eq!(flat.facing(LonLat::new(0.5, 0.0).to_world()), 1.0);
    }

    #[test]
    fn the_back_of_the_globe_is_hidden() {
        let projection = Projection::new(&camera(2.0, 0.0, 0.0), VIEW);
        let other_side = World::new(projection.centre.x + 0.5, 1.0 - projection.centre.y);
        assert!(projection.project(other_side).is_none());
        // Space around the globe shows no ground.
        assert!(projection.unproject(DVec2::new(5.0, 5.0)).is_none());
    }

    #[test]
    fn the_globe_is_one_world() {
        let mut camera = camera(2.0, 0.0, 0.0);
        camera.constrain(VIEW);
        let tiles = Projection::new(&camera, VIEW).visible_tiles(14);
        assert!(!tiles.is_empty());
        assert!(tiles.iter().all(|tile| tile.wrap == 0));
    }

    #[test]
    fn far_parts_of_a_tilted_view_use_coarser_tiles() {
        let projection = Projection::new(&camera(15.0, 0.0, MAX_PITCH), VIEW);
        let tiles = projection.visible_tiles(16);
        let zooms: Vec<u8> = tiles.iter().map(|tile| tile.id.z).collect();
        assert!(
            zooms.contains(&15) && zooms.iter().any(|z| *z < 15),
            "{zooms:?}"
        );
        assert!(tiles.len() < 80, "{}", tiles.len());
        assert_eq!(tiles[0].id.z, 15, "the nearest tile comes first");
    }

    #[test]
    fn the_map_repeats_across_the_date_line() {
        let mut camera = camera(8.0, 0.0, 0.0);
        camera.centre.x = 0.0001;
        let tiles = Projection::new(&camera, VIEW).visible_tiles(14);
        let wraps: std::collections::HashSet<_> = tiles.iter().map(|t| t.wrap).collect();
        assert_eq!(wraps.len(), 2, "{wraps:?}");
    }

    proptest! {
        #[test]
        fn screen_round_trips(
            x in 0.0..1200.0, y in 0.0..800.0, zoom in 0.0..20.0,
            bearing in -3.0..3.0, pitch in 0.0..MAX_PITCH,
        ) {
            let projection = Projection::new(&camera(zoom, bearing, pitch), VIEW);
            let point = DVec2::new(x, y);
            if let Some(world) = projection.unproject(point) {
                let back = projection.project(world).unwrap();
                prop_assert!((back - point).length() < 1e-2, "{back} {point}");
            } else {
                prop_assert!(projection.globe > 0.0, "the flat map fills the screen");
            }
        }

        #[test]
        fn every_pixel_is_covered(
            x in 0.0..1200.0, y in 0.0..800.0, zoom in 0.5..20.0,
            bearing in -3.0..3.0, pitch in 0.0..MAX_PITCH,
        ) {
            let projection = Projection::new(&camera(zoom, bearing, pitch), VIEW);
            let Some(world) = projection.unproject(DVec2::new(x, y)) else {
                return Ok(());
            };
            prop_assume!((0.0..1.0).contains(&world.y));
            let covered = projection
                .visible_tiles(14)
                .into_iter()
                .any(|tile| contains(tile, world));
            prop_assert!(covered);
        }
    }
}
