//! Finds the names and symbols in a tile.

use crate::style::{Road, ramp};
use crate::text::TextStyle;
use crate::theme::{Color, Theme};
use rhumb_tiles::{Feature, Geometry, Point, VectorTile};
use std::sync::Arc;

/// Something on the map that carries a name.
#[derive(Debug, Clone)]
pub struct Label {
    pub text: Arc<str>,
    pub kind: LabelKind,
    /// Importance among labels of the same kind; lower is more important.
    pub rank: u16,
    pub place: Placement,
}

#[derive(Debug, Clone)]
pub enum Placement {
    Point(Point),
    /// The text follows this line.
    Line(Vec<Point>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LabelKind {
    Country,
    Region,
    City,
    Town,
    Village,
    Suburb,
    Neighbourhood,
    Island,
    Sea,
    Lake,
    River,
    Nature,
    Peak,
    Airport,
    Road(RoadName),
    Shield,
    Poi(Symbol),
    HouseNumber,
}

impl LabelKind {
    /// What a label stands for, if it is a place that can be opened.
    pub(crate) fn describe(self) -> Option<&'static str> {
        Some(match self {
            Self::Country => "Country",
            Self::Region => "Region",
            Self::City => "City",
            Self::Town => "Town",
            Self::Village => "Village",
            Self::Suburb => "District",
            Self::Neighbourhood => "Neighbourhood",
            Self::Island => "Island",
            Self::Lake => "Lake",
            Self::Nature => "Park",
            Self::Peak => "Mountain",
            Self::Airport => "Airport",
            Self::Poi(symbol) => symbol.describe(),
            Self::Sea | Self::River | Self::Road(_) | Self::Shield | Self::HouseNumber => {
                return None;
            }
        })
    }
}

/// Road importance as far as names are concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RoadName {
    Major,
    Middle,
    Minor,
    Path,
}

/// The icon shown for a point of interest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Symbol {
    Food,
    Cafe,
    Bar,
    Shop,
    Lodging,
    Park,
    Museum,
    Theatre,
    School,
    Health,
    Rail,
    Bus,
    Parking,
    Fuel,
    Bank,
    Worship,
    Star,
    Sport,
}

impl Symbol {
    fn for_poi(class: &str, subclass: &str) -> Option<Self> {
        Some(match (class, subclass) {
            (_, "artwork" | "bus_stop" | "waste_basket") => return None,
            ("railway", _) => Self::Rail,
            ("bus", _) => Self::Bus,
            ("restaurant" | "fast_food", _) => Self::Food,
            ("cafe" | "bakery" | "ice_cream", _) => Self::Cafe,
            ("bar" | "beer", _) => Self::Bar,
            ("shop" | "grocery" | "clothing_store" | "alcohol_shop" | "music", _) => Self::Shop,
            ("lodging" | "campsite", _) => Self::Lodging,
            ("park" | "garden" | "zoo" | "playground" | "dog_park", _) => Self::Park,
            ("museum" | "art_gallery" | "library" | "town_hall", _) => Self::Museum,
            ("theatre" | "cinema", _) => Self::Theatre,
            ("school" | "college", _) => Self::School,
            ("hospital" | "pharmacy" | "doctors" | "dentist", _) => Self::Health,
            ("parking", _) => Self::Parking,
            ("fuel", _) => Self::Fuel,
            ("bank", _) => Self::Bank,
            ("place_of_worship" | "cemetery", _) => Self::Worship,
            ("attraction" | "castle" | "monument" | "stadium", _) => Self::Star,
            ("swimming" | "pitch" | "golf" | "sports_centre", _) => Self::Sport,
            _ => return None,
        })
    }

    fn describe(self) -> &'static str {
        match self {
            Self::Food => "Restaurant",
            Self::Cafe => "Café",
            Self::Bar => "Bar",
            Self::Shop => "Shop",
            Self::Lodging => "Lodging",
            Self::Park => "Park",
            Self::Museum => "Museum",
            Self::Theatre => "Theatre",
            Self::School => "School",
            Self::Health => "Health",
            Self::Rail => "Station",
            Self::Bus => "Bus station",
            Self::Parking => "Car park",
            Self::Fuel => "Petrol station",
            Self::Bank => "Bank",
            Self::Worship => "Place of worship",
            Self::Star => "Sight",
            Self::Sport => "Sports",
        }
    }

    pub(crate) fn color(self, theme: &Theme) -> Color {
        let c = &theme.colors;
        match self {
            Self::Food | Self::Cafe | Self::Bar => c.poi_food,
            Self::Shop => c.poi_shop,
            Self::Lodging => c.poi_lodging,
            Self::Park | Self::Sport => c.poi_nature,
            Self::Museum | Self::Theatre | Self::Star => c.poi_culture,
            Self::School => c.poi_education,
            Self::Health => c.poi_health,
            Self::Rail | Self::Bus => c.poi_transit,
            Self::Parking | Self::Fuel | Self::Bank | Self::Worship => c.poi_service,
        }
    }

    /// The icon's name and artwork.
    pub(crate) fn icon(self) -> (&'static str, &'static str) {
        macro_rules! icon {
            ($name:literal) => {
                (
                    $name,
                    include_str!(concat!("../../../assets/icons/map/", $name, ".svg")),
                )
            };
        }
        match self {
            Self::Food => icon!("food"),
            Self::Cafe => icon!("cafe"),
            Self::Bar => icon!("bar"),
            Self::Shop => icon!("shop"),
            Self::Lodging => icon!("lodging"),
            Self::Park => icon!("park"),
            Self::Museum => icon!("museum"),
            Self::Theatre => icon!("theatre"),
            Self::School => icon!("school"),
            Self::Health => icon!("health"),
            Self::Rail => icon!("rail"),
            Self::Bus => icon!("bus"),
            Self::Parking => icon!("parking"),
            Self::Fuel => icon!("fuel"),
            Self::Bank => icon!("bank"),
            Self::Worship => icon!("worship"),
            Self::Star => icon!("star"),
            Self::Sport => icon!("sport"),
        }
    }
}

/// How a label looks at the current zoom level.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Look {
    pub size: f32,
    pub color: Color,
    pub style: TextStyle,
}

impl Label {
    /// Roughly how much memory this label takes up.
    pub(crate) fn bytes(&self) -> usize {
        let line = match &self.place {
            Placement::Point(_) => 0,
            Placement::Line(line) => size_of_val(line.as_slice()),
        };
        size_of::<Self>() + self.text.len() + line
    }

    /// Order in which labels claim their space; lower goes first.
    pub(crate) fn priority(&self) -> u32 {
        let base = match self.kind {
            LabelKind::Country => 0,
            LabelKind::City => 1000,
            LabelKind::Sea => 1500,
            LabelKind::Region => 2000,
            LabelKind::Town => 3000,
            LabelKind::Airport => 3500,
            LabelKind::Village => 4000,
            LabelKind::Suburb => 4200,
            LabelKind::Island => 4400,
            LabelKind::Lake => 4600,
            LabelKind::Poi(Symbol::Rail) => 4700,
            LabelKind::Nature => 4800,
            LabelKind::Shield => 5000,
            LabelKind::Road(RoadName::Major) => 5200,
            LabelKind::River => 5400,
            LabelKind::Neighbourhood => 5600,
            LabelKind::Peak => 5800,
            LabelKind::Road(RoadName::Middle) => 6000,
            LabelKind::Road(_) => 6200,
            LabelKind::Poi(_) => 6100,
            LabelKind::HouseNumber => 9000,
        };
        base + u32::from(self.rank.min(999))
    }

    /// How to draw this label at `zoom`, or `None` when it should stay hidden.
    pub(crate) fn look(&self, zoom: f32, theme: &Theme) -> Option<Look> {
        let c = &theme.colors;
        let rank = f32::from(self.rank);
        let grow = |from: f32, to: f32, z0: f32, z1: f32| from + (to - from) * ramp(zoom, z0, z1);
        let between = |from: f32, to: f32| (from..to).contains(&zoom);

        let (visible, size, color, weight, max_width) = match self.kind {
            LabelKind::Country => (
                between(1.4, 8.0) && rank <= zoom * 1.5,
                grow(12.0, 19.0, 2.0, 6.0) - rank.min(6.0) * 0.5,
                c.label,
                650,
                80,
            ),
            LabelKind::Region => (between(4.8, 9.0), 11.0, c.label_muted, 560, 80),
            LabelKind::City => (
                between(3.5, 13.0) && rank <= zoom * 2.2 - 6.0,
                grow(11.5, 21.0, 4.0, 11.5) - (rank.min(10.0) * 0.35),
                c.label,
                600,
                90,
            ),
            LabelKind::Town => (
                between(7.5, 15.5) && rank <= zoom * 2.5 - 9.0,
                grow(11.0, 16.0, 8.0, 13.0),
                c.label,
                560,
                90,
            ),
            LabelKind::Village => (
                between(10.0, 16.5),
                grow(10.5, 14.0, 10.0, 14.0),
                c.label,
                520,
                90,
            ),
            LabelKind::Suburb => (
                between(11.0, 15.5),
                grow(11.0, 14.0, 11.0, 14.0),
                c.label_muted,
                600,
                90,
            ),
            LabelKind::Neighbourhood => (between(13.0, 16.5), 12.0, c.label_muted, 560, 90),
            LabelKind::Island => (between(8.0, 15.0), 11.5, c.label, 500, 80),
            LabelKind::Sea => (
                between(0.0, 9.0) && rank <= zoom * 1.6,
                grow(11.0, 17.0, 2.0, 6.0),
                c.label_water,
                480,
                70,
            ),
            // Ponds and fountains only matter up close.
            LabelKind::Lake => (
                zoom >= 7.0 + 8.8 * rank.min(1.0),
                11.5,
                c.label_water,
                480,
                70,
            ),
            LabelKind::River => (between(9.0, 18.0), 11.5, c.label_water, 480, 0),
            LabelKind::Nature => (
                between(8.0, 16.0) && rank <= zoom * 1.5 - 9.0,
                11.0,
                c.label_park,
                540,
                80,
            ),
            LabelKind::Peak => (
                between(11.0, 18.0) && rank <= (zoom - 10.0) * 3.0,
                10.5,
                c.label_muted,
                540,
                80,
            ),
            LabelKind::Airport => (between(9.5, 14.5), 12.0, c.poi_transit, 560, 90),
            LabelKind::Road(name) => {
                let (from, size) = match name {
                    RoadName::Major => (12.0, grow(10.5, 13.5, 13.0, 17.0)),
                    RoadName::Middle => (13.0, grow(10.5, 13.0, 14.0, 18.0)),
                    RoadName::Minor => (14.6, grow(10.0, 12.5, 15.0, 18.0)),
                    RoadName::Path => (16.2, 10.5),
                };
                (zoom >= from, size, c.label_road, 540, 0)
            }
            LabelKind::Shield => (between(6.5, 15.0), 9.5, c.shield_text, 650, 0),
            LabelKind::Poi(symbol) => {
                let limit = match symbol {
                    Symbol::Rail => 100.0 * ramp(zoom, 12.2, 14.0),
                    Symbol::Bus | Symbol::Parking => 60.0 * ramp(zoom, 16.5, 18.0),
                    Symbol::Star | Symbol::Museum | Symbol::Park | Symbol::Theatre => {
                        80.0 * ramp(zoom, 13.6, 16.5).powi(2)
                    }
                    _ => 90.0 * ramp(zoom, 14.6, 17.5).powi(2),
                };
                let visible = rank <= limit || zoom >= 18.0;
                let color = symbol.color(theme).mix(c.label, 0.25);
                (visible, 11.0, color, 560, 85)
            }
            LabelKind::HouseNumber => (zoom >= 17.4, 9.5, c.label_muted, 480, 0),
        };
        let italic = matches!(
            self.kind,
            LabelKind::Sea | LabelKind::Lake | LabelKind::River
        );
        visible.then_some(Look {
            size,
            color,
            style: TextStyle {
                weight,
                italic,
                max_width,
            },
        })
    }
}

/// Collects the labels of a tile, preferring names in `language`.
pub(crate) fn labels(tile: &VectorTile, language: &str) -> Vec<Label> {
    let mut labels = Vec::new();
    let mut add = |feature: &Feature, text: &str, kind: LabelKind, rank: u16| {
        if text.is_empty() {
            return;
        }
        let text: Arc<str> = text.into();
        let mut push = |place| {
            labels.push(Label {
                text: Arc::clone(&text),
                kind,
                rank,
                place,
            });
        };
        match &feature.geometry {
            // Tiles overlap a little. Each point belongs to the tile it lies in.
            Geometry::Points(points) => points
                .iter()
                .filter(|point| point.iter().all(|v| (0.0..1.0).contains(v)))
                .for_each(|point| push(Placement::Point(*point))),
            Geometry::Lines(lines) => lines
                .iter()
                .for_each(|line| push(Placement::Line(line.clone()))),
            Geometry::Rings(_) => {}
        }
    };
    let name = |feature: &Feature| -> String {
        let translated = feature.text(&format!("name:{language}"));
        let name = if translated.is_empty() {
            feature.text("name")
        } else {
            translated
        };
        name.to_owned()
    };

    for feature in tile.layer("place") {
        let kind = match feature.text("class") {
            "country" => LabelKind::Country,
            "state" | "province" => LabelKind::Region,
            "city" => LabelKind::City,
            "town" => LabelKind::Town,
            "village" => LabelKind::Village,
            "borough" | "suburb" => LabelKind::Suburb,
            "quarter" | "neighbourhood" | "hamlet" => LabelKind::Neighbourhood,
            "island" => LabelKind::Island,
            _ => continue,
        };
        add(feature, &name(feature), kind, rank(feature));
    }
    for feature in tile.layer("water_name") {
        let (kind, rank) = match feature.text("class") {
            "ocean" => (LabelKind::Sea, 0),
            "sea" | "bay" | "strait" => (LabelKind::Sea, rank(feature).clamp(3, 10)),
            _ => {
                let is_small = matches!(feature.geometry, Geometry::Points(_));
                (LabelKind::Lake, u16::from(is_small))
            }
        };
        // Names that follow the shore of a lake are hard to read, so they go in the middle.
        match &feature.geometry {
            Geometry::Lines(lines) => {
                let middle = lines.iter().max_by_key(|line| line.len()).and_then(|line| {
                    let point = *line.get(line.len() / 2)?;
                    Some(Feature::new(Geometry::Points(vec![point]), []))
                });
                if let Some(middle) = middle {
                    add(&middle, &name(feature), kind, rank);
                }
            }
            _ => add(feature, &name(feature), kind, rank),
        }
    }
    for feature in tile.layer("waterway") {
        if feature.text("class") == "river" {
            add(feature, &name(feature), LabelKind::River, 0);
        }
    }
    for feature in tile.layer("park") {
        add(feature, &name(feature), LabelKind::Nature, rank(feature));
    }
    for feature in tile.layer("mountain_peak") {
        add(feature, &name(feature), LabelKind::Peak, rank(feature));
    }
    for feature in tile.layer("aerodrome_label") {
        if feature.text("class") == "international" || !feature.text("iata").is_empty() {
            add(feature, &name(feature), LabelKind::Airport, 0);
        }
    }
    for feature in tile.layer("transportation_name") {
        let (road, importance) = match feature.text("class") {
            "motorway" => (RoadName::Major, Road::Motorway),
            "trunk" => (RoadName::Major, Road::Trunk),
            "primary" => (RoadName::Major, Road::Primary),
            "secondary" => (RoadName::Middle, Road::Secondary),
            "tertiary" => (RoadName::Middle, Road::Tertiary),
            "minor" => (RoadName::Minor, Road::Minor),
            "service" | "track" => (RoadName::Path, Road::Service),
            "path" => (RoadName::Path, Road::Path),
            _ => continue,
        };
        if matches!(feature.geometry, Geometry::Points(_)) {
            continue;
        }
        let rank = Road::Motorway as u16 - importance as u16;
        // Roads that carry several numbers are listed like "A 1;E 40". The first one is enough.
        let reference = feature.text("ref").split(';').next().unwrap_or("").trim();
        if importance >= Road::Primary && reference.chars().count() <= 6 {
            add(feature, reference, LabelKind::Shield, rank);
        }
        // Street signs are in the local language, so the map is too.
        add(feature, feature.text("name"), LabelKind::Road(road), rank);
    }
    for feature in tile.layer("poi") {
        let symbol = Symbol::for_poi(feature.text("class"), feature.text("subclass"));
        if let Some(symbol) = symbol {
            add(
                feature,
                &name(feature),
                LabelKind::Poi(symbol),
                rank(feature),
            );
        }
    }
    for feature in tile.layer("housenumber") {
        add(
            feature,
            feature.text("housenumber"),
            LabelKind::HouseNumber,
            0,
        );
    }
    labels
}

fn rank(feature: &Feature) -> u16 {
    feature
        .number("rank")
        .map_or(30, |rank| rank.clamp(0.0, 999.0) as u16)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rhumb_tiles::Layer;

    fn tile(layer: &str, geometry: Geometry, text: &[(&str, &str)]) -> VectorTile {
        VectorTile {
            layers: vec![Layer {
                name: layer.into(),
                features: vec![Feature::new(geometry, text.iter().copied())],
            }],
        }
    }

    #[test]
    fn names_use_the_chosen_language() {
        let text = [
            ("class", "city"),
            ("name", "München"),
            ("name:en", "Munich"),
        ];
        let tile = tile("place", Geometry::Points(vec![[0.5, 0.5]]), &text);
        assert_eq!(&*labels(&tile, "en")[0].text, "Munich");
        assert_eq!(&*labels(&tile, "fr")[0].text, "München");
    }

    #[test]
    fn points_in_the_overlap_belong_to_the_neighbour() {
        let text = [("class", "city"), ("name", "Edge")];
        let tile = tile("place", Geometry::Points(vec![[1.01, 0.5]]), &text);
        assert!(labels(&tile, "en").is_empty());
    }

    #[test]
    fn ponds_are_less_important_than_lakes() {
        let text = [("class", "lake"), ("name", "Water")];
        let pond = tile("water_name", Geometry::Points(vec![[0.5, 0.5]]), &text);
        let shore = Geometry::Lines(vec![vec![[0.1, 0.5], [0.5, 0.4], [0.9, 0.5]]]);
        let lake = tile("water_name", shore, &text);
        assert_eq!(labels(&pond, "en")[0].rank, 1);
        assert_eq!(labels(&lake, "en")[0].rank, 0);
    }

    #[test]
    fn major_roads_get_a_shield_and_a_name() {
        let line = Geometry::Lines(vec![vec![[0.0, 0.0], [1.0, 0.0]]]);
        let text = [
            ("class", "motorway"),
            ("name", "Stadtring"),
            ("ref", "A 100;E 40"),
        ];
        let found = labels(&tile("transportation_name", line, &text), "en");
        assert_eq!(found[0].kind, LabelKind::Shield);
        assert_eq!(&*found[0].text, "A 100");
        assert_eq!(found[1].kind, LabelKind::Road(RoadName::Major));
    }
}
