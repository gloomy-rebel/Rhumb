//! The state of the app and how it reacts to the user.

use crate::clock::Clock;
use crate::directions::{self, Directions};
use crate::finder::{self, Finder};
use crate::i18n::Units;
use crate::library::{self, Shelves};
use crate::location::Location;
use crate::map_view::Input;
use crate::offline::{self, Offline};
use crate::settings::{Damage, MapStyle, Settings, SettingsFile, View};
use anyhow::{Context, Result};
use directories::ProjectDirs;
use iced::futures::stream;
use iced::keyboard::{self, Key, key};
use iced::widget::operation;
use iced::{Size, Subscription, Task, event, theme, time, window};
use rhumb_geo::{Camera, LonLat, Motion, TileId, Viewport, World};
use rhumb_render::{Frame, ImageTile, Map, TileData, shade_terrarium};
use rhumb_store::Library;
use rhumb_tiles::{Areas, Cache, Source, SourceConfig, TileLoader};
use rhumb_ui::{GlassLayer, Tokens};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::runtime::Runtime;

const CACHE_BYTES: i64 = 1024 * 1024 * 1024;
/// Imagery has a cache of its own, so that it cannot push out the map.
const IMAGERY_CACHE_BYTES: i64 = 512 * 1024 * 1024;
const TERRAIN_CACHE_BYTES: i64 = 256 * 1024 * 1024;
/// How far a drag with the other button turns and tilts the map, in radians per pixel.
const SWIVEL_SPEED: f64 = 0.008;
/// The tilt of the 3D button.
const TILT_3D: f64 = std::f64::consts::FRAC_PI_4;
/// How long a new view has to wait before it is written to disk.
const SAVE_DELAY: Duration = Duration::from_secs(2);
/// The widest and highest a tile of imagery or terrain may be, in pixels.
const MAX_PICTURE: u32 = 2048;
/// How Rhumb introduces itself to the services it uses.
const USER_AGENT: &str = concat!("Rhumb/", env!("CARGO_PKG_VERSION"));
/// Where the people behind Rhumb can be reached. Some services ask for it.
const CONTACT: &str = env!("CARGO_PKG_REPOSITORY");
/// Input can arrive far more often than the screen is refreshed.
const MIN_FRAME_TIME: Duration = Duration::from_millis(4);

#[derive(Debug, Clone)]
pub enum Message {
    Map(Input),
    TileReady(TileId, Arc<TileData>),
    ImageReady(TileId, Arc<ImageTile>),
    ShadeReady(TileId, Arc<ImageTile>),
    /// Tilts the map, or looks straight down again.
    Toggle3d,
    /// The screen is ready for another picture.
    Tick,
    Retry,
    /// The map has come to rest and its view should be remembered.
    Save,
    /// A key was pressed. The flag tells whether a text field already used it.
    Key(keyboard::Event, bool),
    Find(finder::Message),
    Direct(directions::Message),
    Shelve(library::Message),
    Offline(offline::Message),
    SystemTheme(theme::Mode),
    ZoomIn,
    ZoomOut,
    /// Shows where the computer is, goes back there, or stops showing it.
    Locate,
    /// Time to read the latest position.
    LocationTick,
    FaceNorth,
    Toggle(Popover),
    ChooseStyle(MapStyle),
    OpenLink(&'static str),
    Window(WindowAction),
    /// Stops showing the first of the problems.
    DismissProblem,
    CloseRequested(window::Id),
}

/// A panel that opens from a button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Popover {
    Styles,
    Credits,
}

#[derive(Debug, Clone, Copy)]
pub enum WindowAction {
    Drag,
    Resize(window::Direction),
    Minimize,
    ToggleMaximize,
    Close,
}

pub struct App {
    pub map: Map,
    pub camera: Camera,
    pub frame: Option<Arc<Frame>>,
    pub glass: GlassLayer,
    pub popover: Option<Popover>,
    pub settings: Settings,
    pub units: Units,
    pub clock: Clock,
    pub finder: Finder,
    /// Favourites and collections.
    pub library: Shelves,
    /// Set while directions are open.
    pub directions: Option<Directions>,
    /// Areas downloaded for use without a network.
    pub offline: Offline,
    /// Set while the position of the computer is shown.
    pub location: Option<Location>,
    /// Set while the window is captured for a picture, which leaves out the panels.
    pub capturing: bool,
    /// Where map tiles come from, shared with downloads of areas.
    pub map_source: Arc<Source>,
    pub viewport: Viewport,
    pub motion: Motion,
    animating: bool,
    last_frame: Instant,
    system_is_dark: bool,
    loader: TileLoader<TileData>,
    /// Missing when imagery is turned off.
    imagery: Option<TileLoader<ImageTile>>,
    /// Missing when hill shading is turned off.
    terrain: Option<TileLoader<ImageTile>>,
    settings_file: SettingsFile,
    /// Problems with the files of the user, until they are dismissed.
    pub problems: Vec<String>,
    /// Keeps downloads running for as long as the app does.
    _runtime: Runtime,
}

/// The name and version, and the contact if there is one.
fn user_agent() -> String {
    match CONTACT {
        "" => USER_AGENT.to_owned(),
        contact => format!("{USER_AGENT} (+{contact})"),
    }
}

impl App {
    pub fn new() -> Result<(Self, Task<Message>)> {
        let folders = ProjectDirs::from("io.github", "gloomyrebel", "Rhumb")
            .context("this account has no home folder")?;
        let (settings_file, settings) =
            SettingsFile::open(folders.config_dir().join("settings.toml"));
        let locale = sys_locale::get_locale().unwrap_or_else(|| "en".to_owned());
        // A language chosen in the settings goes before the system's.
        let chosen = match settings.language.trim() {
            "" => locale.as_str(),
            language => language,
        };
        crate::i18n::init(chosen);
        let language = chosen
            .split(['-', '_', '.'])
            .next()
            .unwrap_or("en")
            .to_lowercase();

        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .max_blocking_threads(6)
            .thread_name("rhumb-tiles")
            .enable_all()
            .build()?;
        let cache = Cache::open(&folders.cache_dir().join("tiles.sqlite3"), CACHE_BYTES)
            .inspect_err(|error| tracing::warn!(%error, "tiles will not be kept on disk"))
            .ok();
        let config = SourceConfig {
            url: settings.map_service.clone(),
            user_agent: user_agent(),
        };
        let mut problems = Vec::new();
        let file = settings_file.path().display().to_string();
        match settings_file.damage() {
            Some(Damage::Unreadable) => problems.push(tr!("settings-unreadable", file = file)),
            Some(Damage::Entries(names)) => {
                problems.push(tr!(
                    "settings-damaged",
                    names = names.join(", "),
                    file = file
                ));
            }
            None => {}
        }
        let path = folders.data_dir().join("library.sqlite3");
        let library = match Library::open(&path) {
            Ok(library) => library,
            Err(error) => {
                tracing::error!(%error, "places will be forgotten when Rhumb closes");
                let file = path.display().to_string();
                problems.push(match error {
                    rhumb_store::Error::TooNew => tr!("library-newer", file = file),
                    _ => tr!("library-damaged", file = file),
                });
                Library::in_memory()?
            }
        };
        let finder = Finder::new(&settings, &user_agent(), &language)?;
        let path = folders.data_dir().join("offline.sqlite3");
        let areas = Areas::open(&path)
            .inspect_err(|error| {
                tracing::error!(%error, "areas can't be downloaded");
                let file = path.display().to_string();
                problems.push(match error {
                    rhumb_tiles::Error::TooNew => tr!("areas-newer", file = file),
                    _ => tr!("areas-damaged", file = file),
                });
            })
            .ok()
            .map(Arc::new);
        let mut map_source = Source::new(config, cache)?;
        if let Some(areas) = &areas {
            map_source = map_source.with_areas(Arc::clone(areas));
        }
        let map_source = Arc::new(map_source);
        let (loader, finished) = TileLoader::new(
            runtime.handle().clone(),
            Arc::clone(&map_source),
            move |id, tile| TileData::new(id.z, tile, &language),
        );
        let tiles = Task::stream(stream::unfold(finished, |mut finished| async {
            let loaded = finished.recv().await?;
            Some((
                Message::TileReady(loaded.id, Arc::new(loaded.value)),
                finished,
            ))
        }));
        let imagery = ImageService {
            name: "imagery",
            url: &settings.imagery_service,
            cache_bytes: IMAGERY_CACHE_BYTES,
            decode: |_: TileId, data: &[u8]| decode_image(data),
        };
        let (imagery, images) = imagery.start(&runtime, &folders, Message::ImageReady);
        let terrain = ImageService {
            name: "terrain",
            url: &settings.terrain_service,
            cache_bytes: TERRAIN_CACHE_BYTES,
            decode: decode_terrain,
        };
        let (terrain, shades) = terrain.start(&runtime, &folders, Message::ShadeReady);

        let now = Instant::now();
        let app = Self {
            map: Map::new(settings.style.theme(false)),
            camera: settings.view.camera(),
            frame: None,
            glass: GlassLayer::default(),
            popover: None,
            units: Units(rhumb_geo::Units::for_locale(&locale)),
            clock: Clock::for_locale(&locale),
            finder,
            library: Shelves::new(library),
            directions: None,
            offline: Offline::new(areas),
            location: None,
            capturing: false,
            map_source,
            viewport: Viewport::new(1.0, 1.0),
            motion: Motion::new(settings.reduce_motion),
            animating: false,
            last_frame: now,
            system_is_dark: false,
            loader,
            imagery,
            terrain,
            settings,
            settings_file,
            problems,
            _runtime: runtime,
        };
        let mut app = app;
        app.apply_style();
        let theme = iced::system::theme().map(Message::SystemTheme);
        Ok((app, Task::batch([tiles, images, shades, theme])))
    }

    pub fn tokens(&self) -> Tokens {
        Tokens::new(self.map.theme().dark)
    }

    /// Whether the map service, or the imagery that is shown, cannot be reached.
    pub fn is_offline(&self) -> bool {
        let imagery_fails = self.map.ground().has_imagery()
            && self.imagery.as_ref().is_some_and(TileLoader::is_failing);
        self.loader.is_failing() || imagery_fails
    }

    /// Whether the satellite styles can be offered.
    pub fn has_imagery(&self) -> bool {
        self.imagery.is_some()
    }

    /// Whether hills are shaded on the map that is shown.
    pub fn shades_hills(&self) -> bool {
        self.terrain.is_some() && !self.map.ground().has_imagery()
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        let mut task = Task::none();
        match message {
            Message::Map(input) => task = self.map_input(input),
            Message::Find(message) => task = self.find(message),
            Message::Direct(message) => task = self.direct(message),
            Message::Shelve(message) => task = self.shelve(message),
            Message::Offline(message) => task = self.offline(message),
            Message::TileReady(id, tile) => self.map.insert_tile(id, tile),
            Message::ImageReady(id, image) => self.map.insert_image(id, image),
            Message::ShadeReady(id, shade) => self.map.insert_shade(id, shade),
            Message::Toggle3d => {
                let tilt = if self.motion.target_pitch(&self.camera) > 0.01 {
                    0.0
                } else {
                    TILT_3D
                };
                self.motion.tilt_to(tilt);
            }
            Message::Tick | Message::Retry => {}
            Message::Save => {
                self.save();
                return Task::none();
            }
            Message::Key(event, used) => task = self.key(&event, used),
            Message::SystemTheme(mode) => {
                self.system_is_dark = mode == theme::Mode::Dark;
                self.apply_style();
            }
            Message::Locate => self.locate(),
            Message::LocationTick => self.located(),
            Message::ZoomIn => self.zoom(1.0),
            Message::ZoomOut => self.zoom(-1.0),
            Message::FaceNorth => self.motion.turn_to(0.0),
            Message::Toggle(popover) => {
                self.popover = (self.popover != Some(popover)).then_some(popover);
            }
            Message::ChooseStyle(style) => {
                self.settings.style = style;
                self.apply_style();
                self.save();
            }
            Message::OpenLink(url) => self.open_page(url),
            Message::Window(action) => return window_action(action),
            Message::DismissProblem => {
                if !self.problems.is_empty() {
                    self.problems.remove(0);
                }
            }
            Message::CloseRequested(id) => {
                self.save();
                return window::close(id);
            }
        }
        if self.library.failed.take() {
            self.report(tr!("library-failed").to_owned());
        }
        self.refresh();
        task
    }

    /// Opens a web page in the browser.
    pub fn open_page(&self, url: &str) {
        // Addresses can come from the map data, so nothing but web pages is let through.
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            tracing::warn!(url, "not a web page");
        } else if let Err(error) = open::that_detached(url) {
            tracing::warn!(%error, url, "could not open the browser");
        }
    }

    fn map_input(&mut self, input: Input) -> Task<Message> {
        match input {
            Input::Clicked(at) => return self.clicked(at.x, at.y),
            Input::PinDropped(at) => {
                let position = self.position_at(at.x, at.y);
                return self.drop_pin(position);
            }
            Input::Resized(Size { width, height }) => {
                self.viewport = Viewport::new(f64::from(width), f64::from(height));
                self.camera.constrain(self.viewport);
            }
            Input::Grabbed => {
                self.motion.stop();
                self.popover = None;
            }
            Input::Dragged(delta) => {
                let delta = (delta.x.into(), delta.y.into()).into();
                self.camera.pan(delta, self.viewport);
                self.camera.constrain(self.viewport);
            }
            Input::Thrown(velocity) => {
                self.motion
                    .throw((velocity.x.into(), velocity.y.into()).into());
            }
            Input::Swivelled(delta) => {
                self.motion.stop();
                let bearing = self.camera.bearing - f64::from(delta.x) * SWIVEL_SPEED;
                self.camera
                    .rotate_around(bearing, self.viewport.centre(), self.viewport);
                self.camera.pitch -= f64::from(delta.y) * SWIVEL_SPEED;
                self.camera.constrain(self.viewport);
            }
            Input::Zoomed(levels, anchor) => {
                let anchor = (anchor.x.into(), anchor.y.into()).into();
                self.motion.zoom_by(&self.camera, levels.into(), anchor);
            }
        }
        Task::none()
    }

    /// The position at a point on the screen.
    pub fn position_at(&self, x: f32, y: f32) -> LonLat {
        let at = (x.into(), y.into()).into();
        // Above the horizon, the nearest place below it.
        let world = self
            .camera
            .screen_to_world(at, self.viewport)
            .unwrap_or(self.camera.centre);
        World::new(world.x.rem_euclid(1.0), world.y).to_lon_lat()
    }

    fn key(&mut self, event: &keyboard::Event, used: bool) -> Task<Message> {
        let keyboard::Event::KeyPressed { key, modifiers, .. } = event else {
            return Task::none();
        };
        match key.as_ref() {
            Key::Named(key::Named::Escape) => {
                if self.popover.take().is_some() {
                    return Task::none();
                }
                if self.offline.choosing {
                    return self.offline(offline::Message::CancelChoice);
                }
                if self.directions.is_some() {
                    return self.direct(directions::Message::Back);
                }
                if self.library.shown.is_some() && self.finder.card.is_none() {
                    return self.shelve(library::Message::Back);
                }
                return self.find(finder::Message::Back);
            }
            Key::Character("k") if modifiers.command() => {
                return self.find(finder::Message::Open);
            }
            // Larger and smaller, as in web browsers.
            Key::Character("+" | "=") if modifiers.command() => {
                self.settings.resize_interface(1);
                return Task::none();
            }
            Key::Character("-" | "_") if modifiers.command() => {
                self.settings.resize_interface(-1);
                return Task::none();
            }
            Key::Character("0") if modifiers.command() => {
                self.settings.resize_interface(0);
                return Task::none();
            }
            // Moves between the text fields that are shown.
            // With no panel open, the first stop is the search field.
            Key::Named(key::Named::Tab)
                if !used
                    && !self.finder.is_open
                    && self.directions.is_none()
                    && self.library.shown.is_none() =>
            {
                return self.find(finder::Message::Open);
            }
            Key::Named(key::Named::Tab) => {
                return if modifiers.shift() {
                    operation::focus_previous()
                } else {
                    operation::focus_next()
                };
            }
            // Everything else belongs to the text field while it is in use.
            _ if used => return Task::none(),
            Key::Character("d") if modifiers.is_empty() => {
                return self.direct(directions::Message::Open);
            }
            Key::Character("/") => return self.find(finder::Message::Open),
            Key::Character("l") if modifiers.is_empty() => {
                self.locate();
                return Task::none();
            }
            Key::Named(arrow @ (key::Named::ArrowDown | key::Named::ArrowUp))
                if self.directions.as_ref().is_some_and(Directions::has_rows) =>
            {
                let step = if arrow == key::Named::ArrowDown {
                    1
                } else {
                    -1
                };
                return self.direct(directions::Message::Highlight(step));
            }
            Key::Named(key::Named::ArrowDown) if self.finder_has_rows() => {
                return self.find(finder::Message::Highlight(1));
            }
            Key::Named(key::Named::ArrowUp) if self.finder_has_rows() => {
                return self.find(finder::Message::Highlight(-1));
            }
            _ => {}
        }
        let turn = std::f64::consts::PI / 12.0;
        let mut pan = |x: f64, y: f64| {
            // A throw of this speed glides for about a fifth of a screen.
            let speed = 5.0 * self.viewport.width.min(self.viewport.height) / 5.0;
            if self.motion.reduced {
                self.camera
                    .pan((x * speed / 5.0, y * speed / 5.0).into(), self.viewport);
                self.camera.constrain(self.viewport);
            } else {
                self.motion.throw((x * speed, y * speed).into());
            }
        };
        match key.as_ref() {
            Key::Named(key::Named::ArrowUp) if modifiers.shift() => {
                let pitch = self.motion.target_pitch(&self.camera);
                self.motion.tilt_to(pitch + turn);
            }
            Key::Named(key::Named::ArrowDown) if modifiers.shift() => {
                let pitch = self.motion.target_pitch(&self.camera);
                self.motion.tilt_to(pitch - turn);
            }
            Key::Named(key::Named::ArrowLeft) if modifiers.shift() => {
                self.motion.turn_to(self.camera.bearing - turn);
            }
            Key::Named(key::Named::ArrowRight) if modifiers.shift() => {
                self.motion.turn_to(self.camera.bearing + turn);
            }
            Key::Named(key::Named::ArrowLeft) => pan(1.0, 0.0),
            Key::Named(key::Named::ArrowRight) => pan(-1.0, 0.0),
            Key::Named(key::Named::ArrowUp) => pan(0.0, 1.0),
            Key::Named(key::Named::ArrowDown) => pan(0.0, -1.0),
            Key::Character("+" | "=") => self.zoom(1.0),
            Key::Character("-" | "_") => self.zoom(-1.0),
            Key::Character("n") if modifiers.is_empty() => self.motion.turn_to(0.0),
            _ => {}
        }
        Task::none()
    }

    fn zoom(&mut self, levels: f64) {
        self.motion
            .zoom_by(&self.camera, levels, self.viewport.centre());
    }

    fn apply_style(&mut self) {
        let mut style = self.settings.style;
        if style.ground().has_imagery() && !self.has_imagery() {
            style = MapStyle::Automatic;
        }
        self.map.set_theme(style.theme(self.system_is_dark));
        self.map.set_ground(style.ground());
        self.map.set_hill_shading(self.terrain.is_some());
    }

    /// Moves the camera and prepares the next picture.
    fn refresh(&mut self) {
        let now = Instant::now();
        let elapsed = now.duration_since(self.last_frame);
        if elapsed < MIN_FRAME_TIME && self.frame.is_some() {
            self.animating = true;
            return;
        }
        self.last_frame = now;
        // After a pause, start moving gently instead of jumping ahead.
        let seconds = if self.is_moving() {
            elapsed.as_secs_f64().min(0.05)
        } else {
            1.0 / 60.0
        };
        self.motion.step(&mut self.camera, self.viewport, seconds);
        self.loader
            .want(&self.map.missing_tiles(&self.camera, self.viewport));
        if let Some(imagery) = &self.imagery {
            imagery.want(&self.map.missing_images(&self.camera, self.viewport));
        }
        if let Some(terrain) = &self.terrain {
            terrain.want(&self.map.missing_shades(&self.camera, self.viewport));
        }
        let label_time = if self.motion.reduced {
            f32::INFINITY
        } else {
            seconds as f32
        };
        let (frame, labels_moving) = self.map.frame(&self.camera, self.viewport, label_time);
        self.frame = Some(Arc::new(frame));
        self.animating = labels_moving;
    }

    fn is_moving(&self) -> bool {
        self.animating || self.motion.is_active()
    }

    pub fn save(&mut self) {
        self.settings.view = View::from(&self.camera);
        if let Err(error) = self.settings_file.save(&self.settings) {
            tracing::error!(%error, "could not save the settings");
            let file = self.settings_file.path().display().to_string();
            self.report(tr!("settings-not-saved", file = file));
        }
    }

    /// Shows a problem, unless it is shown already.
    fn report(&mut self, problem: String) {
        if !self.problems.contains(&problem) {
            self.problems.push(problem);
        }
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let mut active = vec![
            event::listen_with(|event, status, _| match event {
                iced::Event::Keyboard(event @ keyboard::Event::KeyPressed { .. }) => {
                    Some(Message::Key(event, status == event::Status::Captured))
                }
                _ => None,
            }),
            iced::system::theme_changes().map(Message::SystemTheme),
            window::close_requests().map(Message::CloseRequested),
        ];
        if self.is_moving() {
            active.push(window::frames().map(|_| Message::Tick));
        }
        let unsaved = self.settings.view != View::from(&self.camera);
        if unsaved && !self.is_moving() {
            active.push(time::every(SAVE_DELAY).map(|_| Message::Save));
        }
        if self.is_offline() {
            active.push(time::every(Duration::from_secs(2)).map(|_| Message::Retry));
        }
        if self.is_locating() {
            active.push(time::every(Duration::from_secs(1)).map(|_| Message::LocationTick));
        }
        Subscription::batch(active)
    }
}

/// A service of pictures over the map, such as imagery or hill shading.
struct ImageService<'a, F> {
    /// Names the cache and messages about the service.
    name: &'static str,
    url: &'a str,
    cache_bytes: i64,
    decode: F,
}

impl<F> ImageService<'_, F>
where
    F: Fn(TileId, &[u8]) -> Result<ImageTile, rhumb_tiles::Error> + Send + Sync + 'static,
{
    /// Starts loading pictures, unless the service is turned off. Loaded pictures arrive as
    /// messages.
    fn start(
        self,
        runtime: &Runtime,
        folders: &ProjectDirs,
        message: fn(TileId, Arc<ImageTile>) -> Message,
    ) -> (Option<TileLoader<ImageTile>>, Task<Message>) {
        let name = self.name;
        let url = self.url.trim();
        if url.is_empty() {
            return (None, Task::none());
        }
        let cache = Cache::open(
            &folders.cache_dir().join(format!("{name}.sqlite3")),
            self.cache_bytes,
        )
        .inspect_err(|error| tracing::warn!(%error, "{name} will not be kept on disk"))
        .ok();
        let config = SourceConfig {
            url: url.to_owned(),
            user_agent: user_agent(),
        };
        let source = match Source::new(config, cache) {
            Ok(source) => source,
            Err(error) => {
                tracing::error!(%error, "{name} is turned off");
                return (None, Task::none());
            }
        };
        let (loader, finished) =
            TileLoader::raw(runtime.handle().clone(), Arc::new(source), self.decode);
        let pictures = Task::stream(stream::unfold(finished, move |mut finished| async move {
            let loaded = finished.recv().await?;
            Some((message(loaded.id, Arc::new(loaded.value)), finished))
        }));
        (Some(loader), pictures)
    }
}

/// Reads a picture, unless it is larger than every graphics card accepts.
fn read_picture(data: &[u8]) -> Result<image::RgbaImage, rhumb_tiles::Error> {
    let unreadable = |error: image::ImageError| rhumb_tiles::Error::Decode(error.to_string());
    let mut reader = image::ImageReader::new(std::io::Cursor::new(data))
        .with_guessed_format()
        .map_err(rhumb_tiles::Error::Io)?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_PICTURE);
    limits.max_image_height = Some(MAX_PICTURE);
    reader.limits(limits);
    Ok(reader.decode().map_err(unreadable)?.into_rgba8())
}

/// Reads a tile of elevations and shades its hills.
fn decode_terrain(id: TileId, data: &[u8]) -> Result<ImageTile, rhumb_tiles::Error> {
    if data.is_empty() {
        return Ok(ImageTile::empty());
    }
    let heights = read_picture(data)?;
    let (width, height) = heights.dimensions();
    Ok(shade_terrarium(id, width, height, heights.as_raw()))
}

/// Reads a JPEG, PNG or WebP tile. The service sends nothing for places it has no imagery of.
fn decode_image(data: &[u8]) -> Result<ImageTile, rhumb_tiles::Error> {
    if data.is_empty() {
        return Ok(ImageTile::empty());
    }
    let picture = read_picture(data)?;
    let (width, height) = picture.dimensions();
    Ok(ImageTile::new(width, height, picture.into_raw()))
}

fn window_action(action: WindowAction) -> Task<Message> {
    window::latest().and_then(move |id| match action {
        WindowAction::Drag => window::drag(id),
        WindowAction::Resize(direction) => window::drag_resize(id, direction),
        WindowAction::Minimize => window::minimize(id, true),
        WindowAction::ToggleMaximize => window::toggle_maximize(id),
        WindowAction::Close => Task::done(Message::CloseRequested(id)),
    })
}
