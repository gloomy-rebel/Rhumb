// Release builds on Windows should not open a console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[macro_use]
mod i18n;
mod app;
mod clock;
mod directions;
mod directions_view;
mod export;
mod finder;
mod finder_view;
mod library;
mod library_view;
mod location;
mod map_view;
mod offline;
mod settings;
mod transit_view;
mod view;

use app::App;
use iced::{Font, Size, window};
use std::cell::RefCell;
use tracing_subscriber::EnvFilter;

fn main() -> anyhow::Result<()> {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("warn,rhumb_app=info,rhumb_tiles=info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    // Anything that can go wrong at the start should be reported before a window opens.
    let started = RefCell::new(Some(App::new()?));
    let boot = move || started.take().expect("the app starts only once");

    iced::application(boot, App::update, App::view)
        .title("Rhumb")
        .theme(|app: &App| {
            if app.map.theme().dark {
                iced::Theme::Dark
            } else {
                iced::Theme::Light
            }
        })
        .subscription(App::subscription)
        .scale_factor(|app: &App| app.settings.interface_size())
        .font(rhumb_ui::FONT)
        .default_font(Font::with_name(rhumb_ui::FONT_NAME))
        .window(window_settings())
        .run()?;
    Ok(())
}

fn window_settings() -> window::Settings {
    window::Settings {
        size: Size::new(1180.0, 780.0),
        min_size: Some(Size::new(480.0, 400.0)),
        // Settings are saved before the window closes.
        exit_on_close_request: false,
        #[cfg(target_os = "macos")]
        platform_specific: window::settings::PlatformSpecific {
            title_hidden: true,
            titlebar_transparent: true,
            fullsize_content_view: true,
        },
        #[cfg(not(target_os = "macos"))]
        decorations: false,
        icon: window_icon(),
        ..window::Settings::default()
    }
}

/// The logo in the task bar on Windows and Linux. macOS takes it from the app bundle.
fn window_icon() -> Option<window::Icon> {
    let png = include_bytes!("../../../assets/logo/icons/128x128.png");
    let image = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .inspect_err(|error| tracing::warn!(%error, "the window icon can't be read"))
        .ok()?
        .into_rgba8();
    let (width, height) = image.dimensions();
    window::icon::from_rgba(image.into_raw(), width, height)
        .inspect_err(|error| tracing::warn!(%error, "the window icon can't be used"))
        .ok()
}
