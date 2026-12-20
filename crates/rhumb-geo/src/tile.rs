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
