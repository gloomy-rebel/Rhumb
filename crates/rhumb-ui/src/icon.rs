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
    Directions,
    Car,
    Walk,
    Bike,
    Swap,
    Start,
    Finish,
    Straight,
    Roundabout,
    Ferry,
    Merge,
    SlightLeft,
    SlightRight,
    TurnLeft,
    TurnRight,
    SharpLeft,
    SharpRight,
    UturnLeft,
    UturnRight,
    Transit,
    Bus,
    Tram,
    Star,
    StarFilled,
    Collection,
    Import,
    Export,
    Note,
    Trash,
    Map,
    Locate,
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
            Self::Directions => artwork!("directions"),
            Self::Car => artwork!("car"),
            Self::Walk => artwork!("walk"),
            Self::Bike => artwork!("bike"),
            Self::Swap => artwork!("swap"),
            Self::Start => artwork!("start"),
            Self::Finish => artwork!("finish"),
            Self::Straight => artwork!("straight"),
            Self::Roundabout => artwork!("roundabout"),
            Self::Ferry => artwork!("ferry"),
            Self::Merge => artwork!("merge"),
            Self::SlightLeft => artwork!("slight-left"),
            Self::SlightRight => artwork!("slight-right"),
            Self::TurnLeft => artwork!("turn-left"),
            Self::TurnRight => artwork!("turn-right"),
            Self::SharpLeft => artwork!("sharp-left"),
            Self::SharpRight => artwork!("sharp-right"),
            Self::UturnLeft => artwork!("uturn-left"),
            Self::UturnRight => artwork!("uturn-right"),
            Self::Transit => artwork!("transit"),
            Self::Bus => artwork!("bus"),
            Self::Tram => artwork!("tram"),
            Self::Star => artwork!("star"),
            Self::StarFilled => artwork!("star-filled"),
            Self::Collection => artwork!("collection"),
            Self::Import => artwork!("import"),
            Self::Export => artwork!("export"),
            Self::Note => artwork!("note"),
            Self::Trash => artwork!("trash"),
            Self::Map => artwork!("map"),
            Self::Locate => artwork!("locate"),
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
