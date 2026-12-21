//! Works out from opening hours whether a place is open right now, where it is.

use jiff::{Timestamp, ToSpan, civil};
use opening_hours::localization::{Coordinates, Country, TzLocation};
use opening_hours::{Context, OpeningHours, RuleKind};
use rhumb_geo::LonLat;

const DATE_TIME: &str = "%Y-%m-%dT%H:%M:%S";

#[derive(Debug, Clone, PartialEq)]
pub struct Hours {
    pub status: Status,
    /// The coming seven days, starting today.
    pub week: Vec<Day>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    AlwaysOpen,
    /// Open, and when it closes.
    Open(Option<String>),
    /// Closed, and when it opens.
    Closed(Option<String>),
    /// The hours depend on something that only people can judge.
    Unclear,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Day {
    pub name: &'static str,
    pub hours: String,
}

/// The time zone at a position, or the computer's where it is not known.
pub fn time_zone_at(position: LonLat) -> jiff::tz::TimeZone {
    Coordinates::new(position.lat, position.lon)
        .map(|place| {
            TzLocation::from_coords(place)
                .get_timezone()
                .name()
                .to_owned()
        })
        .and_then(|name| jiff::tz::TimeZone::get(&name).ok())
        .unwrap_or_else(jiff::tz::TimeZone::system)
}

impl Hours {
    /// Reads OpenStreetMap's notation. Takes a moment, so call it on a worker thread.
    pub fn now(text: &str, position: LonLat) -> Option<Self> {
        Self::at(text, position, Timestamp::now())
    }

    fn at(text: &str, position: LonLat, now: Timestamp) -> Option<Self> {
        let hours: OpeningHours = text.parse().ok()?;
        let place = Coordinates::new(position.lat, position.lon)?;
        let zone = TzLocation::from_coords(place);
        let now = now.in_tz(zone.get_timezone().name()).ok()?.datetime();
        let holidays = Country::try_from_coords(place).map(Country::holidays);
        let context = Context::default().with_holidays(holidays.unwrap_or_default());
        let hours = hours.with_context(context);

        // The two libraries have different types for dates, but agree on how to write them.
        let moment = now.strftime(DATE_TIME).to_string().parse().ok()?;
        let change = hours.next_change(moment).and_then(|change| {
            let change = change.format(DATE_TIME).to_string();
            Some(describe(now, change.parse().ok()?))
        });
        let status = match (hours.state(moment).0, change) {
            (RuleKind::Open, None) => Status::AlwaysOpen,
            (RuleKind::Open, change) => Status::Open(change),
            (RuleKind::Closed, change) => Status::Closed(change),
            (RuleKind::Unknown, _) => Status::Unclear,
        };
        let week = (0..7)
            .map(|offset| {
                let date = now.date().checked_add(offset.days()).ok()?;
                let schedule = hours.schedule_at(date.to_string().parse().ok()?);
                let open: Vec<_> = schedule
                    .into_iter()
                    .filter(|range| range.kind == RuleKind::Open)
                    .map(|range| {
                        let (from, to) = (range.range.start, range.range.end);
                        format!("{from}–{to}")
                    })
                    .collect();
                Some(Day {
                    name: day_name(date),
                    hours: match &*open {
                        [] => "Closed".to_owned(),
                        [all] if all == "00:00–24:00" => "Open all day".to_owned(),
                        ranges => ranges.join(", "),
                    },
                })
            })
            .collect::<Option<_>>()?;
        Some(Self { status, week })
    }
}

/// Names a moment in the near future, such as "18:00" or "Monday 10:00".
fn describe(now: civil::DateTime, then: civil::DateTime) -> String {
    let time = then.strftime("%H:%M");
    let days = now
        .date()
        .until(then.date())
        .map_or(0, |span| span.get_days());
    match days {
        0 => time.to_string(),
        1 => format!("tomorrow {time}"),
        2..=6 => format!("{} {time}", day_name(then.date())),
        _ => then.strftime("%-d %B").to_string(),
    }
}

fn day_name(date: civil::Date) -> &'static str {
    match date.weekday() {
        civil::Weekday::Monday => "Monday",
        civil::Weekday::Tuesday => "Tuesday",
        civil::Weekday::Wednesday => "Wednesday",
        civil::Weekday::Thursday => "Thursday",
        civil::Weekday::Friday => "Friday",
        civil::Weekday::Saturday => "Saturday",
        civil::Weekday::Sunday => "Sunday",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_zones_are_found_by_position() {
        let zone = |lon, lat| {
            time_zone_at(LonLat::new(lon, lat))
                .iana_name()
                .map(str::to_owned)
        };
        assert_eq!(zone(13.3777, 52.5163).as_deref(), Some("Europe/Berlin"));
        assert_eq!(
            zone(-99.1332, 19.4326).as_deref(),
            Some("America/Mexico_City")
        );
        assert_eq!(zone(139.767, 35.681).as_deref(), Some("Asia/Tokyo"));
    }

    const BERLIN: LonLat = LonLat::new(13.4, 52.5);
    const TOKYO: LonLat = LonLat::new(139.76, 35.66);

    fn at(text: &str, position: LonLat, time: &str) -> Hours {
        Hours::at(text, position, time.parse().unwrap()).unwrap()
    }

    #[test]
    fn uses_the_time_at_the_place() {
        // Wednesday noon in Berlin is eight in the evening in Tokyo.
        let time = "2026-11-18T11:00:00Z";
        let shop = "Mo-Fr 10:00-18:00";
        assert_eq!(
            at(shop, BERLIN, time).status,
            Status::Open(Some("18:00".into()))
        );
        let tokyo = at(shop, TOKYO, time);
        assert_eq!(tokyo.status, Status::Closed(Some("tomorrow 10:00".into())));
    }

    #[test]
    fn describes_the_coming_week() {
        let hours = at(
            "Mo-Fr 08:00-12:00,13:00-18:00; Sa 10:00-16:00",
            BERLIN,
            "2026-11-20T20:00:00Z",
        );
        assert_eq!(hours.status, Status::Closed(Some("tomorrow 10:00".into())));
        let day = |index: usize| (hours.week[index].name, &*hours.week[index].hours);
        assert_eq!(day(0), ("Friday", "08:00–12:00, 13:00–18:00"));
        assert_eq!(day(2), ("Sunday", "Closed"));
        assert_eq!(hours.week.len(), 7);
    }

    #[test]
    fn knows_places_that_never_close() {
        let hours = at("24/7", BERLIN, "2026-11-18T11:00:00Z");
        assert_eq!(hours.status, Status::AlwaysOpen);
        assert_eq!(hours.week[0].hours, "Open all day");
    }

    #[test]
    fn knows_public_holidays() {
        let hours = at("Mo-Fr 10:00-18:00; PH off", BERLIN, "2026-12-25T11:00:00Z");
        assert_eq!(hours.status, Status::Closed(Some("Monday 10:00".into())));
    }

    #[test]
    fn ignores_what_it_cannot_read() {
        assert_eq!(Hours::now("whenever we feel like it", BERLIN), None);
    }
}
