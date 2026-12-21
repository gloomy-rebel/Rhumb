//! The controls that float above the map.

use crate::app::{App, Message, Popover, WindowAction};
use crate::map_view::MapView;
use crate::settings::MapStyle;
use iced::widget::{
    Space, button, column, container, mouse_area, row, rule, shader, space, stack, text, tooltip,
};
use iced::{
    Background, Border, Bottom, Center, Color, Element, Fill, Font, Right, font, mouse, window,
};
use rhumb_geo::scale_bar;
use rhumb_render::Theme;
use rhumb_ui::icon::{Icon, compass};
use rhumb_ui::{Tokens, glass, icon_button, list_button, text_button, tip};

pub const MARGIN: f32 = 14.0;
const CONTROL: f32 = 40.0;
const RADIUS: f32 = 13.0;
const TITLE_BAR: f32 = 38.0;

/// Windows and Linux windows have no native title bar, so the app draws its own controls.
pub const OWN_WINDOW_CONTROLS: bool = cfg!(not(target_os = "macos"));

pub const SEMIBOLD: Font = Font {
    weight: font::Weight::Semibold,
    ..Font::with_name(rhumb_ui::FONT_NAME)
};

impl App {
    pub fn view(&self) -> Element<'_, Message> {
        let map = shader(MapView {
            frame: self.frame.clone(),
            glass: self.glass.clone(),
        })
        .width(Fill)
        .height(Fill);

        let mut layers = stack![Element::from(map).map(Message::Map)];
        if let Some(marker) = self.location_marker() {
            layers = layers.push(marker);
        }
        layers = layers.push(self.bottom_left()).push(self.bottom_right());
        if self.capturing {
            return layers.into();
        }
        if self.is_offline() && !self.offline.choosing {
            layers = layers.push(self.offline_notice());
        }
        if let Some(problems) = self.problem_cards() {
            layers = layers.push(problems);
        }
        if OWN_WINDOW_CONTROLS {
            layers = layers.push(self.title_bar());
        }
        if self.offline.choosing {
            layers = layers.push(self.choosing_view());
        } else {
            layers = layers.push(self.finder_view());
        }
        if OWN_WINDOW_CONTROLS {
            layers = layers.push(resize_edges());
        }
        layers.into()
    }

    fn bottom_left(&self) -> Element<'_, Message> {
        let tokens = self.tokens();
        let scale = scale_bar(
            self.camera.metres_per_pixel(self.viewport),
            110.0,
            self.units.0,
        );
        let bar = container(Space::new().height(3).width(scale.width as f32)).style(move |_| {
            container::Style::default()
                .background(tokens.text)
                .border(Border::default().rounded(2))
        });
        let label = text(crate::i18n::decimals(scale.label))
            .size(11)
            .font(SEMIBOLD)
            .color(tokens.text);
        let content = container(column![label, bar].spacing(4)).padding([7, 11]);
        container(glass(&self.glass, 11.0, content))
            .align_y(Bottom)
            .height(Fill)
            .padding(MARGIN)
            .into()
    }

    fn bottom_right(&self) -> Element<'_, Message> {
        let tokens = self.tokens();
        let left = tooltip::Position::Left;
        let group = |content| glass(&self.glass, RADIUS, content);
        let single = |icon, label, message| {
            group(tip(
                icon_button(icon, CONTROL, tokens, message),
                label,
                left,
            ))
        };

        let needle = container(compass(24.0, self.camera.bearing as f32)).center(CONTROL);
        let north = button(needle)
            .padding(0)
            .style(move |_, status| button::Style {
                background: matches!(status, button::Status::Hovered | button::Status::Pressed)
                    .then_some(Background::Color(tokens.hover)),
                border: Border::default().rounded(11),
                ..button::Style::default()
            })
            .on_press(Message::FaceNorth);
        let flat = self.motion.target_pitch(&self.camera) < 0.01;
        let label = text(if flat { "3D" } else { "2D" })
            .size(13)
            .font(SEMIBOLD)
            .color(tokens.text);
        let tilt = button(container(label).center(CONTROL))
            .padding(0)
            .style(move |_, status| button::Style {
                background: matches!(status, button::Status::Hovered | button::Status::Pressed)
                    .then_some(Background::Color(tokens.hover)),
                border: Border::default().rounded(11),
                ..button::Style::default()
            })
            .on_press(Message::Toggle3d);
        let tilt_tip = if flat {
            tr!("tilt-map")
        } else {
            tr!("look-down")
        };
        let zoom = column![
            tip(
                icon_button(Icon::Plus, CONTROL, tokens, Message::ZoomIn),
                tr!("zoom-in"),
                left
            ),
            container(separator(tokens)).padding([0, 9]).width(CONTROL),
            tip(
                icon_button(Icon::Minus, CONTROL, tokens, Message::ZoomOut),
                tr!("zoom-out"),
                left
            ),
        ];
        let locate_tip = match self.location.as_ref().map(|location| location.status) {
            Some(rhumb_location::Status::Found(_)) => tr!("go-to-location"),
            Some(rhumb_location::Status::Waiting) => tr!("finding-location"),
            Some(_) => tr!("hide-message"),
            None => tr!("show-location"),
        };
        let locate_colour = if self.location.as_ref().is_some_and(|l| l.fix().is_some()) {
            tokens.accent
        } else {
            tokens.text
        };
        let locate = button(container(Icon::Locate.view(19.0, locate_colour)).center(CONTROL))
            .padding(0)
            .style(move |_, status| button::Style {
                background: matches!(status, button::Status::Hovered | button::Status::Pressed)
                    .then_some(Background::Color(tokens.hover)),
                border: Border::default().rounded(11),
                ..button::Style::default()
            })
            .on_press(Message::Locate);
        let controls = column![
            group(tip(locate, locate_tip, left)),
            group(tip(north, tr!("face-north"), left)),
            group(tip(tilt, tilt_tip, left)),
            single(
                Icon::Layers,
                tr!("map-style"),
                Message::Toggle(Popover::Styles)
            ),
            group(zoom.into()),
        ]
        .spacing(9);

        let popover = match self.popover {
            Some(Popover::Styles) => self.styles(),
            Some(Popover::Credits) => self.credits(),
            None => space().into(),
        };
        let attribution = text_button(
            if self.map.ground().has_imagery() {
                "© OpenStreetMap · EOxCloudless 2016 by EOX · Copernicus Sentinel data 2016 & 2017"
            } else if self.shades_hills() {
                "© OpenStreetMap · OpenMapTiles · OpenFreeMap · Mapterhorn"
            } else {
                "© OpenStreetMap · OpenMapTiles · OpenFreeMap"
            },
            11.0,
            tokens.muted,
            tokens,
            Message::Toggle(Popover::Credits),
        );
        let credits = glass(&self.glass, 9.0, attribution);
        // A picture of the map keeps its credits, which its licences ask for.
        let content = if self.capturing {
            column![credits]
        } else {
            column![row![popover, controls].spacing(10).align_y(Bottom), credits]
        }
        .spacing(9)
        .align_x(Right);
        container(content)
            .align_x(Right)
            .align_y(Bottom)
            .width(Fill)
            .height(Fill)
            .padding(MARGIN)
            .into()
    }

    fn styles(&self) -> Element<'_, Message> {
        let tokens = self.tokens();
        let offered = MapStyle::ALL
            .into_iter()
            .filter(|style| self.has_imagery() || !style.ground().has_imagery());
        let choices = offered.map(|style| {
            let mark: Element<_> = if style == self.settings.style {
                Icon::Check.view(16.0, tokens.accent).into()
            } else {
                space().width(16).into()
            };
            let content = row![
                swatch(style),
                text(style.label()).size(13).color(tokens.text).width(Fill),
                mark,
            ]
            .spacing(11)
            .align_y(Center);
            list_button(content, tokens, Message::ChooseStyle(style))
        });
        let content = column![
            heading(tr!("map-style"), tokens),
            column(choices.collect::<Vec<_>>()).spacing(1)
        ]
        .spacing(6);
        glass(&self.glass, 16.0, container(content).padding(9).width(214))
    }

    fn credits(&self) -> Element<'_, Message> {
        let tokens = self.tokens();
        let note = |content| text(content).size(12).color(tokens.muted);
        let link = |label: &'static str, url| {
            text_button(label, 12.0, tokens.accent, tokens, Message::OpenLink(url))
        };
        let links = column![
            link(tr!("credit-osm"), "https://www.openstreetmap.org/copyright"),
            link("OpenMapTiles", "https://www.openmaptiles.org/"),
            link("OpenFreeMap", "https://openfreemap.org/"),
            link(tr!("credit-imagery"), "https://cloudless.eox.at/"),
            link(
                tr!("credit-elevation"),
                "https://mapterhorn.com/attribution"
            ),
            link(tr!("credit-search"), "https://photon.komoot.io/"),
            link(tr!("credit-routes"), "https://www.fossgis.de/"),
            link(tr!("credit-transit"), "https://transitous.org/sources/"),
            link("Overpass API", "https://overpass-api.de/"),
            link(tr!("credit-wikipedia"), "https://www.wikipedia.org/"),
            link(tr!("credit-typeface"), "https://rsms.me/inter/"),
        ];
        let content = column![
            heading(concat!("Rhumb ", env!("CARGO_PKG_VERSION")), tokens),
            container(note(tr!("credits-intro"))).padding([0, 9]),
            container(links).padding([0, 2]),
            container(note(tr!("credits-imagery-note"))).padding([0, 9]),
        ]
        .spacing(5);
        glass(&self.glass, 16.0, container(content).padding(9).width(240))
    }

    fn offline_notice(&self) -> Element<'_, Message> {
        let tokens = self.tokens();
        let content = row![
            Icon::Info.view(17.0, tokens.accent),
            text(if self.offline.has_ready() {
                tr!("offline-areas-work")
            } else {
                tr!("offline-trying")
            })
            .size(13)
            .color(tokens.text),
        ]
        .spacing(9)
        .align_y(Center);
        let notice = glass(&self.glass, 12.0, container(content).padding([9, 14]));
        // Beside the search panel, so that it covers neither.
        container(notice)
            .center_x(Fill)
            .padding(iced::padding::top(TITLE_BAR + 6.0).left(crate::finder::PANEL as f32))
            .into()
    }

    /// Says what is wrong with the files of the user, and why the position can't be shown.
    fn problem_cards(&self) -> Option<Element<'_, Message>> {
        let file = self.problems.first();
        let file =
            file.map(|text| self.problem_card(tr!("problem"), text, Message::DismissProblem));
        let location = self.location_problem();
        let location =
            location.map(|text| self.problem_card(tr!("location"), text, Message::Locate));
        if file.is_none() && location.is_none() {
            return None;
        }
        let top = if OWN_WINDOW_CONTROLS { 50.0 } else { 44.0 };
        let cards = column![file, location].spacing(8);
        Some(
            container(cards)
                .center_x(Fill)
                .padding(iced::padding::top(top).left(crate::finder::PANEL as f32))
                .into(),
        )
    }

    fn problem_card<'a>(
        &'a self,
        title: &'a str,
        problem: &'a str,
        close: Message,
    ) -> Element<'a, Message> {
        let tokens = self.tokens();
        let content = row![
            Icon::Info.view(17.0, tokens.negative),
            column![
                text(title).size(13).font(SEMIBOLD).color(tokens.text),
                text(problem)
                    .size(12.5)
                    .color(tokens.text)
                    // Paths of files have few places to break.
                    .wrapping(text::Wrapping::WordOrGlyph),
            ]
            .spacing(2)
            .width(Fill),
            icon_button(Icon::Close, 26.0, tokens, close),
        ]
        .spacing(9)
        .align_y(Center);
        let content = container(content).padding([9, 12]).width(340);
        glass(&self.glass, 12.0, content)
    }

    fn title_bar(&self) -> Element<'_, Message> {
        let tokens = self.tokens();
        let control = |icon, action| icon_button(icon, 30.0, tokens, Message::Window(action));
        let controls = row![
            control(Icon::Minimize, WindowAction::Minimize),
            control(Icon::Maximize, WindowAction::ToggleMaximize),
            control(Icon::Close, WindowAction::Close),
        ];
        let handle = mouse_area(space().width(Fill).height(TITLE_BAR))
            .on_press(Message::Window(WindowAction::Drag))
            .on_double_click(Message::Window(WindowAction::ToggleMaximize));
        row![
            handle,
            container(glass(&self.glass, 10.0, controls)).padding(iced::padding::top(8).right(8)),
        ]
        .into()
    }
}

fn heading<'a>(label: &'a str, tokens: Tokens) -> Element<'a, Message> {
    container(text(label).size(13).font(SEMIBOLD).color(tokens.text))
        .padding([4, 9])
        .into()
}

pub fn separator<'a>(tokens: Tokens) -> Element<'a, Message> {
    rule::horizontal(1)
        .style(move |_| rule::Style {
            color: tokens.separator,
            radius: 0.0.into(),
            fill_mode: rule::FillMode::Full,
            snap: true,
        })
        .into()
}

/// A tiny impression of a map style.
fn swatch<'a>(style: MapStyle) -> Element<'a, Message> {
    let stripes = |theme: &Theme| {
        let c = &theme.colors;
        [c.land, c.wood, c.primary, c.water]
    };
    let colors = if style.ground().has_imagery() {
        // Forest, fields, a road and the sea as they look from above.
        let earth: [[u8; 3]; 4] = [
            [0x2f, 0x4a, 0x2c],
            [0x8a, 0x86, 0x5c],
            [0xf4, 0xf1, 0xe8],
            [0x1c, 0x3d, 0x5a],
        ];
        let road = if style == MapStyle::Hybrid { 2 } else { 1 };
        let mut colors =
            earth.map(|[r, g, b]| rhumb_render::Color([r, g, b].map(|v| f32::from(v) / 255.0)));
        colors[2] = colors[road];
        colors
    } else if style == MapStyle::Automatic {
        let (day, night) = (stripes(&Theme::daylight()), stripes(&Theme::midnight()));
        [day[0], day[3], night[3], night[0]]
    } else {
        stripes(&style.theme(false))
    };
    let [first, .., last] = colors;
    let cells = colors.map(|color| {
        let [r, g, b] = color.0;
        let radius =
            Border::default().rounded(
                iced::border::left(if color == first { 6.0 } else { 0.0 })
                    .right(if color == last { 6.0 } else { 0.0 }),
            );
        container(space().width(9).height(24))
            .style(move |_| {
                container::Style::default()
                    .background(Color::from_rgb(r, g, b))
                    .border(radius)
            })
            .into()
    });
    container(row(cells))
        .style(|_| {
            container::Style::default().border(
                Border::default()
                    .rounded(6)
                    .width(1)
                    .color(Color::from_rgba8(0x80, 0x88, 0x99, 0.45)),
            )
        })
        .padding(1)
        .into()
}

/// Invisible strips along the window's edges for resizing it.
fn resize_edges<'a>() -> Element<'a, Message> {
    use mouse::Interaction as I;
    use window::Direction as D;
    const EDGE: f32 = 5.0;
    const CORNER: f32 = 12.0;
    let strip = |width: iced::Length, height: iced::Length, direction, interaction| {
        mouse_area(space().width(width).height(height))
            .on_press(Message::Window(WindowAction::Resize(direction)))
            .interaction(interaction)
    };
    let (edge, corner) = (EDGE.into(), CORNER.into());
    column![
        row![
            strip(corner, edge, D::NorthWest, I::ResizingDiagonallyDown),
            strip(Fill, edge, D::North, I::ResizingVertically),
            strip(corner, edge, D::NorthEast, I::ResizingDiagonallyUp),
        ],
        row![
            strip(edge, Fill, D::West, I::ResizingHorizontally),
            space().width(Fill),
            strip(edge, Fill, D::East, I::ResizingHorizontally),
        ]
        .height(Fill),
        row![
            strip(corner, edge, D::SouthWest, I::ResizingDiagonallyUp),
            strip(Fill, edge, D::South, I::ResizingVertically),
            strip(corner, edge, D::SouthEast, I::ResizingDiagonallyDown),
        ],
    ]
    .into()
}
