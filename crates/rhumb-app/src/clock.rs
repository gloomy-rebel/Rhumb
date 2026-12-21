//! Times of day and lengths of time, written as people read them.

use jiff::Timestamp;
use jiff::civil::{Date, Time, Weekday};
use jiff::tz::TimeZone;

/// How the clocks of the user's country show the time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clock {
    TwentyFourHours,
    TwelveHours,
}

impl Clock {
    pub fn for_locale(locale: &str) -> Self {
        let region = locale
            .split(['-', '_', '.'])
            .skip(1)
            .find(|part| part.len() == 2);
        match region {
            Some("US" | "CA" | "AU" | "NZ" | "PH" | "IN" | "PK" | "EG") => Self::TwelveHours,
            _ => Self::TwentyFourHours,
        }
    }

    pub fn time(self, time: Time) -> String {
        let format = match self {
            Self::TwentyFourHours => "%H:%M",
            Self::TwelveHours => "%-I:%M %p",
        };
        time.strftime(format).to_string()
    }

    /// The time on the clocks of a place.
    pub fn at(self, moment: Timestamp, zone: &TimeZone) -> String {
        self.time(zone.to_datetime(moment).time())
    }
}

/// A day, named after its distance from today where that is shorter.
pub fn day(date: Date, today: Date) -> String {
    match (date - today).get_days() {
        0 => tr!("today").to_owned(),
        1 => tr!("tomorrow").to_owned(),
        -1 => tr!("yesterday").to_owned(),
        _ => tr!(
            "date",
            weekday = weekday(date.weekday()),
            day = date.day().to_string(),
            month = month(date.month())
        ),
    }
}

fn weekday(weekday: Weekday) -> &'static str {
    match weekday {
        Weekday::Monday => tr!("monday"),
        Weekday::Tuesday => tr!("tuesday"),
        Weekday::Wednesday => tr!("wednesday"),
        Weekday::Thursday => tr!("thursday"),
        Weekday::Friday => tr!("friday"),
        Weekday::Saturday => tr!("saturday"),
        Weekday::Sunday => tr!("sunday"),
    }
}

fn month(month: i8) -> &'static str {
    match month {
        1 => tr!("january"),
        2 => tr!("february"),
        3 => tr!("march"),
        4 => tr!("april"),
        5 => tr!("may"),
        6 => tr!("june"),
        7 => tr!("july"),
        8 => tr!("august"),
        9 => tr!("september"),
        10 => tr!("october"),
        11 => tr!("november"),
        _ => tr!("december"),
    }
}

/// A length of time in the words of everyday life.
pub fn duration(seconds: f64) -> String {
    let minutes = ((seconds / 60.0).round() as u64).max(1);
    match (minutes / 60, minutes % 60) {
        (0, minutes) => tr!("minutes", minutes = minutes),
        (hours, 0) => tr!("hours", hours = hours),
        (hours, minutes) => tr!("hours-minutes", hours = hours, minutes = minutes),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::{date, time};

    #[test]
    fn clocks_follow_the_country() {
        let evening = time(18, 5, 0, 0);
        assert_eq!(Clock::for_locale("de-DE").time(evening), "18:05");
        assert_eq!(Clock::for_locale("en_US.UTF-8").time(evening), "6:05 PM");
        assert_eq!(Clock::for_locale("en").time(time(9, 30, 0, 0)), "09:30");
    }

    #[test]
    fn the_time_is_read_where_it_happens() {
        let moment: Timestamp = "2026-12-21T02:59:00Z".parse().unwrap();
        let berlin = TimeZone::get("Europe/Berlin").unwrap();
        let tokyo = TimeZone::get("Asia/Tokyo").unwrap();
        assert_eq!(Clock::TwentyFourHours.at(moment, &berlin), "03:59");
        assert_eq!(Clock::TwentyFourHours.at(moment, &tokyo), "11:59");
    }

    #[test]
    fn days_near_today_have_names() {
        let today = date(2026, 12, 20);
        assert_eq!(day(today, today), "Today");
        assert_eq!(day(date(2026, 12, 21), today), "Tomorrow");
        assert_eq!(day(date(2026, 12, 24), today), "Thu 24 Dec");
    }

    #[test]
    fn durations_are_easy_to_read() {
        assert_eq!(duration(10.0), "1 min");
        assert_eq!(duration(2403.6), "40 min");
        assert_eq!(duration(7200.0), "2 h");
        assert_eq!(duration(4406.0), "1 h 13 min");
    }
}
