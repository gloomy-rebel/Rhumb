//! The state of the map, independent of any GPU.

use crate::atlas::SharedAtlas;
use crate::label::{self, Label, LabelKind, Placement};
use crate::mesh::TileMesh;
use crate::placement::{Instance, PlacedPin, Placer, Scene, Target};
use crate::route::{RouteLine, RoutePainter, RouteVertex};
use crate::style::{Kind, Paint, paints};
use crate::text::Typesetter;
use crate::theme::{Color, Theme};
use glam::Vec2;
use lru::LruCache;
use rhumb_geo::{Camera, Projection, TileId, UnwrappedTile, Viewport, World};
use rhumb_tiles::{Point, VectorTile};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// The deepest zoom level at which the map service offers tiles.
const MAX_TILE_ZOOM: u8 = 14;
/// Imagery of about 10 m per pixel shows nothing new beyond this level.
const MAX_IMAGE_ZOOM: u8 = 14;
/// The terrain service has the whole world up to this level.
const MAX_SHADE_ZOOM: u8 = 12;
/// Buildings rise between these zoom levels.
const RAISE_FROM: f32 = 15.0;
const RAISED_AT: f32 = 16.0;
/// Tiles that are not on the screen are dropped beyond this many bytes.
const MEMORY_BUDGET: usize = 96 * 1024 * 1024;
const IMAGE_BUDGET: usize = 64 * 1024 * 1024;
/// How opaque roads are when drawn over imagery.
const HYBRID_ROADS: f32 = 0.8;

/// What the ground is drawn with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Ground {
    /// Areas, roads and labels from the vector tiles.
    #[default]
    Map,
    /// Imagery alone.
    Satellite,
    /// Imagery with roads and labels.
    Hybrid,
}

impl Ground {
    pub fn has_imagery(self) -> bool {
        self != Self::Map
    }

    fn has_vectors(self) -> bool {
        self != Self::Satellite
    }
}

/// A picture of the ground in one tile, as RGBA pixels.
#[derive(Debug)]
pub struct ImageTile {
    pub(crate) id: u64,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixels: Vec<u8>,
}

impl ImageTile {
    pub fn new(width: u32, height: u32, pixels: Vec<u8>) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        debug_assert_eq!(pixels.len(), (width * height * 4) as usize);
        Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            width,
            height,
            pixels,
        }
    }

    /// Stands for a tile the service does not have.
    pub fn empty() -> Self {
        Self::new(0, 0, Vec::new())
    }

    fn is_empty(&self) -> bool {
        self.pixels.is_empty()
    }
}

/// A tile that is ready to be drawn.
#[derive(Debug)]
pub struct TileData {
    pub(crate) mesh: TileMesh,
    pub(crate) labels: Vec<Label>,
    bytes: usize,
}

impl TileData {
    /// Prepares a tile of zoom level `z`. This takes a while, so call it on a worker thread.
    pub fn new(z: u8, tile: &VectorTile, language: &str) -> Self {
        let mesh = TileMesh::build(tile, z);
        let labels = label::labels(tile, language);
        Self {
            bytes: mesh.bytes() + labels.iter().map(Label::bytes).sum::<usize>(),
            mesh,
            labels,
        }
    }
}

/// A mark on the map.
#[derive(Debug, Clone)]
pub struct Pin {
    pub position: World,
    /// Shown below the pin when it is selected.
    pub label: Option<Arc<str>>,
    pub selected: bool,
    /// Its own colour, such as that of a collection, instead of the theme's.
    pub tint: Option<[u8; 3]>,
}

/// A place whose name is on the map.
#[derive(Debug, Clone, PartialEq)]
pub struct MapPlace {
    pub name: Arc<str>,
    /// What it is, such as "Museum".
    pub kind: &'static str,
    pub position: World,
    /// Whether it is an area such as a city, and not a single building.
    pub is_area: bool,
}

/// What lies under the pointer.
#[derive(Debug, Clone, PartialEq)]
pub enum Hit {
    /// The pin with this number.
    Pin(usize),
    Place(MapPlace),
    /// The route with this number.
    Route(usize),
}

impl MapPlace {
    fn new(name: &Arc<str>, kind: LabelKind, position: World) -> Option<Self> {
        Some(Self {
            name: Arc::clone(name),
            kind: kind.describe()?,
            position: World::new(position.x.rem_euclid(1.0), position.y),
            is_area: !matches!(kind, LabelKind::Poi(_)),
        })
    }
}

/// Tiles and labels of the map, and how they look.
pub struct Map {
    theme: Arc<Theme>,
    tiles: LruCache<TileId, Arc<TileData>>,
    /// Size of all tiles in memory.
    bytes: usize,
    ground: Ground,
    imagery: ImageLayer,
    shading: ImageLayer,
    /// Whether hills are shaded on the map.
    shades_hills: bool,
    atlas: SharedAtlas,
    typesetter: Typesetter,
    placer: Placer,
    pins: Vec<Pin>,
    routes: Vec<RouteLine>,
    route_painter: RoutePainter,
}

/// Everything needed to draw the map once.
#[derive(Debug, Clone)]
pub struct Frame {
    pub(crate) theme: Arc<Theme>,
    pub(crate) paints: Vec<(Kind, Paint)>,
    pub(crate) projection: Arc<Projection>,
    pub(crate) tiles: Vec<DrawnTile>,
    pub(crate) images: Vec<DrawnTile<ImageTile>>,
    /// Hill shading, drawn above areas and water and below everything else.
    pub(crate) shades: Vec<DrawnTile<ImageTile>>,
    pub(crate) shade_opacity: f32,
    /// How far buildings are raised, from 0 (flat) to 1.
    pub(crate) raise: f32,
    pub(crate) routes: Vec<RouteVertex>,
    pub(crate) instances: Vec<Instance>,
    pub(crate) atlas: SharedAtlas,
}

/// A tile and where it goes on the screen.
#[derive(Debug)]
pub(crate) struct DrawnTile<T = TileData> {
    pub data: Arc<T>,
    pub tile: UnwrappedTile,
    /// The part of the tile to show, as left, top, right and bottom fractions.
    pub clip: [f32; 4],
    projection: Arc<Projection>,
}

impl<T> Clone for DrawnTile<T> {
    fn clone(&self) -> Self {
        Self {
            data: Arc::clone(&self.data),
            projection: Arc::clone(&self.projection),
            ..*self
        }
    }
}

impl<T> DrawnTile<T> {
    fn new(
        tile: UnwrappedTile,
        data: Arc<T>,
        clip: [f32; 4],
        projection: &Arc<Projection>,
    ) -> Self {
        Self {
            data,
            tile,
            clip,
            projection: Arc::clone(projection),
        }
    }

    /// Where a point of the tile appears on the screen, unless it is hidden.
    pub fn project(&self, point: Point) -> Option<Vec2> {
        self.projection
            .project(self.to_world(point))
            .map(|at| at.as_vec2())
    }

    /// How squarely a point of the tile faces the camera, from 0 to 1.
    pub fn facing(&self, point: Point) -> f64 {
        self.projection.facing(self.to_world(point))
    }

    /// The point of the tile seen at a point on the screen.
    pub fn unproject(&self, at: Vec2) -> Option<Point> {
        let world = self.projection.unproject(at.as_dvec2())?;
        let (origin, size) = (self.tile.origin(), self.tile.size());
        // Use the copy of the world this tile belongs to.
        let x = world.x - (world.x - origin.x).div_euclid(1.0);
        Some([
            ((x - origin.x) / size) as f32,
            ((world.y - origin.y) / size) as f32,
        ])
    }

    /// Whether a point lies in the visible part of this tile.
    pub fn contains(&self, [x, y]: Point) -> bool {
        let [left, top, right, bottom] = self.clip;
        (left..right).contains(&x) && (top..bottom).contains(&y)
    }

    pub fn to_world(&self, point: Point) -> World {
        let (origin, size) = (self.tile.origin(), self.tile.size());
        World::new(
            origin.x + f64::from(point[0]) * size,
            origin.y + f64::from(point[1]) * size,
        )
    }
}

impl Map {
    pub fn new(theme: Theme) -> Self {
        let atlas = SharedAtlas::new();
        Self {
            theme: Arc::new(theme),
            tiles: LruCache::unbounded(),
            bytes: 0,
            ground: Ground::Map,
            imagery: ImageLayer::new(MAX_IMAGE_ZOOM),
            shading: ImageLayer::new(MAX_SHADE_ZOOM),
            shades_hills: false,
            typesetter: Typesetter::new(atlas.clone()),
            atlas,
            placer: Placer::default(),
            pins: Vec::new(),
            routes: Vec::new(),
            route_painter: RoutePainter::default(),
        }
    }

    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = Arc::new(theme);
    }

    pub fn ground(&self) -> Ground {
        self.ground
    }

    pub fn set_ground(&mut self, ground: Ground) {
        self.ground = ground;
    }

    pub fn insert_image(&mut self, id: TileId, image: impl Into<Arc<ImageTile>>) {
        self.imagery.insert(id, image.into());
    }

    /// Imagery that should be loaded for this view, most important first.
    pub fn missing_images(&self, camera: &Camera, viewport: Viewport) -> Vec<TileId> {
        if !self.ground.has_imagery() {
            return Vec::new();
        }
        self.imagery.missing(&camera.projection(viewport))
    }

    /// Turns hill shading on or off.
    pub fn set_hill_shading(&mut self, on: bool) {
        self.shades_hills = on;
    }

    fn shows_hills(&self) -> bool {
        self.shades_hills && self.ground == Ground::Map
    }

    pub fn insert_shade(&mut self, id: TileId, shade: impl Into<Arc<ImageTile>>) {
        self.shading.insert(id, shade.into());
    }

    /// Hill shading that should be loaded for this view, most important first.
    pub fn missing_shades(&self, camera: &Camera, viewport: Viewport) -> Vec<TileId> {
        if !self.shows_hills() {
            return Vec::new();
        }
        self.shading.missing(&camera.projection(viewport))
    }

    /// Replaces all pins.
    pub fn set_pins(&mut self, pins: Vec<Pin>) {
        self.pins = pins;
    }

    /// Replaces all routes.
    pub fn set_routes(&mut self, routes: Vec<RouteLine>) {
        self.routes = routes;
    }

    /// What was drawn at a point on the screen.
    pub fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        let at = Vec2::new(x, y);
        match self.placer.target_at(at) {
            Some(Target::Pin(index)) => Some(Hit::Pin(*index)),
            Some(Target::Label { text, kind, at }) => {
                MapPlace::new(text, *kind, *at).map(Hit::Place)
            }
            None => self.route_painter.hit(at).map(Hit::Route),
        }
    }

    /// Searches the names in all loaded tiles for words that start with `text`.
    pub fn find(&self, text: &str, limit: usize) -> Vec<MapPlace> {
        let text = text.trim().to_lowercase();
        if text.is_empty() {
            return Vec::new();
        }
        let mut found: Vec<(bool, u32, MapPlace)> = Vec::new();
        for (id, tile) in &self.tiles {
            for label in &tile.labels {
                let Placement::Point(point) = label.place else {
                    continue;
                };
                let name = label.text.to_lowercase();
                let at_start = name.starts_with(&text);
                let matches = at_start
                    || name.match_indices(&text).any(|(index, _)| {
                        !name[..index].ends_with(|before: char| before.is_alphanumeric())
                    });
                if !matches {
                    continue;
                }
                let tile = UnwrappedTile { id: *id, wrap: 0 };
                let (origin, size) = (tile.origin(), tile.size());
                let position = World::new(
                    origin.x + f64::from(point[0]) * size,
                    origin.y + f64::from(point[1]) * size,
                );
                found.extend(
                    MapPlace::new(&label.text, label.kind, position)
                        .map(|place| (!at_start, label.priority(), place)),
                );
            }
        }
        found.sort_by_key(|(inside, priority, _)| (*inside, *priority));
        let mut places: Vec<MapPlace> = Vec::new();
        for (.., place) in found {
            // Every zoom level repeats the names of the one before.
            let known = places.iter().any(|other| {
                let (dx, dy) = (
                    other.position.x - place.position.x,
                    other.position.y - place.position.y,
                );
                other.name == place.name && dx.hypot(dy) < 2e-4
            });
            if !known {
                places.push(place);
            }
            if places.len() == limit {
                break;
            }
        }
        places
    }

    fn placed_pins(&self, projection: &Projection) -> Vec<PlacedPin> {
        let place = |(index, pin): (usize, &Pin)| {
            // Use the copy of the world that is closest to the view.
            let turns = (projection.centre.x - pin.position.x).round();
            let nearest = World::new(pin.position.x + turns, pin.position.y);
            Some(PlacedPin {
                index,
                tip: projection.project(nearest)?.as_vec2(),
                label: pin.label.clone(),
                selected: pin.selected,
                tint: pin
                    .tint
                    .map(|rgb| Color(rgb.map(|channel| f32::from(channel) / 255.0))),
            })
        };
        self.pins.iter().enumerate().filter_map(place).collect()
    }

    pub fn insert_tile(&mut self, id: TileId, tile: impl Into<Arc<TileData>>) {
        let tile = tile.into();
        self.bytes += tile.bytes;
        if let Some(replaced) = self.tiles.put(id, tile) {
            self.bytes -= replaced.bytes;
        }
    }

    /// Drops the tiles that were not drawn for the longest time, but never one of the last
    /// `in_use`.
    fn forget_old_tiles(&mut self, in_use: usize) {
        while self.bytes > MEMORY_BUDGET && self.tiles.len() > in_use {
            match self.tiles.pop_lru() {
                Some((_, tile)) => self.bytes -= tile.bytes,
                None => break,
            }
        }
    }

    /// Tiles that should be loaded for this view, most important first.
    pub fn missing_tiles(&self, camera: &Camera, viewport: Viewport) -> Vec<TileId> {
        if !self.ground.has_vectors() {
            return Vec::new();
        }
        let mut wanted = wanted(&camera.projection(viewport), MAX_TILE_ZOOM);
        wanted.retain(|id| !self.tiles.contains(id));
        wanted
    }

    /// Works out what to draw. Returns `true` as well while labels are still moving.
    ///
    /// Pass infinity as `seconds` to skip animations.
    pub fn frame(&mut self, camera: &Camera, viewport: Viewport, seconds: f32) -> (Frame, bool) {
        self.typesetter.make_room();
        let projection = Arc::new(camera.projection(viewport));
        let tiles = if self.ground.has_vectors() {
            let tiles = cover(&mut self.tiles, &projection, MAX_TILE_ZOOM, |_| true);
            let wanted = wanted(&projection, MAX_TILE_ZOOM);
            for id in &wanted {
                // Overview tiles are not drawn, but would be loaded again right away if dropped.
                self.tiles.promote(id);
            }
            self.forget_old_tiles(wanted.len() + tiles.len());
            tiles
        } else {
            Vec::new()
        };
        let images = if self.ground.has_imagery() {
            self.imagery.cover(&projection)
        } else {
            Vec::new()
        };
        let shades = if self.shows_hills() {
            self.shading.cover(&projection)
        } else {
            Vec::new()
        };
        let zoom = camera.zoom as f32;
        let pins = self.placed_pins(&projection);
        let scene = Scene {
            tiles: &tiles,
            pins: &pins,
            viewport,
            zoom,
            theme: &self.theme,
            seconds,
        };
        let (instances, animating) = self.placer.place(&scene, &mut self.typesetter);
        let routes = self
            .route_painter
            .draw(&self.routes, &projection, &self.theme);
        let mut paints = paints(&self.theme, zoom);
        let raise = ((zoom - RAISE_FROM) / (RAISED_AT - RAISE_FROM)).clamp(0.0, 1.0);
        if raise > 0.0 {
            // Raised buildings are drawn on their own, above everything on the ground.
            paints.retain(|(kind, _)| !matches!(kind, Kind::Building | Kind::BuildingEdge));
        }
        if self.ground == Ground::Hybrid {
            // Over imagery only what cannot be seen on it is drawn.
            paints.retain(|(kind, _)| {
                matches!(
                    kind,
                    Kind::Road(..) | Kind::Ferry | Kind::RegionBoundary | Kind::CountryBoundary
                )
            });
            for (_, paint) in &mut paints {
                paint.color[3] *= HYBRID_ROADS;
            }
        }
        let dark = if self.theme.dark { 0.75 } else { 1.0 };
        let frame = Frame {
            theme: Arc::clone(&self.theme),
            paints,
            projection,
            tiles,
            images,
            shades,
            // Hills matter less in streets.
            shade_opacity: dark * (1.0 - 0.6 * ((zoom - 14.0) / 3.0).clamp(0.0, 1.0)),
            raise: if self.ground.has_vectors() {
                raise
            } else {
                0.0
            },
            routes,
            instances,
            atlas: self.atlas.clone(),
        };
        (frame, animating)
    }

    #[cfg(test)]
    fn drawn_tiles(&mut self, camera: &Camera, viewport: Viewport) -> Vec<DrawnTile> {
        let projection = Arc::new(camera.projection(viewport));
        cover(&mut self.tiles, &projection, MAX_TILE_ZOOM, |_| true)
    }
}

/// Pictures laid over the ground, such as imagery or hill shading.
struct ImageLayer {
    images: LruCache<TileId, Arc<ImageTile>>,
    /// Size of all pictures in memory.
    bytes: usize,
    /// The deepest zoom level the service has.
    deepest: u8,
}

impl ImageLayer {
    fn new(deepest: u8) -> Self {
        Self {
            images: LruCache::unbounded(),
            bytes: 0,
            deepest,
        }
    }

    fn insert(&mut self, id: TileId, image: Arc<ImageTile>) {
        self.bytes += image.pixels.len();
        if let Some(replaced) = self.images.put(id, image) {
            self.bytes -= replaced.pixels.len();
        }
    }

    fn missing(&self, projection: &Projection) -> Vec<TileId> {
        let mut wanted = wanted(projection, self.deepest);
        wanted.retain(|id| !self.images.contains(id));
        wanted
    }

    /// The pictures to draw, using coarser ones where some are missing.
    fn cover(&mut self, projection: &Arc<Projection>) -> Vec<DrawnTile<ImageTile>> {
        let usable = |image: &ImageTile| !image.is_empty();
        let drawn = cover(&mut self.images, projection, self.deepest, usable);
        let wanted = wanted(projection, self.deepest);
        for id in &wanted {
            self.images.promote(id);
        }
        let keep = wanted.len() + drawn.len();
        while self.bytes > IMAGE_BUDGET && self.images.len() > keep {
            match self.images.pop_lru() {
                Some((_, image)) => self.bytes -= image.pixels.len(),
                None => break,
            }
        }
        drawn
    }
}

/// Every tile that is useful for this view, most important first.
fn wanted(projection: &Projection, deepest: u8) -> Vec<TileId> {
    let visible = projection.visible_tiles(deepest);
    // Coarser tiles fill the gaps while zooming out or moving quickly.
    let overview = visible.iter().filter_map(|tile| {
        let id = tile.id;
        (id.z >= 3).then(|| TileId::new(id.z - 3, id.x >> 3, id.y >> 3))
    });
    let mut wanted: Vec<TileId> = Vec::new();
    for id in visible.iter().map(|tile| tile.id).chain(overview) {
        if !wanted.contains(&id) {
            wanted.push(id);
        }
    }
    wanted
}

/// The loaded tiles that cover the view, using finer or coarser ones where tiles are missing.
fn cover<T>(
    loaded: &mut LruCache<TileId, Arc<T>>,
    projection: &Arc<Projection>,
    deepest: u8,
    usable: impl Fn(&T) -> bool,
) -> Vec<DrawnTile<T>> {
    const WHOLE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
    let mut drawn = Vec::new();
    for tile in projection.visible_tiles(deepest) {
        let mut add = |id: TileId, data: Arc<T>, clip| {
            let tile = UnwrappedTile { id, ..tile };
            drawn.push(DrawnTile::new(tile, data, clip, projection));
        };
        let mut get = |id: &TileId| loaded.get(id).filter(|data| usable(data)).cloned();
        if let Some(data) = get(&tile.id) {
            add(tile.id, data, WHOLE);
            continue;
        }
        // Until the right tile arrives, show finer ones or part of a coarser one.
        let children: Vec<_> = tile
            .id
            .children()
            .iter()
            .map(|child| (*child, get(child)))
            .collect();
        if children.iter().all(|(_, data)| data.is_some()) {
            for (child, data) in children {
                add(child, data.expect("checked above"), WHOLE);
            }
            continue;
        }
        let mut ancestor = tile.id.parent();
        while let Some(id) = ancestor {
            if let (Some(data), Some((x, y, size))) = (get(&id), tile.id.within(id)) {
                let clip = [x, y, x + size, y + size].map(|v| v as f32);
                add(id, data, clip);
                break;
            }
            ancestor = id.parent();
        }
    }
    drawn
}

#[cfg(test)]
mod tests {
    use super::*;
    use rhumb_geo::LonLat;
    use rhumb_tiles::{Feature, Geometry, Layer};

    const VIEW: Viewport = Viewport {
        width: 900.0,
        height: 600.0,
    };

    fn city(name: &str) -> TileData {
        let geometry = Geometry::Points(vec![[0.5, 0.5]]);
        let layer = Layer {
            name: "place".into(),
            features: vec![Feature::new(
                geometry,
                [("class", "village"), ("name", name)],
            )],
        };
        TileData::new(
            14,
            &VectorTile {
                layers: vec![layer],
            },
            "en",
        )
    }

    #[test]
    fn a_coarser_tile_stands_in_for_missing_ones() {
        let camera = Camera::new(LonLat::new(13.4, 52.5), 12.0);
        let mut map = Map::new(Theme::daylight());
        let missing = map.missing_tiles(&camera, VIEW);
        assert!(missing.iter().any(|id| id.z == 12) && missing.iter().any(|id| id.z == 9));

        let coarse = missing.iter().copied().find(|id| id.z == 9).unwrap();
        map.insert_tile(coarse, city("Coarse"));
        let drawn = map.drawn_tiles(&camera, VIEW);
        assert!(!drawn.is_empty());
        for tile in &drawn {
            let [left, top, right, bottom] = tile.clip;
            assert!((right - left - 0.125).abs() < 1e-6 && (bottom - top - 0.125).abs() < 1e-6);
        }

        map.insert_tile(missing[0], city("Fine"));
        let drawn = map.drawn_tiles(&camera, VIEW);
        assert_eq!(drawn[0].clip, [0.0, 0.0, 1.0, 1.0]);
        assert!(!map.missing_tiles(&camera, VIEW).contains(&missing[0]));
    }

    #[test]
    fn imagery_is_loaded_only_when_shown_and_gaps_are_filled() {
        let camera = Camera::new(LonLat::new(13.4, 52.5), 16.0);
        let mut map = Map::new(Theme::daylight());
        assert!(map.missing_images(&camera, VIEW).is_empty());

        map.set_ground(Ground::Satellite);
        assert!(map.missing_tiles(&camera, VIEW).is_empty());
        let missing = map.missing_images(&camera, VIEW);
        // Imagery shows nothing new after level 14, so it is only enlarged.
        assert!(missing.iter().all(|id| id.z <= 14));
        assert!(missing.iter().any(|id| id.z == 14));

        let coarse = missing.iter().copied().find(|id| id.z == 11).unwrap();
        map.insert_image(coarse, ImageTile::new(1, 1, vec![9, 9, 9, 255]));
        // A tile the service does not have is not drawn, so the coarse one shows instead.
        map.insert_image(missing[0], ImageTile::empty());
        let (frame, _) = map.frame(&camera, VIEW, f32::INFINITY);
        assert!(frame.tiles.is_empty());
        assert!(!frame.images.is_empty());
        assert!(
            frame
                .images
                .iter()
                .all(|image| image.data.pixels == [9, 9, 9, 255])
        );

        map.set_ground(Ground::Hybrid);
        assert!(!map.missing_tiles(&camera, VIEW).is_empty());
        let (frame, _) = map.frame(&camera, VIEW, f32::INFINITY);
        assert!(!frame.paints.is_empty());
        assert!(
            frame
                .paints
                .iter()
                .all(|(kind, _)| !matches!(kind, Kind::Water | Kind::Building))
        );
    }

    #[test]
    fn projecting_a_tile_can_be_undone() {
        let mut camera = Camera::new(LonLat::new(13.4, 52.5), 12.3);
        camera.bearing = 0.7;
        camera.pitch = 0.6;
        let projection = Arc::new(camera.projection(VIEW));
        let tile = projection.visible_tiles(14)[0];
        let data = Arc::new(city("Any"));
        let drawn = DrawnTile::new(tile, data, [0.0, 0.0, 1.0, 1.0], &projection);
        let at = drawn.project([0.25, 0.75]).unwrap();
        let back = drawn.unproject(at).unwrap();
        assert!((back[0] - 0.25).abs() < 1e-3 && (back[1] - 0.75).abs() < 1e-3);
        let expected = camera
            .world_to_screen(drawn.to_world([0.25, 0.75]), VIEW)
            .unwrap();
        assert!((expected.as_vec2() - at).length() < 0.01);
    }

    #[test]
    fn places_and_pins_can_be_clicked() {
        let camera = Camera::new(LonLat::new(13.4, 52.5), 12.0);
        let mut map = Map::new(Theme::daylight());
        map.insert_tile(TileId::new(0, 0, 0), city("Middle"));
        let middle = World::new(0.5, 0.5);
        let camera = Camera {
            centre: middle,
            ..camera
        };
        let (x, y) = (VIEW.width as f32 / 2.0, VIEW.height as f32 / 2.0);
        map.frame(&camera, VIEW, f32::INFINITY);
        let Some(Hit::Place(place)) = map.hit(x, y - 8.0) else {
            panic!("expected a place");
        };
        assert_eq!((&*place.name, place.is_area), ("Middle", true));
        assert_eq!(map.hit(x + 300.0, y), None);

        let pin = |selected| Pin {
            position: middle,
            label: None,
            selected,
            tint: None,
        };
        map.set_pins(vec![pin(false), pin(true)]);
        map.frame(&camera, VIEW, f32::INFINITY);
        assert_eq!(map.hit(x, y - 20.0), Some(Hit::Pin(1)));
        assert_eq!(map.hit(x, y + 5.0), Some(Hit::Pin(0)));
    }

    #[test]
    fn buildings_rise_when_zoomed_in() {
        let mut map = Map::new(Theme::daylight());
        let camera = |zoom| Camera::new(LonLat::new(13.4, 52.5), zoom);
        let has_flat_buildings =
            |frame: &Frame| frame.paints.iter().any(|(kind, _)| *kind == Kind::Building);
        let (frame, _) = map.frame(&camera(14.5), VIEW, f32::INFINITY);
        assert!(frame.raise == 0.0 && has_flat_buildings(&frame));
        let (frame, _) = map.frame(&camera(15.5), VIEW, f32::INFINITY);
        assert!((frame.raise - 0.5).abs() < 1e-6 && !has_flat_buildings(&frame));
    }

    #[test]
    fn hills_are_shaded_on_the_map_only() {
        let camera = Camera::new(LonLat::new(10.0, 46.5), 13.0);
        let mut map = Map::new(Theme::daylight());
        assert!(map.missing_shades(&camera, VIEW).is_empty());
        map.set_hill_shading(true);
        let missing = map.missing_shades(&camera, VIEW);
        assert!(!missing.is_empty() && missing.iter().all(|id| id.z <= 12));
        map.insert_shade(missing[0], ImageTile::new(1, 1, vec![0, 0, 0, 90]));
        let (frame, _) = map.frame(&camera, VIEW, f32::INFINITY);
        assert!(!frame.shades.is_empty());
        map.set_ground(Ground::Hybrid);
        assert!(map.missing_shades(&camera, VIEW).is_empty());
    }

    #[test]
    fn the_hidden_side_of_the_globe_has_no_pins() {
        let mut map = Map::new(Theme::daylight());
        let camera = Camera::new(LonLat::new(0.0, 0.0), 2.0);
        let pin = |lon| Pin {
            position: LonLat::new(lon, 0.0).to_world(),
            label: None,
            selected: false,
            tint: None,
        };
        map.set_pins(vec![pin(10.0), pin(180.0)]);
        let pins = map.placed_pins(&camera.projection(VIEW));
        assert_eq!(pins.iter().map(|pin| pin.index).collect::<Vec<_>>(), [0]);
    }

    #[test]
    fn names_are_found_by_their_words() {
        let mut map = Map::new(Theme::daylight());
        map.insert_tile(TileId::new(0, 0, 0), city("São Paulo"));
        map.insert_tile(TileId::new(1, 0, 0), city("São Paulo"));
        let names = |text: &str| map.find(text, 5).len();
        assert_eq!(names("são"), 2);
        assert_eq!(names("PAU"), 2);
        assert_eq!(names("aulo"), 0);
        assert_eq!(names(" "), 0);
        assert_eq!(map.find("são", 1).len(), 1);
    }

    #[test]
    fn old_tiles_make_room_for_new_ones() {
        let camera = Camera::new(LonLat::new(13.4, 52.5), 12.0);
        let mut map = Map::new(Theme::daylight());
        let big = |map: &mut Map, id| {
            let mut tile = city("Big");
            tile.bytes = MEMORY_BUDGET / 4;
            map.insert_tile(id, tile);
        };
        for x in 0..20 {
            big(&mut map, TileId::new(14, x, 0));
        }
        let visible = map.missing_tiles(&camera, VIEW);
        for id in &visible {
            big(&mut map, *id);
        }
        map.frame(&camera, VIEW, 1.0);
        // Everything that is needed stays, even when it is more than the budget allows.
        assert!(map.missing_tiles(&camera, VIEW).is_empty());
        assert!(!map.tiles.contains(&TileId::new(14, 0, 0)));
        assert_eq!(map.bytes, map.tiles.len() * (MEMORY_BUDGET / 4));
    }

    #[test]
    fn labels_fade_in() {
        let camera = Camera::new(LonLat::new(13.4, 52.5), 12.0);
        let mut map = Map::new(Theme::daylight());
        let id = map.missing_tiles(&camera, VIEW)[0];
        map.insert_tile(id, city("Town"));
        let (frame, animating) = map.frame(&camera, VIEW, 0.01);
        assert!(!frame.instances.is_empty() && animating);
        let (_, animating) = map.frame(&camera, VIEW, 1.0);
        assert!(!animating);
    }
}
