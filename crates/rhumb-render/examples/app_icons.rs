//! Draws the logo as the PNG icons that installers and windows use.
//!
//! `cargo run -p rhumb-render --example app_icons` writes them to `assets/logo/icons`.

use anyhow::{Context, Result};
use resvg::{tiny_skia, usvg};
use std::path::Path;

const SIZES: [u32; 7] = [16, 32, 64, 128, 256, 512, 1024];

fn main() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let logo = std::fs::read(root.join("assets/logo/rhumb.svg"))?;
    let tree = usvg::Tree::from_data(
        &logo,
        &usvg::Options::default(),
        &usvg::Resolvers::default(),
    )?;
    let folder = root.join("assets/logo/icons");
    std::fs::create_dir_all(&folder)?;
    for size in SIZES {
        let mut pixmap = tiny_skia::Pixmap::new(size, size).context("an empty icon")?;
        let scale = size as f32 / tree.size().width().max(tree.size().height());
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(scale, scale),
            &mut pixmap.as_mut(),
        );
        // tiny-skia keeps colours multiplied by their opacity; PNG files do not.
        let pixels: Vec<u8> = pixmap
            .pixels()
            .iter()
            .flat_map(|pixel| {
                let colour = pixel.demultiply();
                [colour.red(), colour.green(), colour.blue(), colour.alpha()]
            })
            .collect();
        let image = image::RgbaImage::from_raw(size, size, pixels).context("a broken icon")?;
        // Apple's icon sets name the largest sizes as smaller ones at twice the density.
        let name = match size {
            64 | 1024 => format!("{0}x{0}@2x.png", size / 2),
            _ => format!("{size}x{size}.png"),
        };
        let path = folder.join(name);
        image.save(&path)?;
        println!("wrote {}", path.display());
    }
    Ok(())
}
