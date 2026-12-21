//! Pieces that show public transport: line badges, times and departures.

use crate::app::{App, Message as AppMessage};
use crate::finder_view::line;
use crate::view::SEMIBOLD;
use iced::widget::{column, container, row, text};
use iced::{Border, Center, Color, Element, Fill, Right};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use rhumb_services::{Departure, Line, Vehicle, When};
use rhumb_ui::Tokens;
use rhumb_ui::icon::Icon;

/// A badge with a line's name in its colours.
pub fn badge<'a>(line: &'a Line, vehicle: Vehicle, tokens: Tokens) -> Element<'a, AppMessage> {
    let background = line
        .color
        .map_or(tokens.muted, |[r, g, b]| Color::from_rgb8(r, g, b));
    let foreground = match line.text_color {
        Some([r, g, b]) if contrast([r, g, b], background) => Color::from_rgb8(r, g, b),
        _ => readable_on(background),
    };
    let name = if line.name.is_empty() {
        vehicle_name(vehicle)
    } else {
        &line.name
    };
    container(text(name).size(11.5).font(SEMIBOLD).color(foreground))
        .padding([1, 6])
        .style(move |_| {
            container::Style::default()
                .background(background)
                .border(Border::default().rounded(5))
        })
        .into()
}

/// Whether a line's own text colour can be read on its background.
fn contrast([r, g, b]: [u8; 3], background: Color) -> bool {
    let text = Color::from_rgb8(r, g, b);
    (luminance(text) - luminance(background)).abs() > 0.3
}

fn readable_on(background: Color) -> Color {
    if luminance(background) > 0.55 {
        Color::from_rgb8(0x1a, 0x1c, 0x22)
    } else {
        Color::WHITE
    }
}

fn luminance(color: Color) -> f32 {
    0.2126 * color.r + 0.7152 * color.g + 0.0722 * color.b
}

pub fn vehicle_icon(vehicle: Vehicle) -> Icon {
    match vehicle {
        Vehicle::Bus | Vehicle::Coach => Icon::Bus,
        Vehicle::Tram => Icon::Tram,
        Vehicle::Ferry => Icon::Ferry,
        _ => Icon::Transit,
    }
}

fn vehicle_name(vehicle: Vehicle) -> &'static str {
    match vehicle {
        Vehicle::Bus => tr!("bus"),
        Vehicle::Coach => tr!("coach"),
        Vehicle::Tram => tr!("tram"),
        Vehicle::Subway => tr!("subway"),
        Vehicle::Suburban | Vehicle::Regional | Vehicle::LongDistance => tr!("train"),
        Vehicle::Ferry => tr!("ferry-line"),
        Vehicle::Plane => tr!("plane"),
        Vehicle::Lift => tr!("lift"),
        Vehicle::Other => tr!("line"),
    }
}

/// A platform or track, which some operators already name in full, such as "Pos. 4".
pub fn platform(track: &str) -> String {
    if track.starts_with(|letter: char| letter.is_ascii_digit()) {
        tr!("platform", track = track)
    } else {
        track.to_owned()
    }
}

/// Whole minutes from now until `moment`, rounded down.
fn minutes_until(moment: Timestamp, now: Timestamp) -> i64 {
    moment.duration_since(now).as_secs().div_euclid(60)
}

impl App {
    /// A time from a timetable, coloured when it is live, with the delay.
    pub fn when<'a>(&self, when: When, zone: &TimeZone, tokens: Tokens) -> Element<'a, AppMessage> {
        let clock = self.clock.at(when.expected, zone);
        timed(clock, when, tokens, 13.0)
    }

    pub fn departures<'a>(&self, departures: &'a [Departure]) -> Element<'a, AppMessage> {
        let tokens = self.tokens();
        let now = Timestamp::now();
        let several_stops = departures
            .windows(2)
            .any(|pair| pair[0].stop != pair[1].stop);
        let rows = departures.iter().map(|departure| {
            let mut below = Vec::new();
            if several_stops {
                below.push(departure.stop.clone());
            }
            if let Some(track) = &departure.track {
                below.push(platform(track));
            }
            let mut middle = column![line(text(&departure.headsign).size(13).color(tokens.text))];
            if !below.is_empty() {
                middle = middle.push(line(text(below.join(" · ")).size(11.5).color(tokens.muted)));
            }
            let time: Element<_> = if departure.cancelled {
                text(tr!("cancelled"))
                    .size(13)
                    .color(tokens.negative)
                    .into()
            } else {
                let minutes = minutes_until(departure.time.expected, now);
                let label = match minutes {
                    ..=0 => tr!("now").to_owned(),
                    1..60 => tr!("minutes", minutes = minutes),
                    _ => self.clock.at(departure.time.expected, &departure.zone),
                };
                timed(label, departure.time, tokens, 13.0)
            };
            row![
                container(badge(&departure.line, departure.vehicle, tokens)).width(52),
                middle.spacing(1).width(Fill),
                container(time).align_x(Right),
            ]
            .spacing(8)
            .align_y(Center)
            .padding([5, 9])
            .into()
        });
        let heading = text(tr!("departures"))
            .size(13)
            .font(SEMIBOLD)
            .color(tokens.muted);
        column![container(heading).padding([2, 9])]
            .extend(rows)
            .push(
                container(text(tr!("times-local")).size(11.5).color(tokens.muted)).padding([2, 9]),
            )
            .spacing(1)
            .into()
    }
}

/// A time with its delay, green when it comes from live data.
fn timed<'a>(label: String, when: When, tokens: Tokens, size: f32) -> Element<'a, AppMessage> {
    let delay = when.delay();
    let color = match (when.live, delay) {
        (false, _) => tokens.text,
        (true, ..=0) => tokens.positive,
        (true, _) => tokens.negative,
    };
    let mut content = row![text(label).size(size).color(color)]
        .spacing(4)
        .align_y(Center);
    if when.live && delay > 0 {
        content = content.push(
            text(format!("+{delay}"))
                .size(size - 1.5)
                .color(tokens.negative),
        );
    }
    content.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platforms_are_named_once() {
        assert_eq!(platform("4"), "Platform 4");
        assert_eq!(platform("12a"), "Platform 12a");
        assert_eq!(platform("1 (U5)"), "Platform 1 (U5)");
        assert_eq!(platform("Pos. 4"), "Pos. 4");
    }

    #[test]
    fn minutes_are_counted_down() {
        let now: Timestamp = "2026-12-20T18:00:30Z".parse().unwrap();
        let at = |time: &str| minutes_until(time.parse().unwrap(), now);
        assert_eq!(at("2026-12-20T18:00:00Z"), -1);
        assert_eq!(at("2026-12-20T18:01:00Z"), 0);
        assert_eq!(at("2026-12-20T18:05:00Z"), 4);
    }

    #[test]
    fn badges_stay_readable() {
        assert_eq!(
            readable_on(Color::from_rgb8(0xf8, 0xb0, 0x31)),
            Color::from_rgb8(0x1a, 0x1c, 0x22)
        );
        assert_eq!(
            readable_on(Color::from_rgb8(0x00, 0x79, 0xca)),
            Color::WHITE
        );
        // White on yellow is not readable, so the line's own text colour is ignored.
        assert!(!contrast([255; 3], Color::from_rgb8(0xff, 0xd8, 0x00)));
    }
}
