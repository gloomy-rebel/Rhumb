//! Decides which labels fit on the screen and where their letters go.

use crate::atlas::{ATLAS_SIZE, Slot};
use crate::label::{Label, LabelKind, Look, Placement};
use crate::map::DrawnTile;
use crate::style::ramp;
use crate::text::{RASTER_SIZE, ShapedText, TextStyle, Typesetter};
use crate::theme::{Color, Theme};
use bytemuck::{Pod, Zeroable};
use glam::Vec2;
use rhumb_geo::{Viewport, World};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

/// Names are left out where the globe turns further than this from the camera.
const MIN_FACING: f64 = 0.35;
/// Seconds a label takes to appear or disappear.
const FADE: f32 = 0.18;
/// New labels laid out per frame, so that a busy view does not cause a stutter.
const NEW_PER_FRAME: usize = 40;
/// Labels considered per frame, most important first.
const MAX_CANDIDATES: usize = 1800;
/// How far outside the view labels are still placed, to keep them steady while panning.
const MARGIN: f32 = 120.0;
const HALO: f32 = 1.5;
/// Height of the pin that marks the chosen place.
const PIN_HEIGHT: f32 = 40.0;
/// Width of the dots that mark other places.
const DOT: f32 = 17.0;

/// A rotated rectangle that shows a letter, an icon or a plain rounded box.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub(crate) struct Instance {
    centre: [f32; 2],
    /// Direction of the text, as a unit vector.
    axis: [f32; 2],
    /// Top-left corner relative to the centre, before rotation.
    offset: [f32; 2],
    size: [f32; 2],
    /// Position and size in the atlas, as fractions. Zero for boxes.
    uv: [f32; 4],
    color: [f32; 4],
    border: [f32; 4],
    /// Growth or border width, pixels per atlas pixel, corner radius, unused.
    shape: [f32; 4],
}

#[derive(Default)]
pub(crate) struct Placer {
    fades: HashMap<u64, Fade>,
    grid: Grid,
    targets: Vec<(Rect, Target)>,
}

/// Something on the screen that can be clicked.
#[derive(Debug, Clone)]
pub(crate) enum Target {
    /// The pin with this number.
    Pin(usize),
    Label {
        text: Arc<str>,
        kind: LabelKind,
        at: World,
    },
}

/// A pin and where its tip is on the screen.
pub(crate) struct PlacedPin {
    pub index: usize,
    pub tip: Vec2,
    pub label: Option<Arc<str>>,
    pub selected: bool,
    pub tint: Option<Color>,
}

#[derive(Default)]
struct Fade {
    opacity: f32,
    shown: bool,
    seen: bool,
}

/// What the placer needs to know about the current frame.
pub(crate) struct Scene<'a> {
    pub tiles: &'a [DrawnTile],
    pub pins: &'a [PlacedPin],
    pub viewport: Viewport,
    pub zoom: f32,
    pub theme: &'a Theme,
    /// Time since the last frame, or infinity to skip animations.
    pub seconds: f32,
}

struct Candidate<'a> {
    label: &'a Label,
    look: Look,
    tile: &'a DrawnTile,
    priority: u32,
}

/// A label that has found its place.
struct Spot {
    key: u64,
    at: Vec2,
    world: World,
    boxes: Vec<Rect>,
    letters: Letters,
}

enum Letters {
    Straight,
    /// Position and direction of each letter.
    Along(Vec<(Vec2, Vec2)>),
}

impl Placer {
    /// Returns what to draw and whether labels are still changing.
    pub fn place(&mut self, scene: &Scene, type_: &mut Typesetter) -> (Vec<Instance>, bool) {
        let mut candidates = candidates(scene);
        candidates.sort_by_key(|candidate| candidate.priority);
        candidates.truncate(MAX_CANDIDATES);

        self.grid.reset(scene.viewport);
        self.targets.clear();
        let pins = self.place_pins(scene, type_);
        let mut placed_names: HashMap<(&str, bool), Vec<Vec2>> = HashMap::new();
        let mut budget = if scene.seconds.is_finite() {
            NEW_PER_FRAME
        } else {
            usize::MAX
        };
        let mut unfinished = false;
        let mut instances = Vec::new();

        for candidate in &candidates {
            let Candidate { label, look, .. } = candidate;
            let text = match type_.cached(&label.text, look.style) {
                Some(text) => text,
                None if budget > 0 => {
                    budget -= 1;
                    type_.shape(&label.text, look.style)
                }
                None => {
                    unfinished = true;
                    continue;
                }
            };

            let spacing = spacing(label.kind);
            let name = (&*label.text, label.kind == LabelKind::Shield);
            for spot in spots(candidate, &text, scene.zoom) {
                let repeated = placed_names.get(&name).is_some_and(|others| {
                    others.iter().any(|other| other.distance(spot.at) < spacing)
                });
                let [main, rest @ ..] = spot.boxes.as_slice() else {
                    continue;
                };
                let fits = !repeated && self.grid.is_free(main);
                if fits {
                    self.grid.add(*main);
                    placed_names.entry(name).or_default().push(spot.at);
                }
                // A symbol may be shown without its name when only the name is in the way.
                let name_fits = fits && rest.iter().all(|part| self.grid.is_free(part));
                if name_fits {
                    rest.iter().for_each(|part| self.grid.add(*part));
                }
                if fits && label.kind.describe().is_some() {
                    let parts = if name_fits {
                        &spot.boxes[..]
                    } else {
                        &spot.boxes[..1]
                    };
                    for part in parts {
                        let target = Target::Label {
                            text: Arc::clone(&label.text),
                            kind: label.kind,
                            at: spot.world,
                        };
                        self.targets.push((*part, target));
                    }
                }
                let opacity = self.fade(spot.key, fits, scene.seconds);
                let name_opacity = if rest.is_empty() {
                    opacity
                } else {
                    self.fade(!spot.key, name_fits, scene.seconds)
                };
                if opacity > 0.0 {
                    draw(
                        &mut instances,
                        candidate,
                        &text,
                        &spot,
                        [opacity, name_opacity],
                        scene,
                        type_,
                    );
                }
            }
        }

        instances.extend(pins);
        self.fades.retain(|_, fade| std::mem::take(&mut fade.seen));
        let fading = self.fades.values().any(|fade| {
            let goal = if fade.shown { 1.0 } else { 0.0 };
            fade.opacity != goal
        });
        (instances, unfinished || fading)
    }

    /// What can be clicked at a point on the screen.
    pub fn target_at(&self, at: Vec2) -> Option<&Target> {
        let (_, target) = self.targets.iter().find(|(area, _)| area.contains(at))?;
        Some(target)
    }

    /// Reserves space for the pins and returns what to draw on top of everything else.
    fn place_pins(&mut self, scene: &Scene, type_: &mut Typesetter) -> Vec<Instance> {
        let c = &scene.theme.colors;
        let mut out = Vec::new();
        // The chosen pin is drawn last, but is the first to be clicked.
        for pin in scene.pins.iter().filter(|pin| !pin.selected) {
            let size = Vec2::splat(DOT);
            let area = Rect::around(pin.tip, size + Vec2::splat(4.0));
            self.grid.add(area);
            self.targets.push((area, Target::Pin(pin.index)));
            let fill = pin.tint.unwrap_or(c.pin);
            let [fill, border] = [fill, c.poi_icon].map(|color| color.with_alpha(1.0));
            out.push(Instance::pill(pin.tip, size, fill, border, 2.5));
        }
        for pin in scene.pins.iter().filter(|pin| pin.selected) {
            let middle = pin.tip - Vec2::new(0.0, PIN_HEIGHT / 2.0);
            let area = Rect::around(middle, Vec2::new(PIN_HEIGHT * 0.8, PIN_HEIGHT));
            self.grid.add(area);
            self.targets.insert(0, (area, Target::Pin(pin.index)));
            let artwork = include_str!("../../../assets/icons/map/pin.svg");
            if let Some(slot) = type_.icon("pin", artwork) {
                let scale = PIN_HEIGHT / RASTER_SIZE;
                let size = Vec2::new(slot.width as f32, slot.height as f32) * scale;
                for (color, grow) in [(c.poi_icon, 2.0), (pin.tint.unwrap_or(c.pin), 0.0)] {
                    let color = color.with_alpha(1.0);
                    let offset = -size / 2.0;
                    out.push(Instance::shape(
                        middle,
                        Vec2::X,
                        offset,
                        slot,
                        scale,
                        color,
                        grow,
                    ));
                }
            }
            let eye = pin.tip - Vec2::new(0.0, PIN_HEIGHT * 0.6);
            let white = c.poi_icon.with_alpha(1.0);
            out.push(Instance::pill(eye, Vec2::splat(12.0), white, white, 0.0));

            let Some(name) = &pin.label else {
                continue;
            };
            let size = 13.0;
            let style = TextStyle {
                weight: 650,
                italic: false,
                max_width: 110,
            };
            let text = type_.shape(name, style);
            let below = Vec2::new(0.0, 5.0 + text.height * size / 2.0);
            let space = Vec2::new(text.width, text.height) * size + Vec2::new(8.0, 4.0);
            self.grid.add(Rect::around(pin.tip + below, space));
            for (color, grow) in [(c.halo, HALO + 0.5), (c.label, 0.0)] {
                for glyph in &text.glyphs {
                    out.push(Instance::shape(
                        pin.tip + below,
                        Vec2::X,
                        Vec2::from(glyph.offset) * size,
                        glyph.slot,
                        size / RASTER_SIZE,
                        color.with_alpha(1.0),
                        grow,
                    ));
                }
            }
        }
        out
    }

    fn fade(&mut self, key: u64, shown: bool, seconds: f32) -> f32 {
        let fade = self.fades.entry(key).or_default();
        if fade.seen {
            // Another label with the same identity was handled in this frame.
            return 0.0;
        }
        let change = if shown { seconds } else { -seconds } / FADE;
        fade.opacity = (fade.opacity + change).clamp(0.0, 1.0);
        fade.shown = shown;
        fade.seen = true;
        fade.opacity
    }
}

fn candidates<'a>(scene: &Scene<'a>) -> Vec<Candidate<'a>> {
    let mut found = Vec::new();
    for tile in scene.tiles {
        for label in &tile.data.labels {
            let Some(look) = label.look(scene.zoom, scene.theme) else {
                continue;
            };
            if let Placement::Point(point) = label.place {
                // Names near the edge of the globe would hang over it.
                let shown = tile
                    .project(point)
                    .is_some_and(|at| in_view(at, scene.viewport))
                    && tile.facing(point) > MIN_FACING;
                if !tile.contains(point) || !shown {
                    continue;
                }
            }
            found.push(Candidate {
                label,
                look,
                tile,
                priority: label.priority(),
            });
        }
    }
    found
}

fn in_view(at: Vec2, viewport: Viewport) -> bool {
    (-MARGIN..viewport.width as f32 + MARGIN).contains(&at.x)
        && (-MARGIN..viewport.height as f32 + MARGIN).contains(&at.y)
}

/// Smallest distance between two labels with the same text.
fn spacing(kind: LabelKind) -> f32 {
    match kind {
        LabelKind::Road(_) => 340.0,
        LabelKind::River => 420.0,
        LabelKind::Shield => 240.0,
        LabelKind::Poi(_) | LabelKind::Lake | LabelKind::Nature => 160.0,
        LabelKind::HouseNumber => 0.0,
        _ => 60.0,
    }
}

/// Every place where a label could go.
fn spots(candidate: &Candidate, text: &ShapedText, zoom: f32) -> Vec<Spot> {
    let Candidate {
        label, look, tile, ..
    } = candidate;
    let size = Vec2::new(text.width, text.height) * look.size;
    let key = |at: [f32; 2]| {
        // Towns keep their identity in neighbouring zoom levels, where they may be a little off.
        // Names along a line repeat, so each copy needs its own.
        let steps = match (&label.place, label.kind) {
            (Placement::Line(_), _) | (_, LabelKind::Poi(_) | LabelKind::HouseNumber) => {
                f64::from(1 << 24)
            }
            _ => 512.0,
        };
        let world = tile.to_world(at);
        let mut hasher = DefaultHasher::new();
        (&label.text, label.kind).hash(&mut hasher);
        ((world.x * steps) as i64, (world.y * steps) as i64).hash(&mut hasher);
        hasher.finish()
    };

    match &label.place {
        Placement::Point(point) => {
            let Some(at) = tile.project(*point) else {
                return Vec::new();
            };
            let boxes = match label.kind {
                LabelKind::Poi(_) => {
                    let radius = badge_radius(zoom);
                    let name = at + Vec2::new(0.0, radius + 2.0 + size.y / 2.0);
                    vec![
                        Rect::around(at, Vec2::splat(radius * 2.0 + 4.0)),
                        Rect::around(name, size + Vec2::new(6.0, 0.0)),
                    ]
                }
                LabelKind::City if shows_dot(zoom) => {
                    let middle = at - Vec2::new(0.0, size.y / 2.0);
                    vec![Rect::around(middle, size + Vec2::new(6.0, 8.0))]
                }
                _ => vec![Rect::around(at, size + Vec2::new(10.0, 6.0))],
            };
            vec![Spot {
                key: key(*point),
                at,
                world: tile.to_world(*point),
                boxes,
                letters: Letters::Straight,
            }]
        }
        Placement::Line(line) => {
            // A line that goes behind the globe is not named.
            let Some(points) = line
                .iter()
                .map(|point| tile.project(*point))
                .collect::<Option<Vec<_>>>()
            else {
                return Vec::new();
            };
            let path = Path::new(points.into_iter());
            let is_shield = label.kind == LabelKind::Shield;
            if !is_shield && path.length() < size.x * 1.1 {
                return Vec::new();
            }
            // Fixed places along the line keep names still while the map moves.
            [0.5, 0.25, 0.75, 0.125, 0.375, 0.625, 0.875]
                .into_iter()
                .filter_map(|fraction| {
                    let centre = path.length() * fraction;
                    let (at, _) = path.at(centre)?;
                    let inside = tile.unproject(at)?;
                    if !tile.contains(inside) {
                        return None;
                    }
                    let (letters, boxes) = if is_shield {
                        let rect = Rect::around(at, size + Vec2::new(16.0, 12.0));
                        (Letters::Straight, vec![rect])
                    } else {
                        let letters = along(&path, centre, text, look.size)?;
                        let mut bounds = Rect::around(letters.first()?.0, Vec2::ZERO);
                        for (at, _) in &letters {
                            bounds = bounds.including(*at);
                        }
                        (Letters::Along(letters), vec![bounds.grown(look.size * 0.7)])
                    };
                    Some(Spot {
                        key: key(inside),
                        at,
                        world: tile.to_world(inside),
                        boxes,
                        letters,
                    })
                })
                .collect()
        }
    }
}

/// Puts letters along a path, or gives up where it bends too sharply to read.
fn along(path: &Path, centre: f32, text: &ShapedText, size: f32) -> Option<Vec<(Vec2, Vec2)>> {
    let half = text.width * size / 2.0;
    let (start, _) = path.at(centre - half)?;
    let (end, _) = path.at(centre + half)?;
    let direction = if end.x < start.x { -1.0 } else { 1.0 };
    let mut previous: Option<Vec2> = None;
    text.glyphs
        .iter()
        .map(|glyph| {
            let (at, axis) = path.at(centre + glyph.middle * size * direction)?;
            let axis = axis * direction;
            if previous.is_some_and(|before| before.dot(axis) < 0.88) {
                return None;
            }
            previous = Some(axis);
            Some((at, axis))
        })
        .collect()
}

fn badge_radius(zoom: f32) -> f32 {
    7.0 + 2.5 * ramp(zoom, 14.0, 17.0)
}

/// Cities are marked with a dot while the map is too small to show their streets.
fn shows_dot(zoom: f32) -> bool {
    zoom < 7.5
}

fn draw(
    out: &mut Vec<Instance>,
    candidate: &Candidate,
    text: &ShapedText,
    spot: &Spot,
    [opacity, name_opacity]: [f32; 2],
    scene: &Scene,
    type_: &mut Typesetter,
) {
    let Candidate { label, look, .. } = candidate;
    let c = &scene.theme.colors;
    let mut at = spot.at;
    let mut halo = Some(c.halo);
    match label.kind {
        LabelKind::Poi(symbol) => {
            let radius = badge_radius(scene.zoom);
            let fill = symbol.color(scene.theme).with_alpha(opacity);
            let size = Vec2::splat(radius * 2.0);
            out.push(Instance::pill(
                at,
                size,
                fill,
                c.halo.with_alpha(opacity),
                1.3,
            ));
            let (name, artwork) = symbol.icon();
            if let Some(slot) = type_.icon(name, artwork) {
                let scale = radius * 1.3 / RASTER_SIZE;
                let size = Vec2::new(slot.width as f32, slot.height as f32) * scale;
                let color = c.poi_icon.with_alpha(opacity);
                out.push(Instance::shape(
                    at,
                    Vec2::X,
                    -size / 2.0,
                    slot,
                    scale,
                    color,
                    0.0,
                ));
            }
            at.y += radius + 2.0 + text.height * look.size / 2.0;
        }
        LabelKind::Shield => {
            let size = Vec2::new(text.width * look.size + 8.0, 15.0);
            let fill = c.shield.with_alpha(opacity);
            let border = look.color.mix(c.shield, 0.55).with_alpha(opacity);
            out.push(Instance::pill(at, size, fill, border, 1.0));
            halo = None;
        }
        LabelKind::City if shows_dot(scene.zoom) => {
            let fill = c.halo.with_alpha(opacity);
            let border = look.color.with_alpha(opacity);
            out.push(Instance::pill(at, Vec2::splat(6.0), fill, border, 1.5));
            at.y -= text.height * look.size / 2.0 + 3.0;
        }
        _ => {}
    }
    if name_opacity <= 0.0 {
        return;
    }

    let scale = look.size / RASTER_SIZE;
    // Outlines go first, so that one letter's outline never covers its neighbour.
    let passes: [Option<(Color, f32)>; 2] =
        [halo.map(|color| (color, HALO)), Some((look.color, 0.0))];
    for (color, grow) in passes.into_iter().flatten() {
        for (index, glyph) in text.glyphs.iter().enumerate() {
            let offset = Vec2::from(glyph.offset) * look.size;
            let (centre, axis, offset) = match &spot.letters {
                Letters::Straight => (at, Vec2::X, offset),
                Letters::Along(letters) => {
                    let (centre, axis) = letters[index];
                    let shift = Vec2::new(glyph.middle * look.size, 0.0);
                    (centre, axis, offset - shift)
                }
            };
            let color = color.with_alpha(name_opacity);
            out.push(Instance::shape(
                centre, axis, offset, glyph.slot, scale, color, grow,
            ));
        }
    }
}

impl Instance {
    fn shape(
        centre: Vec2,
        axis: Vec2,
        offset: Vec2,
        slot: Slot,
        scale: f32,
        color: [f32; 4],
        grow: f32,
    ) -> Self {
        let atlas = ATLAS_SIZE as f32;
        Self {
            centre: centre.into(),
            axis: axis.into(),
            offset: offset.into(),
            size: [slot.width as f32 * scale, slot.height as f32 * scale],
            uv: [slot.x, slot.y, slot.width, slot.height].map(|v| v as f32 / atlas),
            color,
            border: [0.0; 4],
            shape: [grow, scale, 0.0, 0.0],
        }
    }

    /// A box with rounded ends, or a circle when it is square.
    fn pill(centre: Vec2, size: Vec2, color: [f32; 4], border: [f32; 4], width: f32) -> Self {
        // Room for the soft edge.
        let outer = size + Vec2::splat(2.0);
        let radius = if size.x == size.y { size.y / 2.0 } else { 4.5 };
        Self {
            centre: centre.into(),
            axis: [1.0, 0.0],
            offset: (-outer / 2.0).into(),
            size: outer.into(),
            uv: [0.0; 4],
            color,
            border,
            shape: [width, 0.0, radius, 0.0],
        }
    }
}

/// A line on the screen that can be measured.
struct Path {
    points: Vec<Vec2>,
    /// Distance from the start to each point.
    distances: Vec<f32>,
}

impl Path {
    fn new(points: impl Iterator<Item = Vec2>) -> Self {
        let points: Vec<_> = points.collect();
        let mut total = 0.0;
        let mut distances = Vec::with_capacity(points.len());
        for (index, point) in points.iter().enumerate() {
            if let Some(previous) = index.checked_sub(1) {
                total += point.distance(points[previous]);
            }
            distances.push(total);
        }
        Self { points, distances }
    }

    fn length(&self) -> f32 {
        self.distances.last().copied().unwrap_or(0.0)
    }

    /// Position and direction at a distance from the start.
    fn at(&self, distance: f32) -> Option<(Vec2, Vec2)> {
        if distance < 0.0 || distance > self.length() {
            return None;
        }
        let end = self
            .distances
            .partition_point(|d| *d <= distance)
            .clamp(1, self.points.len().checked_sub(1)?);
        let (a, b) = (self.points[end - 1], self.points[end]);
        let direction = (b - a).try_normalize()?;
        Some((
            a + direction * (distance - self.distances[end - 1]),
            direction,
        ))
    }
}

#[derive(Debug, Clone, Copy)]
struct Rect {
    min: Vec2,
    max: Vec2,
}

impl Rect {
    fn around(centre: Vec2, size: Vec2) -> Self {
        Self {
            min: centre - size / 2.0,
            max: centre + size / 2.0,
        }
    }

    fn including(self, point: Vec2) -> Self {
        Self {
            min: self.min.min(point),
            max: self.max.max(point),
        }
    }

    fn grown(self, by: f32) -> Self {
        Self {
            min: self.min - by,
            max: self.max + by,
        }
    }

    fn contains(&self, point: Vec2) -> bool {
        self.min.cmple(point).all() && point.cmplt(self.max).all()
    }

    fn overlaps(&self, other: &Self) -> bool {
        self.min.cmplt(other.max).all() && other.min.cmplt(self.max).all()
    }
}

/// Finds overlaps quickly by sorting rectangles into square cells.
#[derive(Default)]
struct Grid {
    cells: Vec<Vec<Rect>>,
    columns: usize,
    rows: usize,
}

impl Grid {
    const CELL: f32 = 64.0;

    fn reset(&mut self, viewport: Viewport) {
        let count = |length: f64| ((length as f32 + 2.0 * MARGIN) / Self::CELL).ceil() as usize + 1;
        self.columns = count(viewport.width);
        self.rows = count(viewport.height);
        self.cells.iter_mut().for_each(Vec::clear);
        self.cells.resize(self.columns * self.rows, Vec::new());
    }

    fn cells_of(&self, rect: &Rect) -> impl Iterator<Item = usize> + use<> {
        let cell = |value: f32, count: usize| {
            (((value + MARGIN) / Self::CELL).max(0.0) as usize).min(count - 1)
        };
        let columns = cell(rect.min.x, self.columns)..=cell(rect.max.x, self.columns);
        let rows = cell(rect.min.y, self.rows)..=cell(rect.max.y, self.rows);
        let width = self.columns;
        rows.flat_map(move |row| columns.clone().map(move |column| row * width + column))
    }

    fn is_free(&self, rect: &Rect) -> bool {
        self.cells_of(rect)
            .all(|cell| self.cells[cell].iter().all(|other| !other.overlaps(rect)))
    }

    fn add(&mut self, rect: Rect) {
        for cell in self.cells_of(&rect) {
            self.cells[cell].push(rect);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlapping_labels_are_refused() {
        let mut grid = Grid::default();
        grid.reset(Viewport::new(800.0, 600.0));
        let first = Rect::around(Vec2::new(100.0, 100.0), Vec2::new(200.0, 20.0));
        assert!(grid.is_free(&first));
        grid.add(first);
        assert!(!grid.is_free(&Rect::around(Vec2::new(190.0, 105.0), Vec2::splat(10.0))));
        assert!(grid.is_free(&Rect::around(Vec2::new(190.0, 125.0), Vec2::splat(10.0))));
        // Far outside the view must not panic.
        assert!(grid.is_free(&Rect::around(Vec2::splat(1e6), Vec2::ONE)));
    }

    #[test]
    fn paths_are_measured_in_pixels() {
        let points = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)].map(Vec2::from);
        let path = Path::new(points.into_iter());
        assert_eq!(path.length(), 20.0);
        assert_eq!(path.at(5.0), Some((Vec2::new(5.0, 0.0), Vec2::X)));
        assert_eq!(path.at(15.0), Some((Vec2::new(10.0, 5.0), Vec2::Y)));
        assert_eq!(path.at(20.0), Some((Vec2::new(10.0, 10.0), Vec2::Y)));
        assert_eq!(path.at(20.1), None);
        assert!(Path::new(std::iter::empty()).at(0.0).is_none());
    }
}
