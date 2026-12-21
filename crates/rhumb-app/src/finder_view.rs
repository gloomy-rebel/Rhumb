//! The command bar with its lists and the place card.

use crate::app::{App, Message as AppMessage};
use crate::directions;
use crate::finder::{Card, FIELD, List, Lookup, Message, Origin, PANEL};
use crate::view::{MARGIN, OWN_WINDOW_CONTROLS, SEMIBOLD, separator};
use iced::widget::{
    button, column, container, image, row, scrollable, space, text, text::Wrapping, text_input,
    tooltip,
};
use iced::{Background, Border, Center, Color, ContentFit, Element, Fill, Font, Padding, Shrink};
use rhumb_geo::plus_code;
use rhumb_services::{Article, Facts, Hours, Place, Status};
use rhumb_ui::icon::Icon;
use rhumb_ui::{Tokens, glass, icon_button, list_button, text_button, tip};

pub const BAR: f32 = 44.0;
/// Space for the window's own buttons on macOS.
const TOP: f32 = if OWN_WINDOW_CONTROLS { MARGIN } else { 40.0 };
pub const INSET: f32 = 14.0;

impl App {
    pub fn finder_view(&self) -> Element<'_, AppMessage> {
        let tokens = self.tokens();
        let (bar, body) = match (&self.directions, &self.finder.card) {
            (Some(directions), _) => {
                let (bar, body) = self.directions_view(directions);
                (bar, Some(body))
            }
            (None, Some(card)) => (self.bar(), Some(self.card(card))),
            (None, None) => match &self.library.shown {
                Some(shown) => (self.shelf_bar(shown), Some(self.shelf_view(shown))),
                None => (self.bar(), self.list()),
            },
        };
        let mut panel = column![bar];
        if let Some(body) = body {
            // The bar, both margins and the scale bar below stay visible.
            let room = self.viewport.height as f32 - TOP - BAR - 80.0;
            let body = scrollable(body)
                .direction(scrollable::Direction::Vertical(
                    scrollable::Scrollbar::new()
                        .width(5)
                        .scroller_width(5)
                        .margin(3),
                ))
                .style(move |theme, status| scroll_style(theme, status, tokens))
                .width(Fill);
            panel = panel
                .push(container(separator(tokens)).padding([0.0, INSET]))
                .push(container(body).max_height(room.max(120.0)));
        }
        let width = PANEL as f32 - MARGIN;
        container(glass(&self.glass, 16.0, container(panel).width(width)))
            .padding(Padding::default().top(TOP).left(MARGIN))
            .into()
    }

    fn bar(&self) -> Element<'_, AppMessage> {
        let tokens = self.tokens();
        let finder = &self.finder;
        let has_results = matches!(finder.list, List::Results(_));
        let has_shelf = self.library.shown.is_some();
        let start: Element<_> = if finder.card.is_some() && (has_results || has_shelf) {
            icon_button(Icon::Back, 32.0, tokens, Message::Back.into())
        } else {
            container(Icon::Search.view(17.0, tokens.muted))
                .center(32)
                .into()
        };
        let field: Element<_> = if finder.is_open {
            text_input(tr!("search-placeholder"), &finder.query)
                .id(FIELD)
                .size(14)
                .padding([6, 2])
                .on_input(|query| Message::Typed(query).into())
                .on_submit(Message::Submit.into())
                .style(field_style(tokens))
                .into()
        } else {
            let (label, color) = if finder.query.is_empty() {
                (tr!("search-placeholder"), tokens.muted)
            } else {
                (finder.query.as_str(), tokens.text)
            };
            button(line(text(label).size(14).color(color)))
                .padding([6, 2])
                .width(Fill)
                .style(|_, _| button::Style::default())
                .on_press(Message::Open.into())
                .into()
        };
        let in_use = finder.is_open || finder.card.is_some() || !finder.query.is_empty();
        let end: Element<_> = if in_use {
            icon_button(Icon::Close, 30.0, tokens, Message::Clear.into())
        } else {
            let key = if cfg!(target_os = "macos") {
                "⌘K"
            } else {
                tr!("search-shortcut")
            };
            let open = directions::Message::Open.into();
            row![
                text(key).size(11).color(tokens.muted),
                tip(
                    icon_button(Icon::Directions, 32.0, tokens, open),
                    tr!("directions"),
                    tooltip::Position::Bottom,
                ),
            ]
            .spacing(4)
            .align_y(Center)
            .into()
        };
        row![start, field, end]
            .spacing(4)
            .padding([0, 7])
            .height(BAR)
            .align_y(Center)
            .into()
    }

    fn list(&self) -> Option<Element<'_, AppMessage>> {
        let finder = &self.finder;
        let rows = list_rows(
            &finder.list,
            &finder.query,
            finder.highlighted,
            self.tokens(),
            |row| Message::Choose(row).into(),
            Some(Message::ClearRecent.into()),
        );
        // An empty field shows the library before the recent places.
        let is_home = finder.is_open
            && finder.query.trim().is_empty()
            && matches!(finder.list, List::Suggestions(_));
        if !is_home {
            return rows;
        }
        Some(column![self.library_sections()].push(rows).into())
    }

    fn card<'a>(&'a self, card: &'a Card) -> Element<'a, AppMessage> {
        let tokens = self.tokens();
        let place = &card.place;
        let mut content = column![].spacing(12);
        if let Some(photo) = &card.photo {
            content = content.push(
                image(photo.clone())
                    .width(Fill)
                    .height(164)
                    .content_fit(ContentFit::Cover)
                    .border_radius(10),
            );
        }

        let mut title = column![text(&place.name).size(19).font(SEMIBOLD).color(tokens.text)];
        let subtitle = match &*place.address.city {
            _ if place.name == place.kind => place.address.city.clone(),
            "" => place.kind.clone(),
            city if city == place.name => place.kind.clone(),
            city => tr!("kind-in-city", kind = place.kind.as_str(), city = city),
        };
        if !subtitle.is_empty() {
            title = title.push(text(subtitle).size(13).color(tokens.muted));
        }
        content = content.push(title.spacing(3));
        let mut sections = column![container(content).padding(Padding::new(INSET).bottom(6))];

        let actions = row![directions_button(), self.save_buttons(place)].spacing(8);
        sections = sections.push(container(actions).padding([4.0, INSET]));
        if let Some(library) = self.card_library(place) {
            sections = sections.push(container(library).padding(Padding::default().top(6)));
        }
        match &card.departures {
            Lookup::Done(departures) => {
                let departures = self.departures(departures);
                sections = sections.push(container(departures).padding([6, 5]));
            }
            Lookup::Pending => {
                let pending = note(tr!("looking-up-departures"), tokens);
                sections = sections.push(container(pending).padding([6, 5]));
            }
            Lookup::Failed => {
                let failed = note(tr!("departures-failed"), tokens);
                sections = sections.push(container(failed).padding([6, 5]));
            }
            Lookup::Missing => {}
        }

        // Rows have their own margin, so they need less space around them.
        if let Some(hours) = &card.hours {
            let hours = opening_hours(hours, card.shows_week, tokens);
            sections = sections.push(container(hours).padding([0, 5]));
        }
        if let Lookup::Done(article) = &card.article {
            let summary = container(summary(article, tokens));
            sections = sections.push(summary.padding(Padding::new(INSET).top(6).bottom(6)));
        }

        let mut rows = column![].spacing(1);
        for detail in self.details(place, &card.facts) {
            rows = rows.push(detail);
        }
        let status = match &card.facts {
            Lookup::Pending => Some(tr!("looking-up-details")),
            Lookup::Failed => Some(tr!("details-failed")),
            Lookup::Missing | Lookup::Done(_) => None,
        };
        if let Some(status) = status {
            rows = rows.push(note(status, tokens));
        }
        sections
            .push(container(rows).padding(Padding::new(5.0).top(0)))
            .into()
    }

    /// The rows with facts that can be copied or opened.
    fn details<'a>(&'a self, place: &Place, facts: &Lookup<Facts>) -> Vec<Element<'a, AppMessage>> {
        let tokens = self.tokens();
        let copy = |icon, what: &'static str, shown: String, copied: String| {
            let is_copied = self.finder.copied == Some(what);
            let hint = if is_copied { tr!("copied") } else { what };
            let color = if is_copied {
                tokens.accent
            } else {
                tokens.muted
            };
            detail_row(
                icon,
                shown,
                hint.to_owned(),
                color,
                tokens,
                Message::Copy(what, copied),
            )
        };
        let mut rows = Vec::new();
        let lines = place.address.lines();
        if !lines.is_empty() {
            rows.push(copy(
                Icon::Home,
                tr!("address"),
                lines.join("\n"),
                lines.join("\n"),
            ));
        }
        if let Lookup::Done(facts) = facts {
            if let Some(website) = &facts.website {
                let shown = website
                    .trim_start_matches("https://")
                    .trim_start_matches("http://")
                    .trim_start_matches("www.")
                    .split(['/', '?'])
                    .next()
                    .unwrap_or_default();
                rows.push(detail_row(
                    Icon::Globe,
                    shown.to_owned(),
                    tr!("website").to_owned(),
                    tokens.muted,
                    tokens,
                    Message::OpenPage(website.clone()),
                ));
            }
            if let Some(phone) = &facts.phone {
                rows.push(copy(
                    Icon::Phone,
                    tr!("phone"),
                    phone.clone(),
                    phone.clone(),
                ));
            }
        }
        let position = place.position.to_degrees_text();
        rows.push(copy(
            Icon::Pin,
            tr!("coordinates"),
            position.clone(),
            position,
        ));
        let code = plus_code(place.position);
        rows.push(copy(Icon::Grid, tr!("plus-code"), code.clone(), code));
        rows.push(copy(
            Icon::Link,
            tr!("link-to-share"),
            tr!("copy-link").to_owned(),
            place.link(),
        ));
        rows.push(copy(
            Icon::Copy,
            tr!("for-other-apps"),
            tr!("copy-geo").to_owned(),
            place.position.to_geo_uri(),
        ));
        rows
    }
}

/// A list with everything that can be chosen, or nothing if it would be empty.
pub fn list_rows<'a>(
    list: &'a List,
    query: &'a str,
    highlighted: Option<usize>,
    tokens: Tokens,
    choose: fn(usize) -> AppMessage,
    clear: Option<AppMessage>,
) -> Option<Element<'a, AppMessage>> {
    let is_highlighted = |index| highlighted == Some(index);
    let mut rows = column![].spacing(1);
    match list {
        List::Empty => return None,
        List::Suggestions(items) if items.is_empty() && query.trim().is_empty() => {
            return None;
        }
        List::Suggestions(items) => {
            if query.trim().is_empty() {
                let title = text(tr!("recent"))
                    .size(12)
                    .font(SEMIBOLD)
                    .color(tokens.muted);
                let mut heading = row![title, space().width(Fill)]
                    .align_y(Center)
                    .padding(Padding::default().left(9).right(2));
                if let Some(clear) = clear {
                    let accent = tokens.accent;
                    heading = heading.push(text_button(tr!("clear"), 12.0, accent, tokens, clear));
                }
                rows = rows.push(heading);
            }
            for (index, item) in items.iter().enumerate() {
                let icon = match item.source {
                    Origin::Recent => Icon::Recent,
                    Origin::Position => Icon::Grid,
                    Origin::Map { .. } => Icon::Pin,
                };
                rows = rows.push(place_row(
                    icon,
                    &item.place,
                    tokens,
                    is_highlighted(index),
                    choose(index),
                ));
            }
            let query = query.trim();
            if !query.is_empty() {
                let label = tr!("search-for", query = query);
                let content = row![
                    Icon::Search.view(18.0, tokens.accent),
                    line(text(label).size(13).color(tokens.accent)),
                    text("↵").size(13).color(tokens.muted),
                ]
                .spacing(11)
                .align_y(Center);
                let row = items.len();
                rows = rows.push(highlight(
                    list_button(content, tokens, choose(row)),
                    is_highlighted(row),
                    tokens,
                ));
            }
        }
        List::Searching => rows = rows.push(note(tr!("searching"), tokens)),
        List::Problem(problem) => rows = rows.push(note(problem, tokens)),
        List::Results(places) => {
            for (index, place) in places.iter().enumerate() {
                rows = rows.push(place_row(
                    Icon::Pin,
                    place,
                    tokens,
                    is_highlighted(index),
                    choose(index),
                ));
            }
        }
    }
    Some(rows.padding(6).into())
}

/// A text field without a frame of its own.
pub fn field_style(
    tokens: Tokens,
) -> impl Fn(&iced::Theme, text_input::Status) -> text_input::Style {
    move |_, _| text_input::Style {
        background: Background::Color(Color::TRANSPARENT),
        border: Border::default(),
        icon: tokens.muted,
        placeholder: tokens.muted,
        value: tokens.text,
        selection: tokens.accent.scale_alpha(0.28),
    }
}

/// The button that plans a way to the open place.
fn directions_button<'a>() -> Element<'a, AppMessage> {
    let content = row![
        Icon::Directions.view(17.0, Color::WHITE),
        text(tr!("directions"))
            .size(13)
            .font(SEMIBOLD)
            .color(Color::WHITE),
    ];
    button(content.spacing(7).align_y(Center))
        .padding([7, 13])
        .style(|_, status| {
            // The same in all styles, as white text needs a dark background.
            let color = match status {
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
        .on_press(directions::Message::Open.into())
        .into()
}

fn detail_row<'a>(
    icon: Icon,
    shown: String,
    hint: String,
    hint_color: Color,
    tokens: Tokens,
    message: Message,
) -> Element<'a, AppMessage> {
    let content = row![
        icon.view(18.0, tokens.muted),
        column![
            text(shown).size(13).color(tokens.text),
            text(hint).size(11).color(hint_color),
        ]
        .spacing(1)
        .width(Fill),
    ]
    .spacing(11)
    .align_y(Center);
    list_button(content, tokens, message.into())
}

fn opening_hours<'a>(
    hours: &'a Hours,
    shows_week: bool,
    tokens: Tokens,
) -> Element<'a, AppMessage> {
    let (label, color) = match &hours.status {
        Status::AlwaysOpen => (tr!("always-open").to_owned(), tokens.positive),
        Status::Open(Some(time)) => (tr!("open-until", time = time.as_str()), tokens.positive),
        Status::Open(None) => (tr!("open").to_owned(), tokens.positive),
        Status::Closed(Some(time)) => (tr!("closed-until", time = time.as_str()), tokens.negative),
        Status::Closed(None) => (tr!("closed").to_owned(), tokens.negative),
        Status::Unclear => (tr!("hours-vary").to_owned(), tokens.muted),
    };
    let arrow = if shows_week { Icon::Up } else { Icon::Down };
    let head = row![
        Icon::Clock.view(17.0, color),
        text(label).size(13).font(SEMIBOLD).color(color).width(Fill),
        arrow.view(15.0, tokens.muted),
    ]
    .spacing(10)
    .align_y(Center);
    let head = list_button(head, tokens, Message::ToggleHours.into());
    if !shows_week {
        return head;
    }
    let days = hours.week.iter().map(|day| {
        row![
            text(day.name).size(12).color(tokens.muted).width(92),
            text(&day.hours).size(12).color(tokens.text).width(Fill),
        ]
        .into()
    });
    let days = column(days)
        .spacing(4)
        .padding(Padding::default().left(36).right(9));
    column![head, days].spacing(4).into()
}

fn summary(article: &Article, tokens: Tokens) -> Element<'_, AppMessage> {
    let link = |label, page: &str| {
        button(text(label).size(11.5).color(tokens.accent))
            .padding([3, 0])
            .style(|_, _| button::Style::default())
            .on_press(Message::OpenPage(page.to_owned()).into())
    };
    let mut links = row![link(tr!("wikipedia-licence"), &article.url)].spacing(14);
    if let Some(page) = &article.photo_page {
        links = links.push(link(tr!("photo-credit"), page));
    }
    column![
        text(&article.extract)
            .size(12.5)
            .line_height(1.45)
            .color(tokens.text),
        links,
    ]
    .spacing(4)
    .into()
}

fn place_row<'a>(
    icon: Icon,
    place: &'a Place,
    tokens: Tokens,
    highlighted: bool,
    message: AppMessage,
) -> Element<'a, AppMessage> {
    let summary = place.summary();
    let detail = match (place.kind.is_empty(), summary.is_empty()) {
        (false, false) => format!("{} · {summary}", place.kind),
        (false, true) => place.kind.clone(),
        _ => summary,
    };
    let content = row![
        icon.view(18.0, tokens.muted),
        column![
            line(text(&place.name).size(13).color(tokens.text)),
            line(text(detail).size(11.5).color(tokens.muted)),
        ]
        .spacing(2),
    ]
    .spacing(11)
    .align_y(Center);
    let row = list_button(content, tokens, message);
    highlight(row, highlighted, tokens)
}

pub fn highlight<'a>(
    content: Element<'a, AppMessage>,
    highlighted: bool,
    tokens: Tokens,
) -> Element<'a, AppMessage> {
    container(content)
        .style(move |_| {
            let style = container::Style::default().border(Border::default().rounded(10));
            if highlighted {
                style.background(tokens.hover)
            } else {
                style
            }
        })
        .into()
}

/// Cuts off text that is too long for one line.
pub fn line<'a>(text: iced::widget::Text<'a>) -> Element<'a, AppMessage> {
    container(text.wrapping(Wrapping::None))
        .width(Fill)
        .height(Shrink)
        .clip(true)
        .into()
}

pub fn note(content: &str, tokens: Tokens) -> Element<'_, AppMessage> {
    container(
        text(content)
            .size(12.5)
            .font(Font::with_name(rhumb_ui::FONT_NAME))
            .color(tokens.muted),
    )
    .padding([8, 9])
    .into()
}

fn scroll_style(
    theme: &iced::Theme,
    status: scrollable::Status,
    tokens: Tokens,
) -> scrollable::Style {
    let mut style = scrollable::default(theme, status);
    for rail in [&mut style.vertical_rail, &mut style.horizontal_rail] {
        rail.background = None;
        rail.scroller.background = Background::Color(tokens.muted.scale_alpha(0.45));
        rail.scroller.border = Border::default().rounded(3);
    }
    style
}
