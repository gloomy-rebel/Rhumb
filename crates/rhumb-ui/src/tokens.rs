use iced::Color;

/// Colours shared by all controls.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tokens {
    pub text: Color,
    pub muted: Color,
    pub accent: Color,
    /// Background of a control under the pointer.
    pub hover: Color,
    pub pressed: Color,
    pub separator: Color,
    /// For good news, such as a shop that is open.
    pub positive: Color,
    pub negative: Color,
}

impl Tokens {
    pub const LIGHT: Self = Self {
        text: Color::from_rgb8(0x24, 0x28, 0x33),
        muted: Color::from_rgb8(0x5c, 0x63, 0x73),
        accent: Color::from_rgb8(0x4b, 0x46, 0xc9),
        hover: Color::from_rgba8(0x20, 0x24, 0x40, 0.07),
        pressed: Color::from_rgba8(0x20, 0x24, 0x40, 0.14),
        separator: Color::from_rgba8(0x20, 0x24, 0x40, 0.10),
        positive: Color::from_rgb8(0x17, 0x69, 0x3c),
        negative: Color::from_rgb8(0xa8, 0x2c, 0x2c),
    };

    pub const DARK: Self = Self {
        text: Color::from_rgb8(0xf0, 0xf2, 0xf8),
        muted: Color::from_rgb8(0xa7, 0xaf, 0xc2),
        accent: Color::from_rgb8(0x9d, 0x99, 0xff),
        hover: Color::from_rgba8(0xff, 0xff, 0xff, 0.09),
        pressed: Color::from_rgba8(0xff, 0xff, 0xff, 0.16),
        separator: Color::from_rgba8(0xff, 0xff, 0xff, 0.12),
        positive: Color::from_rgb8(0x7a, 0xd9, 0x9a),
        negative: Color::from_rgb8(0xff, 0xa3, 0x98),
    };

    pub fn new(dark: bool) -> Self {
        if dark { Self::DARK } else { Self::LIGHT }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contrast(a: Color, b: Color) -> f32 {
        let luminance = |color: Color| {
            let [r, g, b, _] = color.into_linear();
            0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
        };
        let (a, b) = (luminance(a), luminance(b));
        a.max(b) / a.min(b)
    }

    /// Panels let some of the map through, so check the least favourable backdrops.
    #[test]
    fn text_meets_wcag_aa() {
        let light = Color::from_rgb8(0xdc, 0xe6, 0xec);
        let dark = Color::from_rgb8(0x36, 0x3a, 0x44);
        for (tokens, panel) in [(Tokens::LIGHT, light), (Tokens::DARK, dark)] {
            let Tokens {
                text,
                muted,
                accent,
                positive,
                negative,
                ..
            } = tokens;
            for color in [text, muted, accent, positive, negative] {
                let contrast = contrast(color, panel);
                assert!(contrast >= 4.5, "{color:?} on {panel:?}: {contrast}");
            }
        }
    }
}
