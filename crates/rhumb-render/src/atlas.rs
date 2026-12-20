//! One texture that holds every letter and icon as a distance field.
//!
//! Distance fields stay sharp when scaled and rotated, and give text its outline for free.

use etagere::{BucketedAtlasAllocator, size2};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

pub(crate) const ATLAS_SIZE: u32 = 2048;
/// How far, in atlas pixels, distances are recorded around a shape.
pub(crate) const SPREAD: f32 = 6.0;
const PADDING: usize = SPREAD as usize + 1;

/// A coverage mask, one byte per pixel.
#[derive(Debug, Clone)]
pub(crate) struct Mask {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}

/// Where a shape is stored. Includes the margin around the shape.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Slot {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// The margin added on each side of a shape, in atlas pixels.
pub(crate) const MARGIN: f32 = PADDING as f32;

pub(crate) struct Atlas {
    allocator: BucketedAtlasAllocator,
    pixels: Vec<u8>,
    /// Areas written since the atlas was last cleared, oldest first.
    written: Vec<Slot>,
    generation: u64,
}

impl Atlas {
    pub fn new() -> Self {
        let size = ATLAS_SIZE as i32;
        Self {
            allocator: BucketedAtlasAllocator::new(size2(size, size)),
            pixels: vec![0; (ATLAS_SIZE * ATLAS_SIZE) as usize],
            written: Vec::new(),
            generation: 0,
        }
    }

    /// Stores a shape, or returns `None` when there is no room left.
    pub fn insert(&mut self, mask: &Mask) -> Option<Slot> {
        let field = distance_field(mask);
        let (width, height) = (field.width as i32, field.height as i32);
        let place = self.allocator.allocate(size2(width, height))?.rectangle.min;
        let slot = Slot {
            x: place.x as u32,
            y: place.y as u32,
            width: width as u32,
            height: height as u32,
        };
        for (row, line) in field.data.chunks(field.width).enumerate() {
            let start = (slot.y as usize + row) * ATLAS_SIZE as usize + slot.x as usize;
            self.pixels[start..start + line.len()].copy_from_slice(line);
        }
        self.written.push(slot);
        Some(slot)
    }

    pub fn clear(&mut self) {
        self.allocator.clear();
        self.written.clear();
        self.generation += 1;
    }

    /// Changes whenever earlier slots become invalid.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Areas written after the first `seen` ones.
    pub fn written_since(&self, seen: usize) -> &[Slot] {
        self.written.get(seen..).unwrap_or_default()
    }

    pub fn copy_out(&self, slot: Slot) -> Vec<u8> {
        (slot.y..slot.y + slot.height)
            .flat_map(|y| {
                let start = (y * ATLAS_SIZE + slot.x) as usize;
                self.pixels[start..start + slot.width as usize]
                    .iter()
                    .copied()
            })
            .collect()
    }
}

/// An atlas that is filled by the map and read by the renderer.
#[derive(Clone)]
pub(crate) struct SharedAtlas(Arc<Mutex<Atlas>>);

impl SharedAtlas {
    pub fn new() -> Self {
        Self(Arc::new(Mutex::new(Atlas::new())))
    }

    pub fn lock(&self) -> MutexGuard<'_, Atlas> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl std::fmt::Debug for SharedAtlas {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SharedAtlas")
    }
}

/// Converts coverage to signed distances, where 128 is the edge and larger is inside.
fn distance_field(mask: &Mask) -> Mask {
    const FAR: f32 = 1e10;
    let width = mask.width + 2 * PADDING;
    let height = mask.height + 2 * PADDING;
    let mut outside = vec![FAR; width * height];
    let mut inside = vec![0.0; width * height];
    for y in 0..mask.height {
        for x in 0..mask.width {
            let coverage = f32::from(mask.data[y * mask.width + x]) / 255.0;
            let at = (y + PADDING) * width + x + PADDING;
            if coverage >= 1.0 {
                outside[at] = 0.0;
                inside[at] = FAR;
            } else if coverage > 0.0 {
                // A partly covered pixel has the edge running through it.
                let offset = 0.5 - coverage;
                outside[at] = offset.max(0.0).powi(2);
                inside[at] = (-offset).max(0.0).powi(2);
            }
        }
    }
    squared_distances(&mut outside, width, height);
    squared_distances(&mut inside, width, height);
    let data = outside
        .iter()
        .zip(&inside)
        .map(|(outside, inside)| {
            let distance = inside.sqrt() - outside.sqrt();
            (127.5 + distance / SPREAD * 127.5)
                .round()
                .clamp(0.0, 255.0) as u8
        })
        .collect();
    Mask {
        width,
        height,
        data,
    }
}

/// Exact Euclidean distance transform by Felzenszwalb and Huttenlocher.
fn squared_distances(grid: &mut [f32], width: usize, height: usize) {
    let mut line = vec![0.0; width.max(height)];
    let mut scratch = Scratch::new(width.max(height));
    for x in 0..width {
        for y in 0..height {
            line[y] = grid[y * width + x];
        }
        scratch.transform(&mut line[..height]);
        for y in 0..height {
            grid[y * width + x] = line[y];
        }
    }
    for row in grid.chunks_mut(width) {
        scratch.transform(row);
    }
}

struct Scratch {
    source: Vec<f32>,
    parabolas: Vec<usize>,
    bounds: Vec<f32>,
}

impl Scratch {
    fn new(size: usize) -> Self {
        Self {
            source: vec![0.0; size],
            parabolas: vec![0; size],
            bounds: vec![0.0; size + 1],
        }
    }

    fn transform(&mut self, line: &mut [f32]) {
        let n = line.len();
        self.source[..n].copy_from_slice(line);
        let source = &self.source;
        let (parabolas, bounds) = (&mut self.parabolas, &mut self.bounds);
        let height = |at: usize| source[at] + (at * at) as f32;

        let mut last = 0;
        parabolas[0] = 0;
        bounds[0] = f32::NEG_INFINITY;
        bounds[1] = f32::INFINITY;
        for at in 1..n {
            loop {
                let other = parabolas[last];
                let cross = (height(at) - height(other)) / (2 * (at - other)) as f32;
                if last == 0 && cross == f32::NEG_INFINITY || cross > bounds[last] {
                    last += 1;
                    parabolas[last] = at;
                    bounds[last] = cross;
                    bounds[last + 1] = f32::INFINITY;
                    break;
                }
                last -= 1;
            }
        }
        let mut current = 0;
        for (at, value) in line.iter_mut().enumerate() {
            while bounds[current + 1] < at as f32 {
                current += 1;
            }
            let other = parabolas[current];
            let offset = at as f32 - other as f32;
            *value = source[other] + offset * offset;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distances_grow_away_from_the_edge() {
        let field = distance_field(&Mask {
            width: 10,
            height: 10,
            data: vec![255; 100],
        });
        let middle = field.height / 2 * field.width;
        let row = &field.data[middle..middle + field.width];
        assert!(row[0] < 20, "{row:?}");
        assert!(row[field.width / 2] > 220, "{row:?}");
        assert!(row[PADDING] > 128 && row[PADDING - 1] < 128, "{row:?}");
        assert!(row[..field.width / 2].is_sorted());
    }

    #[test]
    fn shapes_are_kept_apart() {
        let mut atlas = Atlas::new();
        let mask = |value| Mask {
            width: 20,
            height: 12,
            data: vec![value; 240],
        };
        let full = atlas.insert(&mask(255)).unwrap();
        let empty = atlas.insert(&mask(0)).unwrap();
        assert_ne!((full.x, full.y), (empty.x, empty.y));
        assert!(atlas.copy_out(full).contains(&255));
        assert!(atlas.copy_out(empty).iter().all(|value| *value == 0));
        assert_eq!(atlas.written_since(1), [empty]);
    }
}
