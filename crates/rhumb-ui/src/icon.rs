//! Line icons for controls.

use iced::widget::svg;
use iced::{Color, Radians, Rotation};

/// An icon from the built-in set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Plus,
    Minus,
    Layers,
    Info,
    Check,
    Close,
    Minimize,
    Maximize,
    Search,
    Back,
    Recent,
    Pin,
    Copy,
    Link,
    Globe,
    Phone,
    Clock,
    Down,
    Up,
    Home,
    Grid,
}

impl Icon {
    fn artwork(self) -> &'static [u8] {
        macro_rules! artwork {
            ($name:literal) => {
                include_bytes!(concat!("../../../assets/icons/ui/", $name, ".svg")).as_slice()
            };
        }
        match self {
            Self::Plus => artwork!("plus"),
            Self::Minus => artwork!("minus"),
            Self::Layers => artwork!("layers"),
            Self::Info => artwork!("info"),
            Self::Check => artwork!("check"),
            Self::Close => artwork!("close"),
            Self::Minimize => artwork!("minimize"),
            Self::Maximize => artwork!("maximize"),
            Self::Search => artwork!("search"),
            Self::Back => artwork!("back"),
            Self::Recent => artwork!("recent"),
            Self::Pin => artwork!("pin"),
            Self::Copy => artwork!("copy"),
            Self::Link => artwork!("link"),
            Self::Globe => artwork!("globe"),
            Self::Phone => artwork!("phone"),
            Self::Clock => artwork!("clock"),
            Self::Down => artwork!("down"),
            Self::Up => artwork!("up"),
            Self::Home => artwork!("home"),
            Self::Grid => artwork!("grid"),
        }
    }

    pub fn view<'a>(self, size: f32, color: Color) -> svg::Svg<'a> {
        svg(svg::Handle::from_memory(self.artwork()))
            .width(size)
            .height(size)
            .style(move |_, _| svg::Style { color: Some(color) })
    }
}

/// A compass needle that points north when the map is turned to `bearing` radians.
pub fn compass<'a>(size: f32, bearing: f32) -> svg::Svg<'a> {
    let artwork = include_bytes!("../../../assets/icons/ui/compass.svg").as_slice();
    svg(svg::Handle::from_memory(artwork))
        .width(size)
        .height(size)
        .rotation(Rotation::Floating(Radians(-bearing)))
}
