//! Prints what a tile file contains: `cargo run -p rhumb-tiles --example inspect tile.pbf`

use rhumb_tiles::{Geometry, VectorTile};
use std::collections::BTreeMap;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).ok_or("expected a tile file")?;
    let tile = VectorTile::decode(&std::fs::read(path)?)?;
    for layer in &tile.layers {
        let mut classes = BTreeMap::<_, usize>::new();
        for feature in &layer.features {
            let kind = match feature.geometry {
                Geometry::Points(_) => "point",
                Geometry::Lines(_) => "line",
                Geometry::Rings(_) => "area",
            };
            *classes
                .entry((kind, feature.text("class"), feature.text("subclass")))
                .or_default() += 1;
        }
        println!("{} ({})", layer.name, layer.features.len());
        for ((kind, class, subclass), count) in classes {
            println!("  {count:5} {kind} {class} {subclass}");
        }
    }
    Ok(())
}
