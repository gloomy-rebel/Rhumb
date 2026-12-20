use crate::Error;
use crate::http::Service;
use crate::place::{Address, OsmId, OsmKind, Place, describe};
use rhumb_geo::LonLat;
use serde::Deserialize;
use std::time::Duration;

/// Finds places by name and by position, using a Photon server.
#[derive(Debug)]
pub struct Photon {
    service: Service,
    language: &'static str,
}

impl Photon {
    /// `language` is a two-letter code. Names are local if the service has no translations.
    pub fn new(address: &str, user_agent: &str, language: &str) -> Result<Self, Error> {
        Ok(Self {
            service: Service::new(address, user_agent, Duration::from_secs(1))?,
            language: match language {
                "en" => "en",
                "de" => "de",
                "fr" => "fr",
                _ => "default",
            },
        })
    }

    /// Looks for `text`, preferring places close to `near`.
    pub async fn search(&self, text: &str, near: LonLat, zoom: f64) -> Result<Vec<Place>, Error> {
        // About a kilometre is exact enough, and does not give away more than needed.
        let (lat, lon) = (format!("{:.2}", near.lat), format!("{:.2}", near.lon));
        let zoom = format!("{:.0}", zoom.clamp(1.0, 16.0));
        let query = [
            ("q", text),
            ("limit", "12"),
            ("lang", self.language),
            ("lat", &lat),
            ("lon", &lon),
            ("zoom", &zoom),
        ];
        self.ask("api/", &query).await
    }

    /// Lists places around a position, nearest first.
    pub async fn around(&self, position: LonLat, limit: u8) -> Result<Vec<Place>, Error> {
        let (lat, lon) = (
            format!("{:.6}", position.lat),
            format!("{:.6}", position.lon),
        );
        let limit = limit.to_string();
        let query = [
            ("lat", &*lat),
            ("lon", &lon),
            ("limit", &limit),
            ("lang", self.language),
        ];
        self.ask("reverse", &query).await
    }

    async fn ask(&self, path: &str, query: &[(&str, &str)]) -> Result<Vec<Place>, Error> {
        let url = self.service.url(path, query)?;
        let answer: Answer = self.service.json(url).await?;
        let mut places: Vec<Place> = Vec::new();
        for place in answer.features.into_iter().filter_map(Found::into_place) {
            // Long streets are listed piece by piece.
            let known = places.iter().any(|other| {
                other.name == place.name
                    && other.kind == place.kind
                    && other.address.city == place.address.city
                    && other.position.distance_to(place.position) < 3_000.0
            });
            if !known {
                places.push(place);
            }
        }
        Ok(places)
    }
}

#[derive(Deserialize)]
struct Answer {
    features: Vec<Found>,
}

#[derive(Deserialize)]
struct Found {
    properties: Properties,
    geometry: Geometry,
}

#[derive(Deserialize)]
struct Geometry {
    coordinates: [f64; 2],
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Properties {
    osm_type: String,
    osm_id: u64,
    osm_key: String,
    osm_value: String,
    r#type: String,
    name: String,
    housenumber: String,
    street: String,
    postcode: String,
    district: String,
    city: String,
    state: String,
    country: String,
    countrycode: String,
    extent: Option<[f64; 4]>,
}

impl Found {
    fn into_place(self) -> Option<Place> {
        let Self {
            properties: p,
            geometry,
        } = self;
        let [lon, lat] = geometry.coordinates;
        let address = Address {
            house_number: p.housenumber,
            street: p.street,
            postcode: p.postcode,
            district: p.district,
            city: p.city,
            state: p.state,
            country: p.country,
            country_code: p.countrycode,
        };
        let (name, kind) = if p.name.is_empty() {
            (address.street_line(), "Address".to_owned())
        } else {
            let kind = match &*p.r#type {
                "city" | "country" | "county" | "state" if p.osm_key != "tourism" => {
                    describe("", &p.r#type)
                }
                _ => describe(&p.osm_key, &p.osm_value),
            };
            (p.name, kind)
        };
        let osm_kind = match &*p.osm_type {
            "N" => Some(OsmKind::Node),
            "W" => Some(OsmKind::Way),
            "R" => Some(OsmKind::Relation),
            _ => None,
        };
        let extent = p.extent.and_then(|[west, north, east, south]| {
            Some([LonLat::checked(west, north)?, LonLat::checked(east, south)?])
        });
        (!name.is_empty()).then_some(Place {
            name,
            kind,
            position: LonLat::checked(lon, lat)?,
            address,
            extent,
            osm: osm_kind.map(|kind| OsmId { kind, id: p.osm_id }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn finds_places() {
        let server = MockServer::start().await;
        let answer = include_str!("../tests/data/search.json");
        Mock::given(path("/api/"))
            .and(query_param("q", "brandenburg gate"))
            .and(query_param("lat", "52.52"))
            .and(query_param("lang", "en"))
            .respond_with(ResponseTemplate::new(200).set_body_string(answer))
            .mount(&server)
            .await;
        let photon = Photon::new(&server.uri(), "test", "en").unwrap();
        let near = LonLat::new(13.4012, 52.5174);
        let found = photon.search("brandenburg gate", near, 12.0).await.unwrap();

        assert_eq!(found.len(), 3);
        let gate = &found[0];
        assert_eq!((&*gate.name, &*gate.kind), ("Brandenburg Gate", "Gate"));
        assert_eq!(
            gate.address.lines(),
            ["Pariser Platz 1", "10117 Berlin", "Germany"]
        );
        let id = OsmId {
            kind: OsmKind::Way,
            id: 518_071_791,
        };
        assert_eq!(gate.osm, Some(id));
        assert_eq!(found[1].kind, "Sight");
        assert_eq!(found[2].kind, "Street");
    }

    #[tokio::test]
    async fn addresses_without_a_name_use_the_street() {
        let server = MockServer::start().await;
        let answer = r#"{"features":[
            {"properties":{"street":"Main Street","housenumber":"5","countrycode":"US"},
             "geometry":{"coordinates":[1.0,2.0]}},
            {"properties":{"name":"Broken"},"geometry":{"coordinates":[1.0,200.0]}}]}"#;
        Mock::given(path("/reverse"))
            .respond_with(ResponseTemplate::new(200).set_body_string(answer))
            .mount(&server)
            .await;
        let photon = Photon::new(&server.uri(), "test", "ja").unwrap();
        let found = photon.around(LonLat::new(1.0, 2.0), 1).await.unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (&*found[0].name, &*found[0].kind),
            ("5 Main Street", "Address")
        );
    }
}
