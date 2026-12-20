//! Reads and writes positions the way people share them.

use crate::{LonLat, parse_plus_code};

impl LonLat {
    /// Returns `None` unless the values are possible on Earth.
    pub fn checked(lon: f64, lat: f64) -> Option<Self> {
        (lon.abs() <= 180.0 && lat.abs() <= 90.0).then_some(Self { lon, lat })
    }

    /// Distance along the ground in metres.
    pub fn distance_to(self, other: Self) -> f64 {
        const EARTH_RADIUS: f64 = 6_371_008.8;
        let (a, b) = (self.lat.to_radians(), other.lat.to_radians());
        let lon = (other.lon - self.lon).to_radians();
        let h = ((b - a) / 2.0).sin().powi(2) + a.cos() * b.cos() * (lon / 2.0).sin().powi(2);
        2.0 * EARTH_RADIUS * h.sqrt().min(1.0).asin()
    }

    /// Degrees with compass directions, exact to about a metre.
    pub fn to_degrees_text(self) -> String {
        format!(
            "{:.5}° {}, {:.5}° {}",
            self.lat.abs(),
            if self.lat < 0.0 { 'S' } else { 'N' },
            self.lon.abs(),
            if self.lon < 0.0 { 'W' } else { 'E' },
        )
    }

    /// A `geo:` address, which other map apps can open.
    pub fn to_geo_uri(self) -> String {
        format!("geo:{:.5},{:.5}", self.lat, self.lon)
    }
}

/// Understands coordinates, `geo:` addresses, OpenStreetMap links and Plus Codes.
///
/// `near` completes short Plus Codes.
pub fn parse_position(text: &str, near: LonLat) -> Option<LonLat> {
    let text = text.trim();
    let is_prefix = |prefix: &str| {
        text.get(..prefix.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
    };
    if is_prefix("geo:") {
        let position = text[4..].split([';', '?']).next()?;
        return decimal_pair(position);
    }
    if is_prefix("https://www.openstreetmap.org/") || is_prefix("https://openstreetmap.org/") {
        return openstreetmap_link(text);
    }
    parse_plus_code(text, near).or_else(|| coordinates(text))
}

fn decimal_pair(text: &str) -> Option<LonLat> {
    let mut numbers = text.split(',').map(|number| number.trim().parse::<f64>());
    let lat = numbers.next()?.ok()?;
    let lon = numbers.next()?.ok()?;
    LonLat::checked(lon, lat)
}

/// Reads the marker of a link, or else the middle of the map it shows.
fn openstreetmap_link(link: &str) -> Option<LonLat> {
    let (address, fragment) = link.split_once('#').unwrap_or((link, ""));
    let query = address.split_once('?').map_or("", |(_, query)| query);
    let value = |name: &str| {
        let value = query
            .split('&')
            .find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='));
        value?.parse::<f64>().ok()
    };
    if let (Some(lat), Some(lon)) = (value("mlat"), value("mlon")) {
        return LonLat::checked(lon, lat);
    }
    let map = fragment
        .split('&')
        .find_map(|part| part.strip_prefix("map="))?;
    let mut numbers = map.split('/').skip(1).map(|number| number.parse::<f64>());
    let lat = numbers.next()?.ok()?;
    let lon = numbers.next()?.ok()?;
    LonLat::checked(lon, lat)
}

/// Reads `52.5, 13.4`, `52.5 N 13.4 E` or `52°31'0.5"N, 13°22'40"E`.
fn coordinates(text: &str) -> Option<LonLat> {
    let text = text.to_uppercase();
    let allowed =
        |c: char| c.is_ascii_digit() || c.is_whitespace() || "+-.,;°º'′’\"″”NSEW".contains(c);
    if !text.chars().all(allowed) {
        return None;
    }

    // Each side is a list of numbers with an optional direction.
    let mut numbers: Vec<(f64, Option<char>)> = Vec::new();
    let mut directions = Vec::new();
    let mut rest = text.as_str();
    while let Some(first) = rest.chars().next() {
        if "NSEW".contains(first) {
            directions.push((numbers.len(), first));
            rest = &rest[1..];
        } else if first.is_ascii_digit() || "+-.".contains(first) {
            let end = rest[1..]
                .find(|c: char| !c.is_ascii_digit() && c != '.')
                .map_or(rest.len(), |end| end + 1);
            let after = rest[end..].trim_start().chars().next();
            numbers.push((rest[..end].parse().ok()?, after));
            rest = &rest[end..];
        } else {
            rest = &rest[first.len_utf8()..];
        }
    }

    let degrees = |part: &[(f64, Option<char>)]| -> Option<f64> {
        let (whole, smaller) = part.split_first()?;
        let mut size = 60.0;
        let mut value = whole.0.abs();
        for (number, _) in smaller {
            if !(0.0..60.0).contains(number) {
                return None;
            }
            value += number / size;
            size *= 60.0;
        }
        Some(if whole.0.is_sign_negative() {
            -value
        } else {
            value
        })
    };
    if !matches!(numbers.len(), 2 | 4 | 6) {
        return None;
    }
    let (first, second) = numbers.split_at(numbers.len() / 2);
    // Without symbols, four or six plain numbers are more likely something else.
    if first.len() > 1 && !matches!(first[0].1, Some('°' | 'º')) {
        return None;
    }
    let (first, second) = (degrees(first)?, degrees(second)?);

    let signed = |value: f64, direction: char| {
        if matches!(direction, 'S' | 'W') {
            -value
        } else {
            value
        }
    };
    match directions[..] {
        [] if text.contains([',', ';', '.', '°']) => LonLat::checked(second, first),
        [(_, a), (_, b)] => {
            let (first, second) = (signed(first, a), signed(second, b));
            match (a, b) {
                ('N' | 'S', 'E' | 'W') => LonLat::checked(second, first),
                ('E' | 'W', 'N' | 'S') => LonLat::checked(first, second),
                _ => None,
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const GATE: LonLat = LonLat::new(13.377_78, 52.516_25);

    fn parse(text: &str) -> Option<LonLat> {
        parse_position(text, LonLat::new(0.0, 0.0))
    }

    #[test]
    fn reads_common_notations() {
        for text in [
            "52.51625, 13.37778",
            " 52.51625 13.37778 ",
            "52.51625° N, 13.37778° E",
            "N 52.51625 E 13.37778",
            "13.37778E 52.51625N",
            "52°30'58.5\"N 13°22'40\"E",
            "52° 30.975′ N, 13° 22.6668′ E",
            "geo:52.51625,13.37778?z=17",
            "GEO:52.51625,13.37778;u=20",
            "https://www.openstreetmap.org/?mlat=52.51625&mlon=13.37778#map=3/1/2",
            "https://www.openstreetmap.org/way/518071791#map=17/52.51625/13.37778",
        ] {
            let found = parse(text).unwrap_or_else(|| panic!("{text}"));
            assert!(found.distance_to(GATE) < 2.0, "{text}: {found:?}");
        }
        let south = parse("33.85 S, 151.21 E").unwrap();
        assert_eq!((south.lon, south.lat), (151.21, -33.85));
        assert_eq!(parse("-33.85, -70").unwrap().lat, -33.85);
    }

    #[test]
    fn leaves_other_text_to_the_search() {
        for text in [
            "",
            "10115",
            "10115 20",
            "Route 66",
            "Essen",
            "SE",
            "221 B",
            "95.0, 10.0",
            "10.0, 190.0",
            "1 2 3 4",
            "52°70'N 13°E",
            "https://example.org/?mlat=1&mlon=2",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
    }

    #[test]
    fn written_positions_can_be_read() {
        let place = LonLat::new(-58.381_59, -34.603_72);
        for text in [place.to_degrees_text(), place.to_geo_uri()] {
            assert!(parse(&text).unwrap().distance_to(place) < 2.0, "{text}");
        }
    }

    #[test]
    fn measures_distances() {
        let paris = LonLat::new(2.3522, 48.8566);
        let berlin = LonLat::new(13.405, 52.52);
        assert!((paris.distance_to(berlin) - 877_500.0).abs() < 1_000.0);
    }

    proptest! {
        #[test]
        fn never_panics(text in "[0-9NSEW°'\", .+-]{0,24}|\\PC{0,24}|geo:\\PC{0,9}") {
            let _ = parse(&text);
        }
    }
}
