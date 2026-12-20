//! Open Location Codes, better known as Plus Codes: short names for any spot on Earth.

use crate::LonLat;

const ALPHABET: &[u8; 20] = b"23456789CFGHJMPQRVWX";
/// Letters before the plus sign.
const PREFIX: usize = 8;
/// Letters that come in pairs of latitude and longitude. Later ones refine a grid.
const PAIRED: usize = 10;
const LONGEST: usize = 15;

/// The ten-letter code of the area, about 14 metres wide, that contains `position`.
pub fn plus_code(position: LonLat) -> String {
    // Whole steps of 1/8000 of a degree avoid rounding trouble.
    let steps = |degrees: f64, limit: i64| ((degrees * 8000.0 + 1e-6).floor() as i64).min(limit);
    let mut lat = steps(position.lat.clamp(-90.0, 90.0) + 90.0, 180 * 8000 - 1);
    let mut lon = steps((position.lon + 180.0).rem_euclid(360.0), 360 * 8000 - 1);
    let mut letters = [0; PAIRED];
    for pair in letters.chunks_mut(2).rev() {
        pair[0] = ALPHABET[(lat % 20) as usize];
        pair[1] = ALPHABET[(lon % 20) as usize];
        lat /= 20;
        lon /= 20;
    }
    let mut code: String = letters.iter().map(|letter| *letter as char).collect();
    code.insert(PREFIX, '+');
    code
}

/// Finds the middle of the area a code stands for.
///
/// Short codes such as `GC8H+G3` leave out the region, so the match nearest to `near` is used.
pub fn parse_plus_code(text: &str, near: LonLat) -> Option<LonLat> {
    let code = text.trim().to_ascii_uppercase();
    let (before, after) = code.split_once('+')?;
    let missing = PREFIX.checked_sub(before.len())?;
    if missing % 2 != 0 || missing > 4 || after.len() == 1 {
        return None;
    }
    if missing == 0 {
        return decode(before, after);
    }
    let reference = plus_code(near);
    let found = decode(&format!("{}{before}", &reference[..missing]), after)?;
    // The nearest match may lie in a neighbouring region.
    let region = 20f64.powi(2 - missing as i32 / 2);
    let nearest = |value: f64, near: f64| value + ((near - value) / region).round() * region;
    let lat = nearest(found.lat, near.lat);
    Some(LonLat::new(
        nearest(found.lon, near.lon),
        if lat.abs() <= 90.0 { lat } else { found.lat },
    ))
}

fn decode(before: &str, after: &str) -> Option<LonLat> {
    // Zeros stand in for letters that were left out on purpose, to name a large area.
    let significant = before.trim_end_matches('0');
    if !significant.len().is_multiple_of(2) || (significant.len() < PREFIX && !after.is_empty()) {
        return None;
    }
    let letters = significant.bytes().chain(after.bytes());
    let (mut lat, mut lon) = (-90.0, -180.0);
    let (mut lat_size, mut lon_size) = (400.0, 400.0);
    for (index, letter) in letters.take(LONGEST).enumerate() {
        let value = ALPHABET.iter().position(|other| *other == letter)?;
        if index >= PAIRED {
            lat_size /= 5.0;
            lon_size /= 4.0;
            lat += (value / 4) as f64 * lat_size;
            lon += (value % 4) as f64 * lon_size;
        } else if index % 2 == 0 {
            lat_size /= 20.0;
            lat += value as f64 * lat_size;
        } else {
            lon_size /= 20.0;
            lon += value as f64 * lon_size;
        }
    }
    let centre = LonLat::new(lon + lon_size / 2.0, lat + lat_size / 2.0);
    (!significant.is_empty() && centre.lat < 90.0 && centre.lon < 180.0).then_some(centre)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const NOWHERE: LonLat = LonLat::new(0.0, 0.0);

    /// Examples from the specification's own test data.
    #[test]
    fn matches_the_specification() {
        for (code, lat, lon) in [
            ("7FG49Q00+", 20.375, 2.775),
            ("7FG49QCJ+2V", 20.3700625, 2.7821875),
            ("7FG49QCJ+2VX", 20.3701125, 2.782234375),
            ("8FVC2222+22", 47.0000625, 8.0000625),
            ("4VCPPQGP+Q9", -41.2730625, 174.7859375),
        ] {
            let found = parse_plus_code(code, NOWHERE).unwrap();
            assert!((found.lat - lat).abs() < 1e-6, "{code}: {found:?}");
            assert!((found.lon - lon).abs() < 1e-6, "{code}: {found:?}");
        }
        assert_eq!(plus_code(LonLat::new(8.0, 47.0)), "8FVC2222+22");
        assert_eq!(plus_code(LonLat::new(2.782_234, 20.370_112)), "7FG49QCJ+2V");
    }

    #[test]
    fn short_codes_use_the_nearest_match() {
        let gate = LonLat::new(13.3777, 52.5163);
        let code = plus_code(gate);
        let near = LonLat::new(13.8, 53.0);
        let found = parse_plus_code(&code[4..], near).unwrap();
        assert!((found.lon - gate.lon).abs() < 2e-4 && (found.lat - gate.lat).abs() < 2e-4);
    }

    #[test]
    fn rejects_other_text() {
        for text in [
            "",
            "+",
            "hello",
            "C++",
            "1234+56",
            "7FG49QCJ+2",
            "AAAAAAAA+AA",
            "é+22",
        ] {
            assert_eq!(parse_plus_code(text, NOWHERE), None, "{text}");
        }
    }

    proptest! {
        #[test]
        fn codes_lead_back(lon in -180.0..180.0, lat in -89.9..89.9) {
            let found = parse_plus_code(&plus_code(LonLat::new(lon, lat)), NOWHERE).unwrap();
            prop_assert!((found.lon - lon).abs() < 7e-5, "{} {}", found.lon, lon);
            prop_assert!((found.lat - lat).abs() < 7e-5);
        }

        #[test]
        fn never_panics(text in "\\PC{0,20}") {
            let _ = parse_plus_code(&text, NOWHERE);
        }
    }
}
