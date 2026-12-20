/// System of measurement used for distances.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Units {
    #[default]
    Metric,
    Imperial,
}

impl Units {
    /// The customary units for a language tag such as `en-US`.
    pub fn for_locale(locale: &str) -> Self {
        let region = locale
            .split(['-', '_', '.'])
            .skip(1)
            .find(|part| part.len() == 2);
        match region {
            Some("US" | "GB" | "LR" | "MM") => Self::Imperial,
            _ => Self::Metric,
        }
    }
}

const MILE: f64 = 1609.344;
const FOOT: f64 = 0.3048;

impl Units {
    /// A distance as it would be said on the way, such as "350 m" or "2.4 km".
    pub fn distance(self, metres: f64) -> String {
        let (small, small_unit, large, large_unit) = match self {
            Self::Metric => (1.0, "m", 1000.0, "km"),
            Self::Imperial => (FOOT, "ft", MILE, "mi"),
        };
        let (short, long) = (metres / small, metres / large);
        let rounded = (short / 10.0).round() * 10.0;
        // Feet are used for up to a fifth of a mile.
        if rounded < 1000.0 {
            format!("{rounded} {small_unit}")
        } else if long < 9.95 {
            format!("{long:.1} {large_unit}")
        } else {
            format!("{long:.0} {large_unit}")
        }
    }

    /// A height above sea level or a climb.
    pub fn height(self, metres: f64) -> String {
        match self {
            Self::Metric => format!("{metres:.0} m"),
            Self::Imperial => format!("{:.0} ft", metres / FOOT),
        }
    }
}

/// A round distance and its length on screen.
#[derive(Debug, Clone, PartialEq)]
pub struct ScaleBar {
    pub label: String,
    /// Length in logical pixels.
    pub width: f64,
}

/// Finds the longest round distance that fits in `max_width` pixels.
pub fn scale_bar(metres_per_pixel: f64, max_width: f64, units: Units) -> ScaleBar {
    let max_metres = metres_per_pixel * max_width;
    let (unit, metres) = match units {
        Units::Metric if max_metres >= 1000.0 => ("km", 1000.0),
        Units::Metric => ("m", 1.0),
        Units::Imperial if max_metres >= 1609.344 => ("mi", 1609.344),
        Units::Imperial => ("ft", 0.3048),
    };
    let limit = max_metres / metres;
    let power = 10f64.powf(limit.log10().floor());
    let value = [5.0, 2.0, 1.0]
        .into_iter()
        .map(|step| step * power)
        .find(|value| *value <= limit)
        .unwrap_or(power);
    ScaleBar {
        label: format!("{value} {unit}"),
        width: value * metres / metres_per_pixel,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_round_distances() {
        assert_eq!(scale_bar(1.0, 120.0, Units::Metric).label, "100 m");
        assert_eq!(scale_bar(20.0, 120.0, Units::Metric).label, "2 km");
        assert_eq!(scale_bar(1.0, 120.0, Units::Imperial).label, "200 ft");
        assert_eq!(scale_bar(40.0, 120.0, Units::Imperial).label, "2 mi");
    }

    #[test]
    fn distances_are_rounded_for_reading() {
        let metric = |metres| Units::Metric.distance(metres);
        assert_eq!([metric(3.0), metric(347.0)], ["0 m", "350 m"]);
        assert_eq!([metric(997.0), metric(2449.0)], ["1.0 km", "2.4 km"]);
        assert_eq!([metric(9960.0), metric(33_885.0)], ["10 km", "34 km"]);
        let imperial = |metres| Units::Imperial.distance(metres);
        assert_eq!([imperial(100.0), imperial(1609.0)], ["330 ft", "1.0 mi"]);
        assert_eq!(Units::Imperial.height(100.0), "328 ft");
    }

    #[test]
    fn bar_fits() {
        for exponent in -3..15 {
            let bar = scale_bar(f64::from(exponent).exp2(), 120.0, Units::Metric);
            assert!(bar.width <= 120.0 && bar.width > 40.0, "{bar:?}");
        }
    }

    #[test]
    fn units_follow_the_region() {
        assert_eq!(Units::for_locale("en-US"), Units::Imperial);
        assert_eq!(Units::for_locale("de_DE.UTF-8"), Units::Metric);
        assert_eq!(Units::for_locale("en"), Units::Metric);
    }
}
