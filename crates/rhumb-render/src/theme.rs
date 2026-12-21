use serde::{Deserialize, Deserializer, de};

/// An opaque colour with channels in `0.0..=1.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color(pub [f32; 3]);

impl Color {
    pub fn mix(self, other: Self, amount: f32) -> Self {
        let mut out = self.0;
        for (channel, target) in out.iter_mut().zip(other.0) {
            *channel += (target - *channel) * amount;
        }
        Self(out)
    }

    pub(crate) fn with_alpha(self, alpha: f32) -> [f32; 4] {
        let [r, g, b] = self.0;
        [r, g, b, alpha]
    }

    fn parse(text: &str) -> Option<Self> {
        let digits = text.strip_prefix('#').filter(|digits| digits.len() == 6)?;
        let value = u32::from_str_radix(digits, 16).ok()?;
        Some(Self(
            [16, 8, 0].map(|shift| ((value >> shift) & 0xff) as f32 / 255.0),
        ))
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text)
            .ok_or_else(|| de::Error::custom(format!("expected a colour like #1a2b3c, got {text}")))
    }
}

/// The look of the map and of the panels that float above it.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Theme {
    pub name: String,
    pub dark: bool,
    /// How strongly floating panels cover the blurred map behind them.
    pub panel_opacity: f32,
    pub colors: Colors,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Colors {
    pub land: Color,
    /// Around the globe.
    pub sky: Color,
    pub water: Color,
    pub water_line: Color,
    pub wood: Color,
    pub grass: Color,
    pub protected: Color,
    pub farmland: Color,
    pub sand: Color,
    pub ice: Color,
    pub wetland: Color,
    pub residential: Color,
    pub commercial: Color,
    pub industrial: Color,
    pub school: Color,
    pub hospital: Color,
    pub cemetery: Color,
    pub pitch: Color,
    pub pedestrian: Color,
    pub aeroway: Color,
    pub building: Color,
    pub building_edge: Color,
    pub motorway: Color,
    pub motorway_casing: Color,
    pub trunk: Color,
    pub trunk_casing: Color,
    pub primary: Color,
    pub primary_casing: Color,
    pub road: Color,
    pub road_casing: Color,
    pub path: Color,
    pub rail: Color,
    pub ferry: Color,
    pub boundary: Color,
    pub region_boundary: Color,
    pub label: Color,
    pub label_muted: Color,
    pub label_water: Color,
    pub label_park: Color,
    pub label_road: Color,
    pub halo: Color,
    pub shield: Color,
    pub shield_text: Color,
    pub poi_food: Color,
    pub poi_shop: Color,
    pub poi_transit: Color,
    pub poi_nature: Color,
    pub poi_culture: Color,
    pub poi_health: Color,
    pub poi_lodging: Color,
    pub poi_education: Color,
    pub poi_service: Color,
    pub poi_icon: Color,
    pub pin: Color,
    pub route: Color,
    pub route_casing: Color,
    /// Routes that were not chosen.
    pub other_route: Color,
    pub other_route_casing: Color,
    pub panel: Color,
    pub panel_edge: Color,
}

impl Theme {
    pub fn parse(text: &str) -> Result<Self, toml::de::Error> {
        toml::from_str(text)
    }

    /// Bright everyday style.
    pub fn daylight() -> Self {
        Self::built_in(include_str!("../../../assets/styles/daylight.toml"))
    }

    /// Dark style for the evening.
    pub fn midnight() -> Self {
        Self::built_in(include_str!("../../../assets/styles/midnight.toml"))
    }

    /// Light labels and roads that stand out on imagery.
    pub fn satellite() -> Self {
        Self::built_in(include_str!("../../../assets/styles/satellite.toml"))
    }

    /// Low-contrast style that keeps the map in the background.
    pub fn quiet() -> Self {
        Self::built_in(include_str!("../../../assets/styles/quiet.toml"))
    }

    fn built_in(text: &str) -> Self {
        Self::parse(text).expect("built-in styles are checked by tests")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_styles_are_valid() {
        assert!(!Theme::daylight().dark);
        assert!(Theme::midnight().dark);
        assert!(!Theme::quiet().dark);
        assert!(Theme::satellite().dark);
    }

    #[test]
    fn colours_must_be_hex() {
        assert_eq!(Color::parse("#ff0000"), Some(Color([1.0, 0.0, 0.0])));
        assert_eq!(Color::parse("red"), None);
        assert_eq!(Color::parse("#fff"), None);
    }
}
