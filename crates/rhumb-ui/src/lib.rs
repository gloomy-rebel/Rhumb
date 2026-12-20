//! Design tokens and floating panels for Rhumb.

mod glass;
pub mod icon;
mod tokens;
mod widgets;

pub use glass::{GlassLayer, Pane, glass};
pub use tokens::Tokens;
pub use widgets::{icon_button, list_button, text_button, tip};

/// Name of the bundled typeface.
pub const FONT_NAME: &str = "Inter Variable";
/// The bundled typeface.
pub const FONT: &[u8] = include_bytes!("../../../assets/fonts/InterVariable.ttf");
