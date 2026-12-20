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
