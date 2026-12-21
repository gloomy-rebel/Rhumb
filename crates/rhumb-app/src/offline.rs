//! Areas of the map downloaded for use without a network.

use crate::app::{App, Message as AppMessage};
use crate::finder_view::{line, note};
use crate::library_view::heading;
use crate::view::{OWN_WINDOW_CONTROLS, SEMIBOLD};
use iced::futures::SinkExt;
use iced::widget::{button, column, container, row, space, text};
use iced::{Background, Border, Center, Color, Element, Fill, Padding, Rectangle, Task};
use rhumb_geo::{LonLat, TileId, World};
use rhumb_services::Place;
use rhumb_tiles::{Area, AreaState, Areas, Download, Kept, Outcome};
use rhumb_ui::icon::Icon;
use rhumb_ui::{Tokens, glass, icon_button, list_button, text_button};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The most detailed tiles, which are also those that are drawn when zoomed in further.
const DEEPEST: u8 = 14;
/// OpenFreeMap allows each download at most 3,000 tiles and 50 MB, fetched at most four at a
/// time (<https://openfreemap.org/tos/>).
const MAX_TILES: u64 = 3_000;
const MAX_BYTES: u64 = 50_000_000;
const PARALLEL: usize = 4;
/// Rough sizes of tiles at each level, to judge an area before it is downloaded. Coarse
/// tiles hold whole countries and are large; at street level, those of cities are larger
/// and those of the countryside smaller.
const TILE_BYTES: [u64; DEEPEST as usize + 1] = [
    50_000, 130_000, 850_000, 580_000, 420_000, 300_000, 250_000, 220_000, 210_000, 190_000,
    110_000, 60_000, 60_000, 60_000, 100_000,
];
/// Results searched for in downloaded areas.
const RESULTS: usize = 20;

#[derive(Debug, Clone)]
pub enum Message {
    /// Starts framing an area to download.
    Choose,
    CancelChoice,
    /// Downloads the framed area.
    Download,
    Progress(i64, Kept),
    Finished(i64, Result<Outcome, String>),
    Stop,
    Resume(i64),
    Show(i64),
    AskDelete(i64),
    CancelDelete,
    Delete(i64),
    DismissNotice,
}

impl From<Message> for AppMessage {
    fn from(message: Message) -> Self {
        Self::Offline(message)
    }
}

/// The downloaded areas as they are shown.
pub struct Offline {
    /// Missing when the areas cannot be kept on disk.
    pub store: Option<Arc<Areas>>,
    pub areas: Vec<Area>,
    /// Whether an area is being framed.
    pub choosing: bool,
    /// One area downloads at a time.
    pub running: Option<Running>,
    /// The area whose deletion waits to be confirmed.
    pub deleting: Option<i64>,
    pub notice: Option<String>,
}

pub struct Running {
    pub area: i64,
    pub kept: Kept,
    stop: Arc<AtomicBool>,
}

/// The framed area and what downloading it would take.
pub struct Plan {
    pub corners: [LonLat; 2],
    pub tiles: u64,
    pub bytes: u64,
}

impl Plan {
    pub fn is_allowed(&self) -> bool {
        self.tiles <= MAX_TILES && self.bytes <= MAX_BYTES
    }
}

impl Offline {
    pub fn new(store: Option<Arc<Areas>>) -> Self {
        let mut offline = Self {
            store,
            areas: Vec::new(),
            choosing: false,
            running: None,
            deleting: None,
            notice: None,
        };
        offline.reload();
        offline
    }

    fn reload(&mut self) {
        if let Some(store) = &self.store {
            match store.list() {
                Ok(areas) => self.areas = areas,
                Err(error) => tracing::warn!(%error, "could not list downloaded areas"),
            }
        }
    }

    fn area(&self, id: i64) -> Option<&Area> {
        self.areas.iter().find(|area| area.id == id)
    }

    /// Whether any area can be used without a network.
    pub fn has_ready(&self) -> bool {
        self.areas
            .iter()
            .any(|area| area.state != AreaState::Downloading)
    }
}

/// Places in downloaded areas, for searching without a network.
pub fn search(store: &Areas, text: &str, near: LonLat) -> Vec<Place> {
    let names = store
        .search(text, near, RESULTS)
        .inspect_err(|error| tracing::warn!(%error, "could not search downloaded areas"))
        .unwrap_or_default();
    names
        .into_iter()
        .map(|name| Place {
            name: name.name,
            kind: name.kind,
            position: name.position,
            address: Default::default(),
            extent: None,
            osm: None,
        })
        .collect()
}

impl App {
    pub fn offline(&mut self, message: Message) -> Task<AppMessage> {
        match message {
            Message::Choose => {
                if self.offline.running.is_some() {
                    return Task::none();
                }
                self.offline.choosing = true;
                self.offline.deleting = None;
                self.finder.is_open = false;
                // The frame is easiest to judge from straight above, facing north.
                self.motion.tilt_to(0.0);
                self.motion.turn_to(0.0);
            }
            Message::CancelChoice => self.offline.choosing = false,
            Message::Download => {
                let (Some(plan), Some(store)) = (self.offline_plan(), &self.offline.store) else {
                    return Task::none();
                };
                if !plan.is_allowed() || self.offline.running.is_some() {
                    return Task::none();
                }
                let id = match store.create("", plan.corners) {
                    Ok(id) => id,
                    Err(error) => {
                        tracing::warn!(%error, "could not start a download");
                        self.offline.notice = Some("The area can't be saved.".to_owned());
                        return Task::none();
                    }
                };
                self.offline.choosing = false;
                self.offline.reload();
                return self.download(id);
            }
            Message::Progress(id, kept) => {
                if let Some(running) = &mut self.offline.running
                    && running.area == id
                {
                    running.kept = kept;
                }
            }
            Message::Finished(id, result) => self.finished(id, result),
            Message::Stop => {
                if let Some(running) = &self.offline.running {
                    running.stop.store(true, Ordering::Relaxed);
                }
            }
            Message::Resume(id) => {
                if self.offline.running.is_none() {
                    self.offline.notice = None;
                    return self.download(id);
                }
            }
            Message::Show(id) => {
                if let Some(area) = self.offline.area(id) {
                    let corners = area.corners;
                    self.finder.is_open = false;
                    self.show(corners, 16.0);
                }
            }
            Message::AskDelete(id) => self.offline.deleting = Some(id),
            Message::CancelDelete => self.offline.deleting = None,
            Message::Delete(id) => {
                self.offline.deleting = None;
                let running = self.offline.running.as_ref().map(|running| running.area);
                if let (Some(store), false) = (&self.offline.store, running == Some(id)) {
                    if let Err(error) = store.delete(id) {
                        tracing::warn!(%error, "could not delete an area");
                        self.offline.notice = Some("The area can't be deleted.".to_owned());
                    }
                    self.offline.reload();
                }
            }
            Message::DismissNotice => self.offline.notice = None,
        }
        Task::none()
    }

    /// Downloads, or continues to download, the tiles of an area.
    fn download(&mut self, id: i64) -> Task<AppMessage> {
        let Some(area) = self.offline.area(id) else {
            return Task::none();
        };
        let [a, b] = area.corners;
        let tiles = TileId::covering(a.to_world(), b.to_world(), DEEPEST);
        let centre = LonLat::new((a.lon + b.lon) / 2.0, (a.lat + b.lat) / 2.0);
        let stop = Arc::new(AtomicBool::new(false));
        self.offline.running = Some(Running {
            area: id,
            kept: Kept {
                tiles: 0,
                of: u32::try_from(tiles.len()).unwrap_or(u32::MAX),
                bytes: 0,
                fetched: 0,
            },
            stop: Arc::clone(&stop),
        });
        let download = Download {
            area: id,
            tiles,
            max_bytes: MAX_BYTES,
            parallel: PARALLEL,
            centre,
        };
        let source = Arc::clone(&self.map_source);
        let updates = iced::stream::channel(8, async move |mut sender| {
            let mut progress = sender.clone();
            let result = source
                .keep(download, |kept| {
                    // When the screen is busy, it can skip an update.
                    let _ = progress.try_send(Message::Progress(id, kept));
                    !stop.load(Ordering::Relaxed)
                })
                .await
                .map_err(|error| error.to_string());
            let _ = sender.send(Message::Finished(id, result)).await;
        });
        Task::run(updates, AppMessage::Offline)
    }

    fn finished(&mut self, id: i64, result: Result<Outcome, String>) {
        let stopped = self
            .offline
            .running
            .take()
            .is_some_and(|running| running.stop.load(Ordering::Relaxed));
        let Some(store) = self.offline.store.clone() else {
            return;
        };
        match result {
            Ok(outcome) => {
                let unnamed = self
                    .offline
                    .area(id)
                    .is_some_and(|area| area.name.is_empty());
                if let (true, Some(place)) = (unnamed, &outcome.place)
                    && let Err(error) = store.rename(id, place)
                {
                    tracing::warn!(%error, "could not name an area");
                }
                if outcome.state == AreaState::Incomplete && !stopped {
                    self.offline.notice = Some(
                        "This area needs more than one download may fetch. \
                         Resume it to download the rest."
                            .to_owned(),
                    );
                }
            }
            Err(error) => {
                tracing::warn!(%error, "a download stopped");
                if let Err(error) = store.set_state(id, AreaState::Incomplete) {
                    tracing::warn!(%error, "could not mark an area as incomplete");
                }
                self.offline.notice = Some(
                    "The download stopped because the map service can't be reached. \
                     Resume it when you're online."
                        .to_owned(),
                );
            }
        }
        self.offline.reload();
    }

    /// The part of the window that frames the area to download.
    pub fn offline_frame(&self) -> Rectangle {
        let (width, height) = (self.viewport.width as f32, self.viewport.height as f32);
        let side = (width * 0.1).max(72.0);
        let top = if OWN_WINDOW_CONTROLS { 56.0 } else { 60.0 };
        let bottom = 150.0;
        Rectangle {
            x: side,
            y: top,
            width: (width - 2.0 * side).max(40.0),
            height: (height - top - bottom).max(40.0),
        }
    }

    /// The area inside the frame, if all of it is on the map.
    pub fn offline_plan(&self) -> Option<Plan> {
        let frame = self.offline_frame();
        let corners = [
            (frame.x, frame.y),
            (frame.x + frame.width, frame.y),
            (frame.x, frame.y + frame.height),
            (frame.x + frame.width, frame.y + frame.height),
        ];
        let mut points = Vec::with_capacity(4);
        for (x, y) in corners {
            let at = (f64::from(x), f64::from(y)).into();
            points.push(self.camera.screen_to_world(at, self.viewport)?);
        }
        let west = points.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
        let east = points.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max);
        let north = points.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
        let south = points.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max);
        // Into the main copy of the world; the east edge may lie past the date line.
        let shift = west.floor();
        let (a, b) = (
            World::new(west - shift, north.max(0.0)),
            World::new(east - shift, south.min(1.0)),
        );
        Some(Plan {
            corners: [a.to_lon_lat(), b.to_lon_lat()],
            tiles: TileId::count_covering(a, b, DEEPEST),
            bytes: estimate(a, b),
        })
    }

    /// The downloaded areas, below the collections.
    pub fn offline_section(&self) -> Element<'_, AppMessage> {
        let tokens = self.tokens();
        let offline = &self.offline;
        let mut rows = column![].spacing(1);
        let buttons = match (&offline.store, &offline.running) {
            (Some(_), None) => vec![text_button(
                "Download",
                12.0,
                tokens.accent,
                tokens,
                Message::Choose.into(),
            )],
            _ => Vec::new(),
        };
        rows = rows.push(heading("Offline maps", tokens, buttons));
        if let Some(notice) = &offline.notice {
            let content = row![
                Icon::Info.view(17.0, tokens.accent),
                text(notice).size(12.5).color(tokens.text).width(Fill),
                icon_button(Icon::Close, 26.0, tokens, Message::DismissNotice.into()),
            ]
            .spacing(9)
            .align_y(Center);
            let shown = container(content)
                .padding(Padding::new(6.0).left(9))
                .style(move |_| {
                    container::Style::default()
                        .background(tokens.hover)
                        .border(Border::default().rounded(10))
                });
            rows = rows.push(container(shown).padding([2, 0]));
        }
        if offline.store.is_none() {
            rows = rows.push(note("Offline maps can't be kept on this computer.", tokens));
        } else if offline.areas.is_empty() {
            rows = rows.push(note(
                "Download an area to see the map and search it without a network.",
                tokens,
            ));
        }
        for area in &offline.areas {
            rows = rows.push(self.area_row(area));
        }
        rows.into()
    }

    fn area_row<'a>(&'a self, area: &'a Area) -> Element<'a, AppMessage> {
        let tokens = self.tokens();
        let offline = &self.offline;
        let running = offline.running.as_ref().filter(|r| r.area == area.id);
        let detail = match (running, area.state) {
            (Some(running), _) => {
                let kept = running.kept;
                let share = u64::from(kept.tiles) * 100 / u64::from(kept.of.max(1));
                format!("Downloading · {share} % · {}", size(kept.bytes))
            }
            (None, AreaState::Incomplete) => format!("Incomplete · {}", size(area.bytes)),
            (None, _) => size(area.bytes),
        };
        let name = if area.name.is_empty() {
            "Map area"
        } else {
            area.name.as_str()
        };
        let content = row![
            container(Icon::Map.view(18.0, tokens.accent)).center(18),
            column![
                line(text(name).size(13).color(tokens.text)),
                line(text(detail).size(11.5).color(tokens.muted)),
            ]
            .spacing(2),
        ]
        .spacing(11)
        .align_y(Center);
        let shown = list_button(content, tokens, Message::Show(area.id).into());
        let small = |label, color, message: Message| {
            text_button(label, 12.0, color, tokens, message.into())
        };
        let actions: Element<_> = if running.is_some() {
            small("Stop", tokens.accent, Message::Stop)
        } else if offline.deleting == Some(area.id) {
            row![
                small("Delete", tokens.negative, Message::Delete(area.id)),
                small("Cancel", tokens.accent, Message::CancelDelete),
            ]
            .into()
        } else {
            let delete = icon_button(
                Icon::Trash,
                28.0,
                tokens,
                Message::AskDelete(area.id).into(),
            );
            match (area.state, offline.running.is_none()) {
                (AreaState::Incomplete, true) => row![
                    small("Resume", tokens.accent, Message::Resume(area.id)),
                    delete
                ]
                .align_y(Center)
                .into(),
                _ => delete,
            }
        };
        row![container(shown).width(Fill), actions]
            .spacing(2)
            .align_y(Center)
            .into()
    }

    /// Dims the map around the frame, with what downloading it would take below.
    pub fn choosing_view(&self) -> Element<'_, AppMessage> {
        let tokens = self.tokens();
        let frame = self.offline_frame();
        let dim = |width: iced::Length, height: iced::Length| {
            container(space().width(width).height(height)).style(|_| {
                container::Style::default().background(Color::from_rgba(0.0, 0.0, 0.0, 0.3))
            })
        };
        let outline = container(space().width(frame.width).height(frame.height)).style(|_| {
            container::Style::default()
                .border(Border::default().rounded(14).width(2.5).color(Color::WHITE))
        });
        let shade = column![
            dim(Fill, frame.y.into()),
            row![dim(frame.x.into(), Fill), outline, dim(Fill, Fill)].height(frame.height),
            dim(Fill, Fill),
        ];

        let plan = self.offline_plan();
        let allowed = plan.as_ref().is_some_and(Plan::is_allowed);
        let detail = match &plan {
            Some(plan) if plan.is_allowed() => format!(
                "About {} · {} tiles",
                size(plan.bytes),
                thousands(plan.tiles)
            ),
            Some(_) => "Too large to download at once. Zoom in to choose a smaller area.".into(),
            None => "Look straight down to frame an area.".into(),
        };
        let content = column![
            text("Download this area")
                .size(15)
                .font(SEMIBOLD)
                .color(tokens.text),
            text("Move and zoom the map to frame it.")
                .size(12.5)
                .color(tokens.muted),
            text(detail).size(12.5).color(if allowed || plan.is_none() {
                tokens.muted
            } else {
                tokens.negative
            }),
            row![
                space().width(Fill),
                text_button(
                    "Cancel",
                    13.0,
                    tokens.accent,
                    tokens,
                    Message::CancelChoice.into()
                ),
                filled_button("Download", allowed.then_some(Message::Download.into())),
            ]
            .spacing(6)
            .align_y(Center),
        ]
        .spacing(4);
        let card = glass(&self.glass, 16.0, container(content).padding(14).width(330));
        let below = container(card)
            .center_x(Fill)
            .padding(Padding::default().top(frame.y + frame.height + 12.0));
        iced::widget::stack![shade, below]
            .width(Fill)
            .height(Fill)
            .into()
    }
}

/// The main action of a panel, or a faded one when it cannot be used.
fn filled_button<'a>(label: &'a str, on_press: Option<AppMessage>) -> Element<'a, AppMessage> {
    let enabled = on_press.is_some();
    let label = text(label).size(13).font(SEMIBOLD).color(Color::WHITE);
    button(label)
        .padding([7, 14])
        .style(move |_, status| {
            // The same in all styles, as white text needs a dark background.
            let color = match status {
                _ if !enabled => Color {
                    a: 0.45,
                    ..Tokens::LIGHT.accent
                },
                button::Status::Hovered => Color::from_rgb8(0x42, 0x3c, 0xbd),
                button::Status::Pressed => Color::from_rgb8(0x38, 0x33, 0xa3),
                _ => Tokens::LIGHT.accent,
            };
            button::Style {
                background: Some(Background::Color(color)),
                border: Border::default().rounded(10),
                ..button::Style::default()
            }
        })
        .on_press_maybe(on_press)
        .into()
}

/// About how many bytes the tiles between two corners take.
fn estimate(a: World, b: World) -> u64 {
    let mut coarser = 0;
    let mut bytes = 0;
    for (z, size) in (0..=DEEPEST).zip(TILE_BYTES) {
        let up_to = TileId::count_covering(a, b, z);
        bytes += (up_to - coarser) * size;
        coarser = up_to;
    }
    bytes
}

/// A size in megabytes, the way people read it.
fn size(bytes: u64) -> String {
    let megabytes = bytes as f64 / 1_000_000.0;
    match megabytes {
        m if m < 0.1 => "Less than 0.1 MB".to_owned(),
        m if m < 10.0 => format!("{m:.1} MB"),
        m => format!("{m:.0} MB"),
    }
}

/// `12345` becomes `"12,345"`.
fn thousands(number: u64) -> String {
    let digits = number.to_string();
    let mut grouped = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_naturally() {
        assert_eq!(size(20_000), "Less than 0.1 MB");
        assert_eq!(size(2_345_678), "2.3 MB");
        assert_eq!(size(48_600_000), "49 MB");
        assert_eq!(thousands(7), "7");
        assert_eq!(thousands(1_250), "1,250");
        assert_eq!(thousands(1_234_567), "1,234,567");
    }

    #[test]
    fn large_areas_are_refused() {
        let plan = |tiles, bytes| Plan {
            corners: [LonLat::new(0.0, 0.0); 2],
            tiles,
            bytes,
        };
        assert!(plan(1_000, 40_000_000).is_allowed());
        assert!(!plan(1_000, 60_000_000).is_allowed());
        assert!(!plan(3_100, 40_000_000).is_allowed());
        // Potsdam's old town: 23 tiles of which 4.4 MB were downloaded.
        let (a, b) = (LonLat::new(13.0313, 52.4104), LonLat::new(13.0847, 52.3907));
        let bytes = estimate(a.to_world(), b.to_world());
        assert!((3_500_000..5_500_000).contains(&bytes), "{bytes}");
    }

    #[test]
    fn downloaded_names_become_places() {
        let store = Areas::in_memory().unwrap();
        let area = store.create("Here", [LonLat::new(13.0, 52.0); 2]).unwrap();
        let museum = rhumb_tiles::Name {
            name: "Bode-Museum".into(),
            kind: "Museum".into(),
            position: LonLat::new(13.39, 52.52),
        };
        store.replace_names(area, &[museum]).unwrap();
        let found = search(&store, "bode", LonLat::new(13.4, 52.5));
        assert_eq!(found.len(), 1);
        assert_eq!(
            (&*found[0].name, &*found[0].kind),
            ("Bode-Museum", "Museum")
        );
    }
}
