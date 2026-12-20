use rhumb_geo::LonLat;
use serde::{Deserialize, Serialize};
use std::fmt;

/// Something that can be found on the map.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub name: String,
    /// What it is, such as "Restaurant".
    pub kind: String,
    pub position: LonLat,
    #[serde(default)]
    pub address: Address,
    /// Opposite corners of the area it covers.
    #[serde(default)]
    pub extent: Option<[LonLat; 2]>,
    /// Its entry in OpenStreetMap.
    #[serde(default)]
    pub osm: Option<OsmId>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Address {
    pub house_number: String,
    pub street: String,
    pub postcode: String,
    pub district: String,
    pub city: String,
    pub state: String,
    pub country: String,
    /// Two capital letters.
    pub country_code: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct OsmId {
    pub kind: OsmKind,
    pub id: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OsmKind {
    Node,
    Way,
    Relation,
}

impl fmt::Display for OsmKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Node => "node",
            Self::Way => "way",
            Self::Relation => "relation",
        })
    }
}

impl Place {
    /// A place that is known only by its position.
    pub fn at(position: LonLat, name: impl Into<String>, kind: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            kind: kind.into(),
            position,
            address: Address::default(),
            extent: None,
            osm: None,
        }
    }

    /// Roughly how far the place reaches from its middle, in metres.
    pub fn reach(&self) -> f64 {
        let [a, b] = self.extent.unwrap_or([self.position; 2]);
        (a.distance_to(b) / 2.0).max(1_000.0)
    }

    /// A web page that shows the place, for sharing.
    pub fn link(&self) -> String {
        let LonLat { lon, lat } = self.position;
        match self.osm {
            Some(OsmId { kind, id }) => {
                format!("https://www.openstreetmap.org/{kind}/{id}#map=17/{lat:.5}/{lon:.5}")
            }
            None => format!(
                "https://www.openstreetmap.org/?mlat={lat:.5}&mlon={lon:.5}#map=17/{lat:.5}/{lon:.5}"
            ),
        }
    }

    /// Where the place is, in a few words that do not repeat its name.
    pub fn summary(&self) -> String {
        let address = &self.address;
        let street = address.street_line();
        let mut parts: Vec<&str> = Vec::new();
        for part in [&street, &address.city, &address.state, &address.country] {
            if !part.is_empty() && *part != self.name && !parts.contains(&part.as_str()) {
                parts.push(part);
            }
        }
        // A street needs its city, but no state.
        if !street.is_empty() && parts.len() > 3 {
            parts.remove(2);
        }
        parts.join(", ")
    }
}

impl Address {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Street and house number in the order that is usual in the country.
    pub fn street_line(&self) -> String {
        let number_first = matches!(
            &*self.country_code,
            "US" | "CA" | "GB" | "IE" | "AU" | "NZ" | "FR" | "LU" | "IN" | "ZA" | "SG" | "IL"
        );
        let parts = if number_first {
            [&*self.house_number, &*self.street]
        } else {
            [&*self.street, &*self.house_number]
        };
        join(&parts, " ")
    }

    /// The address as it would be written on an envelope.
    pub fn lines(&self) -> Vec<String> {
        let city = match &*self.country_code {
            "US" | "CA" | "AU" => {
                let region = join(&[&self.state, &self.postcode], " ");
                join(&[&self.city, &region], ", ")
            }
            "GB" | "IE" | "NZ" | "IN" | "SG" => join(&[&self.city, &self.postcode], " "),
            _ => join(&[&self.postcode, &self.city], " "),
        };
        let mut lines: Vec<String> = Vec::new();
        for line in [self.street_line(), city, self.country.clone()] {
            if !line.is_empty() && !lines.contains(&line) {
                lines.push(line);
            }
        }
        lines
    }
}

fn join(parts: &[&str], separator: &str) -> String {
    let parts: Vec<_> = parts.iter().copied().filter(|p| !p.is_empty()).collect();
    parts.join(separator)
}

/// Describes an OpenStreetMap tag in everyday words.
pub(crate) fn describe(key: &str, value: &str) -> String {
    let words = match (key, value) {
        ("highway", "bus_stop") => "Bus stop",
        ("highway", "motorway" | "trunk") => "Highway",
        ("highway", "footway" | "path" | "cycleway" | "track" | "steps" | "bridleway") => "Path",
        ("highway", _) => "Street",
        ("railway", "station" | "halt") => "Train station",
        ("railway", "tram_stop") => "Tram stop",
        ("railway", "subway_entrance") => "Subway entrance",
        ("amenity", "fuel") => "Petrol station",
        ("amenity", "pub") => "Pub",
        ("amenity", "atm") => "Cash machine",
        ("tourism", "attraction") => "Sight",
        ("aeroway", "aerodrome") => "Airport",
        ("boundary", _) => "Region",
        ("place", "house") | ("building", "house" | "yes" | "residential" | "apartments") => {
            "Address"
        }
        ("shop", "yes") => "Shop",
        ("shop", "supermarket" | "bakery" | "butcher" | "florist" | "kiosk") => value,
        ("shop", "mall") => "Shopping centre",
        ("shop", _) => return format!("{} shop", sentence(value)),
        ("office", "yes") => "Office",
        ("office", _) => return format!("{} office", sentence(value)),
        (_, "yes") => key,
        _ => value,
    };
    sentence(words)
}

fn sentence(tag: &str) -> String {
    let text = tag.replace('_', " ");
    let mut letters = text.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn address(code: &str) -> Address {
        Address {
            house_number: "10".into(),
            street: "Main Street".into(),
            postcode: "12345".into(),
            city: "Springfield".into(),
            state: "Illinois".into(),
            country: "Country".into(),
            country_code: code.into(),
            ..Address::default()
        }
    }

    #[test]
    fn addresses_follow_local_customs() {
        let us = ["10 Main Street", "Springfield, Illinois 12345", "Country"];
        assert_eq!(address("US").lines(), us);
        let de = ["Main Street 10", "12345 Springfield", "Country"];
        assert_eq!(address("DE").lines(), de);
        assert!(Address::default().lines().is_empty());
    }

    #[test]
    fn summaries_do_not_repeat_the_name() {
        let mut place = Place::at(LonLat::new(0.0, 0.0), "Springfield", "City");
        place.address = address("US");
        assert_eq!(place.summary(), "10 Main Street, Illinois, Country");
        place.address.house_number.clear();
        place.address.street.clear();
        assert_eq!(place.summary(), "Illinois, Country");
    }

    #[test]
    fn tags_become_words() {
        assert_eq!(describe("amenity", "fast_food"), "Fast food");
        assert_eq!(describe("highway", "residential"), "Street");
        assert_eq!(describe("historic", "yes"), "Historic");
        assert_eq!(describe("shop", "shoes"), "Shoes shop");
        assert_eq!(describe("x", "élan"), "Élan");
    }

    #[test]
    fn links_can_be_pasted_back() {
        let place = Place::at(LonLat::new(13.37778, 52.51625), "Gate", "");
        let found = rhumb_geo::parse_position(&place.link(), LonLat::new(0.0, 0.0)).unwrap();
        assert!(found.distance_to(place.position) < 2.0);
    }
}
