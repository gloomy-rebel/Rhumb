use crate::World;

/// A tile of the world pyramid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TileId {
    pub z: u8,
    pub x: u32,
    pub y: u32,
}

impl TileId {
    pub const fn new(z: u8, x: u32, y: u32) -> Self {
        Self { z, x, y }
    }

    pub fn parent(self) -> Option<Self> {
        (self.z > 0).then(|| Self::new(self.z - 1, self.x / 2, self.y / 2))
    }

    pub fn children(self) -> [Self; 4] {
        let (z, x, y) = (self.z + 1, self.x * 2, self.y * 2);
        [
            Self::new(z, x, y),
            Self::new(z, x + 1, y),
            Self::new(z, x, y + 1),
            Self::new(z, x + 1, y + 1),
        ]
    }

    /// Every tile from level 0 to `deepest` that shows part of the area between two opposite
    /// corners, coarsest first. Corners may lie in a neighbouring copy of the world.
    pub fn covering(a: World, b: World, deepest: u8) -> Vec<Self> {
        let mut found = Vec::new();
        for z in 0..=deepest {
            let ([first, last], [top, bottom]) = span(a, b, z);
            let count = 1i64 << z;
            let mut columns: Vec<u32> =
                (first..=last).map(|x| x.rem_euclid(count) as u32).collect();
            columns.sort_unstable();
            for y in top..=bottom {
                for &x in &columns {
                    found.push(Self::new(z, x, y as u32));
                }
            }
        }
        found
    }

    /// How many tiles [`TileId::covering`] would list, without listing them.
    pub fn count_covering(a: World, b: World, deepest: u8) -> u64 {
        (0..=deepest)
            .map(|z| {
                let ([first, last], [top, bottom]) = span(a, b, z);
                ((last - first + 1) * (bottom - top + 1)) as u64
            })
            .sum()
    }

    /// Where this tile lies inside `ancestor`, as `(x, y, size)` fractions of the ancestor.
    pub fn within(self, ancestor: Self) -> Option<(f64, f64, f64)> {
        let levels = self.z.checked_sub(ancestor.z)?;
        if self.x >> levels != ancestor.x || self.y >> levels != ancestor.y {
            return None;
        }
        let size = 1.0 / f64::from(1u32 << levels);
        let offset = |child: u32, parent: u32| f64::from(child - (parent << levels)) * size;
        Some((offset(self.x, ancestor.x), offset(self.y, ancestor.y), size))
    }
}

/// The first and last column and row of the tiles at level `z` between two corners.
/// Columns may lie in a neighbouring copy of the world; rows are clamped to the world.
fn span(a: World, b: World, z: u8) -> ([i64; 2], [i64; 2]) {
    let count = 1i64 << z;
    let tiles = count as f64;
    let column = |x: f64| (x * tiles).floor() as i64;
    let row = |y: f64| ((y * tiles).floor() as i64).clamp(0, count - 1);
    let first = column(a.x.min(b.x));
    // An area wider than the world covers every column once.
    let last = column(a.x.max(b.x)).min(first + count - 1);
    ([first, last], [row(a.y.min(b.y)), row(a.y.max(b.y))])
}

/// A tile together with the copy of the world it is drawn in.
///
/// The map repeats east and west, so the same tile can appear more than once when zoomed out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct UnwrappedTile {
    pub id: TileId,
    /// `0` for the main world, `1` for the copy to its east, and so on.
    pub wrap: i32,
}

impl UnwrappedTile {
    /// Top-left corner in world coordinates.
    pub fn origin(self) -> World {
        let size = self.size();
        World::new(
            f64::from(self.wrap) + f64::from(self.id.x) * size,
            f64::from(self.id.y) * size,
        )
    }

    /// Edge length in world coordinates.
    pub fn size(self) -> f64 {
        1.0 / f64::from(1u32 << self.id.z)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_area_is_covered_at_every_level() {
        let tiles = TileId::covering(World::new(0.26, 0.26), World::new(0.24, 0.24), 3);
        assert_eq!(
            tiles,
            [
                TileId::new(0, 0, 0),
                TileId::new(1, 0, 0),
                TileId::new(2, 0, 0),
                TileId::new(2, 1, 0),
                TileId::new(2, 0, 1),
                TileId::new(2, 1, 1),
                TileId::new(3, 1, 1),
                TileId::new(3, 2, 1),
                TileId::new(3, 1, 2),
                TileId::new(3, 2, 2),
            ]
        );
        // Across the date line, the columns on both sides are used.
        let tiles = TileId::covering(World::new(-0.01, 0.5), World::new(0.01, 0.5), 2);
        let deepest: Vec<_> = tiles.iter().filter(|tile| tile.z == 2).collect();
        assert_eq!(deepest, [&TileId::new(2, 0, 2), &TileId::new(2, 3, 2)]);

        for (a, b) in [
            (World::new(0.26, 0.26), World::new(0.24, 0.24)),
            (World::new(-0.01, 0.5), World::new(0.01, 0.5)),
            (World::new(-2.0, -1.0), World::new(3.0, 2.0)),
        ] {
            let listed = TileId::covering(a, b, 6).len() as u64;
            assert_eq!(TileId::count_covering(a, b, 6), listed);
        }
        // The whole world, counted without being listed.
        let world = TileId::count_covering(World::new(0.0, 0.0), World::new(1.0, 1.0), 14);
        assert_eq!(world, (0..=14).map(|z| 1u64 << (2 * z)).sum::<u64>());
    }

    #[test]
    fn children_know_their_parent() {
        let tile = TileId::new(5, 17, 10);
        for child in tile.children() {
            assert_eq!(child.parent(), Some(tile));
        }
    }

    #[test]
    fn position_within_an_ancestor() {
        let ancestor = TileId::new(1, 1, 0);
        assert_eq!(
            TileId::new(3, 5, 3).within(ancestor),
            Some((0.25, 0.75, 0.25))
        );
        assert_eq!(TileId::new(3, 0, 0).within(ancestor), None);
        assert_eq!(ancestor.within(TileId::new(3, 0, 0)), None);
    }
}
