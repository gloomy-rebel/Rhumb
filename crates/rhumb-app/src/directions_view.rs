//! The panel with stops, routes and instructions.

use crate::app::{App, Message as AppMessage};
use crate::directions::{Directions, MAX_STOPS, Message, Planned, Trip};
use crate::finder::FIELD;
use crate::finder_view::{BAR, INSET, field_style, highlight, line, list_rows, note};
use crate::view::{SEMIBOLD, separator};
use iced::widget::{button, column, container, row, space, stack, svg, text, text_input};
use iced::{Background, Border, Center, Color, Element, Fill, Padding};
use rhumb_geo::Units;
use rhumb_services::{Avoid, Route, Step, Travel, Turn};
use rhumb_ui::icon::Icon;
use rhumb_ui::{Tokens, icon_button, list_button, text_button};
use std::fmt::Write;

const CHART: (f64, f64) = (332.0, 56.0);

impl App {
    /// The top row and the part that can be scrolled.
    pub fn directions_view<'a>(
        &'a self,
        directions: &'a Directions,
    ) -> (Element<'a, AppMessage>, Element<'a, AppMessage>) {
        let tokens = self.tokens();
        let bar = row![
            icon_button(Icon::Back, 32.0, tokens, Message::Close.into()),
            text("Directions")
                .size(14)
                .font(SEMIBOLD)
                .color(tokens.text)
                .width(Fill),
        ]
        .spacing(6)
        .padding([0, 7])
        .height(BAR)
        .align_y(Center);

        let mut body = column![
            container(self.travel_choice()).padding([8.0, INSET]),
            self.stops(directions),
            self.options(directions),
        ];
        if let Some(editing) = &directions.editing {
            let rows = list_rows(
                &editing.list,
                &editing.text,
                editing.highlighted,
                tokens,
                |row| Message::Choose(row).into(),
                None,
            );
            let hint = "Type a place or an address, or click the map.";
            body = body
                .push(divider(tokens))
                .push(rows.unwrap_or_else(|| container(note(hint, tokens)).padding(6).into()));
            return (bar.into(), body.into());
        }
        match &directions.trip {
            Trip::Incomplete => {}
            Trip::Pending => {
                body = body
                    .push(divider(tokens))
                    .push(container(note("Finding the best way…", tokens)).padding(6));
            }
            Trip::Failed(problem) => {
                body = body
                    .push(divider(tokens))
                    .push(container(note(problem, tokens)).padding(6));
            }
            Trip::Ready {
                routes,
                chosen,
                step,
            } => {
                body = body
                    .push(divider(tokens))
                    .push(self.routes(routes, *chosen))
                    .push(divider(tokens));
                let route = &routes[*chosen].route;
                if let Some(profile) = profile(route, self.units, tokens) {
                    body = body.push(profile).push(divider(tokens));
                }
                let steps = route.steps.iter().enumerate().map(|(index, item)| {
                    let row = step_row(item, self.units, tokens, index);
                    highlight(row, *step == Some(index), tokens)
                });
                body = body.push(column(steps).spacing(1).padding(6));
            }
        }
        (bar.into(), body.into())
    }

    fn travel_choice(&self) -> Element<'_, AppMessage> {
        let tokens = self.tokens();
        let choice = |travel, icon: Icon, label| {
            let chosen = self.settings.directions.travel == travel;
            let color = if chosen { tokens.accent } else { tokens.muted };
            let content = row![
                icon.view(18.0, color),
                text(label).size(13).font(SEMIBOLD).color(color),
            ]
            .spacing(7)
            .align_y(Center);
            button(container(content).center_x(Fill))
                .padding([7, 4])
                .width(Fill)
                .style(move |_, status| {
                    let is_over =
                        matches!(status, button::Status::Hovered | button::Status::Pressed);
                    let background = if chosen {
                        Some(tokens.accent.scale_alpha(0.14))
                    } else {
                        is_over.then_some(tokens.hover)
                    };
                    button::Style {
                        background: background.map(Background::Color),
                        border: Border::default().rounded(9),
                        ..button::Style::default()
                    }
                })
                .on_press(Message::Travel(travel).into())
        };
        row![
            choice(Travel::Drive, Icon::Car, "Drive"),
            choice(Travel::Walk, Icon::Walk, "Walk"),
            choice(Travel::Cycle, Icon::Bike, "Cycle"),
        ]
        .spacing(4)
        .into()
    }

    fn stops<'a>(&'a self, directions: &'a Directions) -> Element<'a, AppMessage> {
        let tokens = self.tokens();
        let last = directions.stops.len() - 1;
        let rows = directions.stops.iter().enumerate().map(|(index, stop)| {
            let (icon, hint) = match index {
                0 => (Icon::Start, "Start"),
                _ if index == last => (Icon::Finish, "Destination"),
                _ => (Icon::Pin, "Stop on the way"),
            };
            let editing = directions.editing.as_ref();
            let field: Element<_> = match editing.filter(|editing| editing.stop == index) {
                Some(editing) => text_input(hint, &editing.text)
                    .id(FIELD)
                    .size(13)
                    .padding([6, 2])
                    .on_input(|text| Message::Typed(text).into())
                    .on_submit(Message::Submit.into())
                    .style(field_style(tokens))
                    .into(),
                None => {
                    let (label, color) = match stop {
                        Some(place) => (place.name.as_str(), tokens.text),
                        None => (hint, tokens.muted),
                    };
                    button(line(text(label).size(13).color(color)))
                        .padding([6, 2])
                        .width(Fill)
                        .style(|_, _| button::Style::default())
                        .on_press(Message::Edit(index).into())
                        .into()
                }
            };
            let mut content = row![icon.view(16.0, tokens.muted), field]
                .spacing(9)
                .align_y(Center);
            if last > 1 {
                let remove = Message::RemoveStop(index).into();
                content = content.push(icon_button(Icon::Close, 24.0, tokens, remove));
            }
            container(content.padding([1, 9]))
                .style(move |_| {
                    container::Style::default()
                        .background(tokens.hover)
                        .border(Border::default().rounded(9))
                })
                .into()
        });
        row![
            column(rows).spacing(4).width(Fill),
            icon_button(Icon::Swap, 32.0, tokens, Message::Reverse.into()),
        ]
        .spacing(4)
        .align_y(Center)
        .padding(Padding::default().left(INSET).right(6))
        .into()
    }

    fn options(&self, directions: &Directions) -> Element<'_, AppMessage> {
        let tokens = self.tokens();
        let link = |label, message: Message| {
            text_button(label, 12.0, tokens.accent, tokens, message.into())
        };
        let mut links = row![].spacing(2);
        if directions.stops.len() < MAX_STOPS {
            links = links.push(link("Add stop", Message::AddStop));
        }
        links = links
            .push(space().width(Fill))
            .push(link("Options", Message::ToggleOptions));
        let links = links.padding([3, 7]);
        if !directions.shows_options {
            return links.into();
        }

        let avoid = self.settings.directions.avoid;
        let choice = |label, is_on, changed: Avoid| {
            let mark: Element<_> = if is_on {
                Icon::Check.view(12.0, tokens.accent).into()
            } else {
                space().into()
            };
            let tick_box = container(mark).center(16).style(move |_| container::Style {
                border: Border {
                    color: if is_on { tokens.accent } else { tokens.muted },
                    width: 1.2,
                    radius: 4.0.into(),
                },
                ..container::Style::default()
            });
            let label = text(label).size(13).color(tokens.text).width(Fill);
            let content = row![tick_box, label].spacing(10);
            list_button(
                content.align_y(Center),
                tokens,
                Message::Avoid(changed).into(),
            )
        };
        let mut choices = column![].spacing(1).padding([0, 5]);
        if self.settings.directions.travel == Travel::Drive {
            let tolls = Avoid {
                tolls: !avoid.tolls,
                ..avoid
            };
            let highways = Avoid {
                highways: !avoid.highways,
                ..avoid
            };
            choices = choices
                .push(choice("Avoid tolls", avoid.tolls, tolls))
                .push(choice("Avoid highways", avoid.highways, highways));
        }
        let ferries = Avoid {
            ferries: !avoid.ferries,
            ..avoid
        };
        choices = choices.push(choice("Avoid ferries", avoid.ferries, ferries));
        column![links, choices].into()
    }

    fn routes<'a>(&'a self, routes: &'a [Planned], chosen: usize) -> Element<'a, AppMessage> {
        let tokens = self.tokens();
        let rows = routes.iter().enumerate().map(|(index, planned)| {
            let route = &planned.route;
            let mut details = self.units.distance(route.metres);
            if let Some(road) = &route.main_road {
                let _ = write!(details, " · via {road}");
            }
            for (is_true, label) in [(route.has_tolls, "tolls"), (route.has_ferry, "ferry")] {
                if is_true {
                    let _ = write!(details, " · {label}");
                }
            }
            let is_chosen = index == chosen;
            let color = if is_chosen {
                tokens.accent
            } else {
                tokens.text
            };
            let content = column![
                text(duration(route.seconds))
                    .size(16)
                    .font(SEMIBOLD)
                    .color(color),
                line(text(details).size(12).color(tokens.muted)),
            ]
            .spacing(2);
            let row = list_button(content, tokens, Message::ChooseRoute(index).into());
            highlight(row, is_chosen, tokens)
        });
        let mut rows = column(rows).spacing(1).padding(6);
        if self.settings.directions.travel == Travel::Drive {
            rows = rows.push(note("Times don't include traffic.", tokens));
        }
        rows.into()
    }
}

fn divider<'a>(tokens: Tokens) -> Element<'a, AppMessage> {
    container(separator(tokens)).padding([2.0, INSET]).into()
}

fn step_row<'a>(
    step: &'a Step,
    units: Units,
    tokens: Tokens,
    index: usize,
) -> Element<'a, AppMessage> {
    let mut lines = column![text(&step.text).size(13).color(tokens.text)].spacing(2);
    if step.metres >= 5.0 {
        let distance = units.distance(step.metres);
        lines = lines.push(text(distance).size(11.5).color(tokens.muted));
    }
    let content = row![turn_icon(step.turn).view(19.0, tokens.accent), lines]
        .spacing(11)
        .align_y(Center);
    list_button(content, tokens, Message::ChooseStep(index).into())
}

fn turn_icon(turn: Turn) -> Icon {
    match turn {
        Turn::Start => Icon::Start,
        Turn::Finish => Icon::Finish,
        Turn::Straight => Icon::Straight,
        Turn::SlightLeft => Icon::SlightLeft,
        Turn::Left => Icon::TurnLeft,
        Turn::SharpLeft => Icon::SharpLeft,
        Turn::BackLeft => Icon::UturnLeft,
        Turn::SlightRight => Icon::SlightRight,
        Turn::Right => Icon::TurnRight,
        Turn::SharpRight => Icon::SharpRight,
        Turn::BackRight => Icon::UturnRight,
        Turn::Merge => Icon::Merge,
        Turn::Roundabout => Icon::Roundabout,
        Turn::Ferry => Icon::Ferry,
    }
}

/// A time span in the words of everyday life.
fn duration(seconds: f64) -> String {
    let minutes = ((seconds / 60.0).round() as u64).max(1);
    match (minutes / 60, minutes % 60) {
        (0, minutes) => format!("{minutes} min"),
        (hours, 0) => format!("{hours} h"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

/// Shows how the route climbs and descends.
fn profile<'a>(route: &Route, units: Units, tokens: Tokens) -> Option<Element<'a, AppMessage>> {
    let [area, line] = chart(route, tokens.accent)?.map(|picture| {
        svg(svg::Handle::from_memory(picture))
            .width(Fill)
            .height(CHART.1 as f32)
    });
    let (up, down) = route.climb();
    let heights = route.heights.iter().map(|height| height.metres);
    let highest = heights.fold(f64::MIN, f64::max);
    let label = |content: String| text(content).size(11.5).color(tokens.muted);
    let labels = row![
        label(format!("↑ {}", units.height(up))),
        label(format!("↓ {}", units.height(down))),
        space().width(Fill),
        label(format!("Highest point {}", units.height(highest))),
    ]
    .spacing(10);
    // The widget fades the area: iced darkens pixels that are see-through in the picture.
    let chart = stack![area.opacity(0.2_f32), line];
    Some(
        column![chart, labels]
            .spacing(5)
            .padding([8.0, INSET])
            .into(),
    )
}

/// Draws the heights along a route as two pictures: the area below them and their line.
fn chart(route: &Route, color: Color) -> Option<[Vec<u8>; 2]> {
    let [first, .., last] = route.heights.as_slice() else {
        return None;
    };
    let length = last.along - first.along;
    if length <= 0.0 {
        return None;
    }
    let heights = || route.heights.iter().map(|height| height.metres);
    let (low, high) = (
        heights().fold(f64::MAX, f64::min),
        heights().fold(f64::MIN, f64::max),
    );
    // Otherwise a flat street would look like a mountain range.
    let span = (high - low).max(40.0);
    let (width, height) = CHART;
    let mut line = String::new();
    // About one point for every two pixels.
    let every = route.heights.len().div_ceil(160);
    let last_index = route.heights.len() - 1;
    for (index, point) in route.heights.iter().enumerate() {
        if index % every == 0 || index == last_index {
            let x = (point.along - first.along) / length * width;
            let y = height - 3.0 - (point.metres - low) / span * (height - 8.0);
            let _ = write!(line, "{}{x:.1} {y:.1}", if index == 0 { "" } else { "L" });
        }
    }
    let [r, g, b, _] = color.into_rgba8();
    let color = format!("#{r:02x}{g:02x}{b:02x}");
    let picture = |path: String| {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}">{path}</svg>"#
        )
        .into_bytes()
    };
    Some([
        picture(format!(r#"<path d="M{line}V{height}H0Z" fill="{color}"/>"#)),
        picture(format!(
            r#"<path d="M{line}" fill="none" stroke="{color}" stroke-width="1.6" stroke-linejoin="round"/>"#
        )),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use rhumb_services::Height;

    #[test]
    fn durations_are_easy_to_read() {
        assert_eq!(duration(10.0), "1 min");
        assert_eq!(duration(2403.6), "40 min");
        assert_eq!(duration(7200.0), "2 h");
        assert_eq!(duration(4406.0), "1 h 13 min");
    }

    #[test]
    fn profiles_need_some_length() {
        let mut route = Route {
            seconds: 60.0,
            metres: 100.0,
            path: Vec::new(),
            steps: Vec::new(),
            heights: Vec::new(),
            main_road: None,
            has_tolls: false,
            has_ferry: false,
        };
        assert!(chart(&route, Color::BLACK).is_none());
        let height = |along| Height { along, metres: 5.0 };
        route.heights = (0..1000).map(|i| height(f64::from(i))).collect();
        for picture in chart(&route, Color::BLACK).unwrap() {
            let picture = String::from_utf8(picture).unwrap();
            assert!(picture.contains("M0.0 53.0L") && picture.contains("L332.0 53.0"));
            assert!(picture.len() < 3000, "{}", picture.len());
        }
    }
}
