//! Shapes label text and stores its letters in the atlas.

use crate::atlas::{MARGIN, Mask, SharedAtlas, Slot};
use cosmic_text::{
    Align, Attrs, Buffer, CacheKey, CacheKeyFlags, Family, FontSystem, Metrics, Shaping,
    SwashCache, SwashContent, Weight, Wrap, fontdb,
};
use lru::LruCache;
use resvg::{tiny_skia, usvg};
use std::collections::HashMap;
use std::num::NonZeroUsize;
use std::sync::Arc;

/// The size, in atlas pixels, at which letters and icons are stored.
pub(crate) const RASTER_SIZE: f32 = 36.0;
const LINE_HEIGHT: f32 = 1.18;

/// How the letters of a label look, apart from size and colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct TextStyle {
    pub weight: u16,
    pub italic: bool,
    /// Widest line, in tenths of the font size, or zero for a single line.
    pub max_width: u16,
}

/// A letter positioned relative to the centre of its label, in units of the font size.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Glyph {
    pub slot: Slot,
    /// Top-left corner of the slot.
    pub offset: [f32; 2],
    /// Middle of the space the letter takes up along the line.
    pub middle: f32,
}

/// A laid-out label, in units of the font size.
#[derive(Debug)]
pub(crate) struct ShapedText {
    pub glyphs: Vec<Glyph>,
    pub width: f32,
    pub height: f32,
}

pub(crate) struct Typesetter {
    fonts: FontSystem,
    rasterizer: SwashCache,
    atlas: SharedAtlas,
    generation: u64,
    letters: HashMap<CacheKey, Option<(Slot, [f32; 2])>>,
    icons: HashMap<&'static str, Option<Slot>>,
    texts: LruCache<(Arc<str>, TextStyle), Arc<ShapedText>>,
}

impl Typesetter {
    pub fn new(atlas: SharedAtlas) -> Self {
        let inter = include_bytes!("../../../assets/fonts/InterVariable.ttf");
        let fonts =
            FontSystem::new_with_fonts([fontdb::Source::Binary(Arc::new(inter.as_slice()))]);
        let generation = atlas.lock().generation();
        Self {
            fonts,
            rasterizer: SwashCache::new(),
            generation,
            atlas,
            letters: HashMap::new(),
            icons: HashMap::new(),
            texts: LruCache::new(NonZeroUsize::new(6000).expect("not zero")),
        }
    }

    /// Returns a label that was laid out before.
    pub fn cached(&mut self, text: &Arc<str>, style: TextStyle) -> Option<Arc<ShapedText>> {
        self.texts.get(&(Arc::clone(text), style)).cloned()
    }

    pub fn shape(&mut self, text: &Arc<str>, style: TextStyle) -> Arc<ShapedText> {
        let shaped = Arc::new(self.lay_out(text, style));
        self.texts
            .put((Arc::clone(text), style), Arc::clone(&shaped));
        shaped
    }

    /// Starts over with an empty atlas once it has filled up.
    ///
    /// Call this between frames, as it makes every earlier slot invalid.
    pub fn make_room(&mut self) {
        let generation = self.atlas.lock().generation();
        if generation != self.generation {
            self.generation = generation;
            self.letters.clear();
            self.icons.clear();
            self.texts.clear();
        }
    }

    pub fn icon(&mut self, name: &'static str, svg: &str) -> Option<Slot> {
        if let Some(slot) = self.icons.get(name) {
            return *slot;
        }
        let slot = rasterize_svg(svg).and_then(|mask| self.store(&mask));
        self.icons.insert(name, slot);
        slot
    }

    fn store(&mut self, mask: &Mask) -> Option<Slot> {
        let mut atlas = self.atlas.lock();
        if atlas.generation() != self.generation {
            // Already full. New shapes have to wait for `make_room`.
            return None;
        }
        let slot = atlas.insert(mask);
        if slot.is_none() {
            atlas.clear();
        }
        slot
    }

    fn lay_out(&mut self, text: &str, style: TextStyle) -> ShapedText {
        let mut buffer = Buffer::new(&mut self.fonts, Metrics::relative(RASTER_SIZE, LINE_HEIGHT));
        let wraps = style.max_width > 0;
        let max_width = f32::from(style.max_width) / 10.0 * RASTER_SIZE;
        buffer.set_wrap(&mut self.fonts, if wraps { Wrap::Word } else { Wrap::None });
        buffer.set_size(&mut self.fonts, wraps.then_some(max_width), None);
        let flags = if style.italic {
            CacheKeyFlags::FAKE_ITALIC
        } else {
            CacheKeyFlags::empty()
        };
        let attrs = Attrs::new()
            .family(Family::Name("Inter Variable"))
            .weight(Weight(style.weight))
            .cache_key_flags(flags | CacheKeyFlags::DISABLE_HINTING);
        let align = wraps.then_some(Align::Center);
        buffer.set_text(&mut self.fonts, text, &attrs, Shaping::Advanced, align);
        buffer.shape_until_scroll(&mut self.fonts, false);

        let mut width = 0f32;
        let mut height = 0f32;
        let mut placed = Vec::new();
        for run in buffer.layout_runs() {
            width = width.max(run.line_w);
            height = height.max(run.line_top + run.line_height);
            for glyph in run.glyphs {
                let key = CacheKey::new(
                    glyph.font_id,
                    glyph.glyph_id,
                    RASTER_SIZE,
                    (0.0, 0.0),
                    glyph.font_weight,
                    glyph.cache_key_flags,
                )
                .0;
                let x = glyph.x + glyph.font_size * glyph.x_offset;
                let y = run.line_y - glyph.font_size * glyph.y_offset;
                placed.push((key, x, y, glyph.x + glyph.w / 2.0));
            }
        }

        let centre_x = if wraps { max_width / 2.0 } else { width / 2.0 };
        let glyphs = placed
            .into_iter()
            .filter_map(|(key, x, y, middle)| {
                let (slot, [left, top]) = self.letter(key)?;
                Some(Glyph {
                    slot,
                    offset: [
                        (x + left - centre_x) / RASTER_SIZE,
                        (y - top - height / 2.0) / RASTER_SIZE,
                    ],
                    middle: (middle - centre_x) / RASTER_SIZE,
                })
            })
            .collect();
        ShapedText {
            glyphs,
            width: width / RASTER_SIZE,
            height: height / RASTER_SIZE,
        }
    }

    /// Returns a letter's slot and the offset of that slot from the pen position.
    fn letter(&mut self, key: CacheKey) -> Option<(Slot, [f32; 2])> {
        if let Some(letter) = self.letters.get(&key) {
            return *letter;
        }
        let image = self.rasterizer.get_image_uncached(&mut self.fonts, key);
        let letter = image
            .filter(|image| image.placement.width > 0 && image.placement.height > 0)
            .and_then(|image| {
                let data = match image.content {
                    SwashContent::Mask => image.data,
                    // Emoji and other colour glyphs become silhouettes.
                    SwashContent::Color | SwashContent::SubpixelMask => {
                        image.data.chunks(4).map(|pixel| pixel[3]).collect()
                    }
                };
                let slot = self.store(&Mask {
                    width: image.placement.width as usize,
                    height: image.placement.height as usize,
                    data,
                })?;
                let offset = [
                    image.placement.left as f32 - MARGIN,
                    image.placement.top as f32 + MARGIN,
                ];
                Some((slot, offset))
            });
        self.letters.insert(key, letter);
        letter
    }
}

fn rasterize_svg(svg: &str) -> Option<Mask> {
    let tree =
        usvg::Tree::from_str(svg, &usvg::Options::default(), &usvg::Resolvers::default()).ok()?;
    let size = RASTER_SIZE as u32;
    let mut pixmap = tiny_skia::Pixmap::new(size, size)?;
    let scale = RASTER_SIZE / tree.size().width();
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    Some(Mask {
        width: size as usize,
        height: size as usize,
        data: pixmap.data().chunks(4).map(|pixel| pixel[3]).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: TextStyle = TextStyle {
        weight: 500,
        italic: false,
        max_width: 0,
    };

    fn typesetter() -> Typesetter {
        Typesetter::new(SharedAtlas::new())
    }

    #[test]
    fn text_is_centred() {
        let text = typesetter().shape(&"HH".into(), PLAIN);
        assert_eq!(text.glyphs.len(), 2);
        assert!((text.glyphs[0].middle + text.glyphs[1].middle).abs() < 0.01);
        assert!(text.width > 1.0 && text.width < 2.0);
    }

    #[test]
    fn long_names_wrap_around_the_same_centre() {
        let style = TextStyle {
            max_width: 60,
            ..PLAIN
        };
        let text = typesetter().shape(&"Museum of Natural History".into(), style);
        assert!(text.height > 2.0 && text.width <= 6.0, "{text:?}");
        let left = text.glyphs.iter().map(|g| g.middle).fold(0.0, f32::min);
        let right = text.glyphs.iter().map(|g| g.middle).fold(0.0, f32::max);
        assert!((left + right).abs() < 1.0, "{left} {right}");
    }

    #[test]
    fn letters_are_stored_once() {
        let atlas = SharedAtlas::new();
        let mut typesetter = Typesetter::new(atlas.clone());
        typesetter.shape(&"aaa".into(), PLAIN);
        assert_eq!(atlas.lock().written_since(0).len(), 1);
    }

    #[test]
    fn a_full_atlas_starts_over() {
        let atlas = SharedAtlas::new();
        let mut typesetter = Typesetter::new(atlas.clone());
        typesetter.shape(&"a".into(), PLAIN);
        atlas.lock().clear();
        assert!(typesetter.shape(&"b".into(), PLAIN).glyphs.is_empty());
        typesetter.make_room();
        assert_eq!(typesetter.shape(&"b".into(), PLAIN).glyphs.len(), 1);
    }
}
