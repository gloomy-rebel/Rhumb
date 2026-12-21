//! Shades hills from elevation tiles.

use crate::map::ImageTile;
use rhumb_geo::{EQUATOR_METRES, TileId, World};

/// Where the light comes from: the north-west, fairly high up. East, south and up.
const LIGHT: [f32; 3] = [-0.5, -0.5, std::f32::consts::FRAC_1_SQRT_2];
/// The darkest shadow and the brightest highlight.
const MAX_SHADOW: f32 = 0.32;
const MAX_HIGHLIGHT: f32 = 0.2;

/// Turns a tile of elevations in the Terrarium encoding into shading: black where slopes
/// face away from the light and white where they face it, with the strength as opacity.
pub fn shade_terrarium(id: TileId, width: u32, height: u32, rgba: &[u8]) -> ImageTile {
    let (w, h) = (width as usize, height as usize);
    if w < 2 || h < 2 || rgba.len() < w * h * 4 {
        return ImageTile::empty();
    }
    let elevation: Vec<f32> = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| f32::from(p[0]) * 256.0 + f32::from(p[1]) + f32::from(p[2]) / 256.0 - 32768.0)
        .collect();
    let tiles = f64::from(1u32 << id.z);
    // Small zoom levels smooth slopes out, so they are made steeper to stay visible.
    let steeper = (f32::from(12u8.saturating_sub(id.z)) * 0.4).exp2();
    let length = (LIGHT[0] * LIGHT[0] + LIGHT[1] * LIGHT[1] + LIGHT[2] * LIGHT[2]).sqrt();
    let light = LIGHT.map(|v| v / length);

    let mut pixels = vec![0u8; w * h * 4];
    for y in 0..h {
        let world_y = (f64::from(id.y) + (y as f64 + 0.5) / h as f64) / tiles;
        let lat = World::new(0.5, world_y).to_lon_lat().lat.to_radians();
        let metres = (EQUATOR_METRES * lat.cos() / tiles / w as f64) as f32;
        let (up, down) = (y.saturating_sub(1), (y + 1).min(h - 1));
        for x in 0..w {
            let (left, right) = (x.saturating_sub(1), (x + 1).min(w - 1));
            let at = |x: usize, y: usize| elevation[y * w + x];
            let east = (at(right, y) - at(left, y)) / ((right - left) as f32 * metres);
            let south = (at(x, down) - at(x, up)) / ((down - up) as f32 * metres);
            let normal = [-east * steeper, -south * steeper, 1.0];
            let size = (normal[0] * normal[0] + normal[1] * normal[1] + 1.0).sqrt();
            let lit = (normal[0] * light[0] + normal[1] * light[1] + light[2]) / size;
            // Flat ground is left alone.
            let shade = lit - light[2];
            let out = &mut pixels[(y * w + x) * 4..][..4];
            if shade < 0.0 {
                out[3] = ((-shade * 0.8).min(MAX_SHADOW) * 255.0) as u8;
            } else {
                out[..3].fill(255);
                out[3] = ((shade * 0.7).min(MAX_HIGHLIGHT) * 255.0) as u8;
            }
        }
    }
    ImageTile::new(width, height, pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Terrarium tile of a slope that rises towards `rising`, one metre per pixel step.
    fn slope(size: u32, rising: (i32, i32)) -> Vec<u8> {
        let mut out = Vec::new();
        for y in 0..size as i32 {
            for x in 0..size as i32 {
                let metres = 1000 + (x * rising.0 + y * rising.1) * 20;
                let value = metres + 32768;
                out.extend([(value / 256) as u8, (value % 256) as u8, 0, 255]);
            }
        }
        out
    }

    fn middle(tile: &ImageTile) -> [u8; 4] {
        let (w, h) = (tile.width as usize, tile.height as usize);
        let at = (h / 2 * w + w / 2) * 4;
        tile.pixels[at..at + 4].try_into().unwrap()
    }

    #[test]
    fn slopes_facing_the_light_are_bright_and_others_dark() {
        let id = TileId::new(12, 2100, 1400);
        // Rising towards the south-east faces the north-west light.
        let lit = shade_terrarium(id, 16, 16, &slope(16, (1, 1)));
        let [r, _, _, a] = middle(&lit);
        assert!(r == 255 && a > 0);
        let dark = shade_terrarium(id, 16, 16, &slope(16, (-1, -1)));
        let [r, _, _, a] = middle(&dark);
        assert!(r == 0 && a > 0);
        let flat = shade_terrarium(id, 16, 16, &slope(16, (0, 0)));
        assert_eq!(middle(&flat)[3], 0);
    }

    #[test]
    fn broken_tiles_give_nothing() {
        assert!(
            shade_terrarium(TileId::new(3, 1, 1), 8, 8, &[0; 10])
                .pixels
                .is_empty()
        );
    }
}
