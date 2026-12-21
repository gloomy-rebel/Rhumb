use crate::Error;
use crate::http::Service;
use rhumb_geo::LonLat;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::time::Duration;

/// Finds routes with a Valhalla server.
#[derive(Debug)]
pub struct Valhalla {
    service: Service,
    language: String,
}

/// How to get there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Travel {
    #[default]
    Drive,
    Walk,
    Cycle,
    /// Planned by a MOTIS server instead.
    Transit,
}

/// What to stay away from where possible.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Avoid {
    pub tolls: bool,
    pub highways: bool,
    pub ferries: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RouteRequest {
    /// Start, places on the way, and destination.
    pub stops: Vec<LonLat>,
    pub travel: Travel,
    pub avoid: Avoid,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Route {
    pub seconds: f64,
    pub metres: f64,
    pub path: Vec<LonLat>,
    pub steps: Vec<Step>,
    /// Heights along the way. Empty when the server does not know them.
    pub heights: Vec<Height>,
    /// The road that makes up the largest part.
    pub main_road: Option<String>,
    pub has_tolls: bool,
    pub has_ferry: bool,
}

/// One instruction.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub turn: Turn,
    pub text: String,
    /// Distance until the next step.
    pub metres: f64,
    /// Where it happens, as an index into the path.
    pub at: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Height {
    /// Distance from the start.
    pub along: f64,
    /// Metres above sea level.
    pub metres: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Turn {
    Start,
    Finish,
    Straight,
    SlightLeft,
    Left,
    SharpLeft,
    BackLeft,
    SlightRight,
    Right,
    SharpRight,
    BackRight,
    Merge,
    Roundabout,
    Ferry,
}

#[derive(Deserialize)]
struct Answer {
    trip: Trip,
    #[serde(default)]
    alternates: Vec<Alternate>,
}

#[derive(Deserialize)]
struct Alternate {
    trip: Trip,
}

#[derive(Deserialize)]
struct Trip {
    legs: Vec<Leg>,
    summary: Summary,
}

#[derive(Deserialize)]
struct Summary {
    time: f64,
    /// In kilometres.
    length: f64,
    #[serde(default)]
    has_toll: bool,
    #[serde(default)]
    has_ferry: bool,
}

#[derive(Deserialize)]
struct Leg {
    maneuvers: Vec<Maneuver>,
    shape: String,
    #[serde(default)]
    elevation: Vec<Option<f64>>,
    #[serde(default)]
    elevation_interval: f64,
}

#[derive(Deserialize)]
struct Maneuver {
    #[serde(rename = "type")]
    kind: u8,
    instruction: String,
    #[serde(default)]
    street_names: Vec<String>,
    length: f64,
    begin_shape_index: usize,
}

#[derive(Deserialize)]
struct Refusal {
    error_code: u32,
}

impl Valhalla {
    pub fn new(address: &str, user_agent: &str, language: &str) -> Result<Self, Error> {
        // The public server allows one request per second and asks apps to name themselves.
        let service = Service::new(address, user_agent, Duration::from_secs(1))?;
        Ok(Self {
            service: service.with_header("X-Client-Id", "rhumb"),
            language: language.to_owned(),
        })
    }

    /// The best route first, then others that are worth a look.
    pub async fn routes(&self, request: &RouteRequest) -> Result<Vec<Route>, Error> {
        let question = request.question(&self.language).to_string();
        let url = self.service.url("route", &[("json", &question)])?;
        let answer: Answer = self.service.json(url).await.map_err(explain)?;
        let others = answer.alternates.into_iter().map(|other| other.trip);
        let mut routes = vec![Route::new(answer.trip)?];
        routes.extend(others.filter_map(|trip| Route::new(trip).ok()));
        Ok(routes)
    }
}

/// Finds out why the server refused.
fn explain(error: Error) -> Error {
    let Error::Refused(answer) = &error else {
        return error;
    };
    match serde_json::from_str::<Refusal>(answer).map(|refusal| refusal.error_code) {
        Ok(150..=158) => Error::TooFar,
        Ok(170 | 442) => Error::NoRoute,
        Ok(171) => Error::NoRoad,
        _ => error,
    }
}

impl RouteRequest {
    fn question(&self, language: &str) -> serde_json::Value {
        let costing = match self.travel {
            Travel::Drive => "auto",
            Travel::Walk | Travel::Transit => "pedestrian",
            Travel::Cycle => "bicycle",
        };
        let mut options = serde_json::Map::new();
        if self.avoid.ferries {
            options.insert("use_ferry".into(), json!(0));
        }
        if self.travel == Travel::Drive {
            if self.avoid.tolls {
                options.insert("use_tolls".into(), json!(0));
            }
            if self.avoid.highways {
                options.insert("use_highways".into(), json!(0));
            }
        }
        let stops: Vec<_> = self
            .stops
            .iter()
            .map(|stop| json!({ "lon": round(stop.lon), "lat": round(stop.lat) }))
            .collect();
        let direct: f64 = self
            .stops
            .windows(2)
            .map(|pair| pair[0].distance_to(pair[1]))
            .sum();
        json!({
            "locations": stops,
            "costing": costing,
            "costing_options": { costing: options },
            // The server only offers these between two places.
            "alternates": if self.stops.len() == 2 { 2 } else { 0 },
            "language": language,
            "units": "kilometers",
            // Enough for a smooth profile, however long the route is.
            "elevation_interval": (direct / 250.0).clamp(30.0, 5000.0).round(),
        })
    }
}

/// Rounds to about a tenth of a metre.
fn round(degrees: f64) -> f64 {
    (degrees * 1e6).round() / 1e6
}

impl Route {
    fn new(trip: Trip) -> Result<Self, Error> {
        let mut path: Vec<LonLat> = Vec::new();
        let mut steps = Vec::new();
        let mut heights: Vec<Height> = Vec::new();
        let mut roads: HashMap<String, f64> = HashMap::new();
        let mut start = 0.0;
        for leg in trip.legs {
            let shape = decode_polyline(&leg.shape)
                .ok_or_else(|| Error::Unexpected("the route cannot be read".to_owned()))?;
            // Each leg begins where the one before ended.
            let base = path.len().saturating_sub(1);
            let repeated = usize::from(!path.is_empty());
            path.extend(shape.into_iter().skip(repeated));
            let last = path.len().saturating_sub(1);

            let mut metres = 0.0;
            for step in leg.maneuvers {
                let length = step.length * 1000.0;
                metres += length;
                if let Some(road) = step.street_names.into_iter().next() {
                    *roads.entry(road).or_default() += length;
                }
                steps.push(Step {
                    turn: Turn::from_number(step.kind),
                    text: step.instruction,
                    metres: length,
                    at: (base + step.begin_shape_index).min(last),
                });
            }
            let known = leg.elevation.into_iter().enumerate();
            heights.extend(known.filter_map(|(index, height)| {
                let along = (index as f64 * leg.elevation_interval).min(metres);
                // Missing data is sometimes given as a very deep hole.
                let height = height.filter(|height| *height > -1000.0)?;
                Some(Height {
                    along: start + along,
                    metres: height,
                })
            }));
            start += metres;
        }
        if path.len() < 2 {
            return Err(Error::Unexpected("the route is empty".to_owned()));
        }
        let main_road = roads
            .into_iter()
            .max_by(|(a, x), (b, y)| x.total_cmp(y).then_with(|| b.cmp(a)))
            .map(|(road, _)| road);
        Ok(Self {
            seconds: trip.summary.time,
            metres: trip.summary.length * 1000.0,
            path,
            steps,
            heights,
            main_road,
            has_tolls: trip.summary.has_toll,
            has_ferry: trip.summary.has_ferry,
        })
    }

    /// Metres of climbing and of descending, without the noise in the measured heights.
    pub fn climb(&self) -> (f64, f64) {
        // Satellite heights of a flat city vary by several metres from house to house.
        const NOISE: f64 = 10.0;
        let mut heights = self.heights.iter().map(|height| height.metres);
        let Some(mut level) = heights.next() else {
            return (0.0, 0.0);
        };
        let (mut up, mut down) = (0.0, 0.0);
        for height in heights {
            let change = height - level;
            if change.abs() < NOISE {
                continue;
            }
            if change > 0.0 {
                up += change;
            } else {
                down -= change;
            }
            level = height;
        }
        (up, down)
    }
}

impl Turn {
    /// Reads Valhalla's number for a manoeuvre.
    fn from_number(number: u8) -> Self {
        match number {
            1..=3 => Self::Start,
            4..=6 => Self::Finish,
            9 | 18 | 20 | 23 => Self::SlightRight,
            10 => Self::Right,
            11 => Self::SharpRight,
            12 => Self::BackRight,
            13 => Self::BackLeft,
            14 => Self::SharpLeft,
            15 => Self::Left,
            16 | 19 | 21 | 24 => Self::SlightLeft,
            25 | 37 | 38 => Self::Merge,
            26 | 27 => Self::Roundabout,
            28 | 29 => Self::Ferry,
            _ => Self::Straight,
        }
    }
}

/// Decodes Google's polyline format with six decimal places.
fn decode_polyline(text: &str) -> Option<Vec<LonLat>> {
    decode_scaled(text, 1e6)
}

/// Reads a polyline whose numbers are degrees times `scale`.
pub(crate) fn decode_scaled(text: &str, scale: f64) -> Option<Vec<LonLat>> {
    let mut letters = text.bytes().peekable();
    let (mut lat, mut lon) = (0, 0);
    let mut path = Vec::new();
    while letters.peek().is_some() {
        lat += polyline_number(&mut letters)?;
        lon += polyline_number(&mut letters)?;
        path.push(LonLat::checked(lon as f64 / scale, lat as f64 / scale)?);
    }
    Some(path)
}

fn polyline_number(letters: &mut impl Iterator<Item = u8>) -> Option<i64> {
    let mut value = 0i64;
    for shift in (0..40).step_by(5) {
        let part = letters.next()?.checked_sub(63).filter(|part| *part < 64)?;
        value |= i64::from(part & 31) << shift;
        if part < 32 {
            // The lowest bit holds the sign.
            return Some((value >> 1) ^ -(value & 1));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{header, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn request(stops: usize) -> RouteRequest {
        let stops = (0..stops).map(|i| LonLat::new(13.3777 + i as f64 * 0.01, 52.5163));
        RouteRequest {
            stops: stops.collect(),
            travel: Travel::Walk,
            avoid: Avoid::default(),
        }
    }

    async fn server(status: u16, body: &str) -> (MockServer, Valhalla) {
        let server = MockServer::start().await;
        Mock::given(path("/route"))
            .and(header("X-Client-Id", "rhumb"))
            .respond_with(ResponseTemplate::new(status).set_body_string(body))
            .mount(&server)
            .await;
        let valhalla = Valhalla::new(&server.uri(), "test", "en").unwrap();
        (server, valhalla)
    }

    #[tokio::test]
    async fn legs_are_joined() {
        let (_server, valhalla) = server(200, include_str!("../tests/data/route.json")).await;
        let routes = valhalla.routes(&request(3)).await.unwrap();
        assert_eq!(routes.len(), 2);
        let route = &routes[0];
        assert_eq!(route.metres, 6008.0);
        assert_eq!(route.steps[0].turn, Turn::Start);
        assert_eq!(route.steps[0].text, "Walk east on the walkway.");
        let finishes: Vec<_> = route
            .steps
            .iter()
            .filter(|step| step.turn == Turn::Finish)
            .collect();
        assert_eq!(finishes.len(), 2);
        assert_eq!(finishes[1].at, route.path.len() - 1);
        assert!(route.path[0].distance_to(LonLat::new(13.3777, 52.5163)) < 50.0);
        // The stop in the middle must not be in the path twice.
        assert!(route.path.windows(2).all(|pair| pair[0] != pair[1]));
        assert!(route.heights.windows(2).all(|p| p[0].along <= p[1].along));
        assert!((route.heights.last().unwrap().along - route.metres).abs() < 100.0);
    }

    #[tokio::test]
    async fn refusals_are_explained() {
        for (code, expected) in [(154, "too far"), (171, "no road"), (442, "not connected")] {
            let body = format!(r#"{{"error_code":{code},"error":"x","status_code":400}}"#);
            let (_server, valhalla) = server(400, &body).await;
            let error = valhalla.routes(&request(2)).await.unwrap_err();
            assert!(error.to_string().contains(expected), "{code}: {error}");
        }
    }

    #[test]
    fn only_useful_options_are_sent() {
        let mut request = request(2);
        request.avoid = Avoid {
            tolls: true,
            highways: true,
            ferries: true,
        };
        let walk = request.question("de");
        assert_eq!(
            walk["costing_options"]["pedestrian"],
            json!({"use_ferry": 0})
        );
        assert_eq!(
            (&walk["alternates"], &walk["language"]),
            (&json!(2), &json!("de"))
        );
        request.travel = Travel::Drive;
        let drive = request.question("de");
        assert_eq!(drive["costing_options"]["auto"]["use_tolls"], 0);
    }

    #[test]
    fn polylines_are_decoded() {
        // The example from Google's documentation, which has five decimal places.
        let path = decode_polyline("_p~iF~ps|U_ulLnnqC_mqNvxq`@").unwrap();
        let expected = [(-12.02, 3.85), (-12.095, 4.07), (-12.6453, 4.3252)];
        for (point, (lon, lat)) in path.iter().zip(expected) {
            assert!((point.lon - lon).abs() < 1e-9 && (point.lat - lat).abs() < 1e-9);
        }
        assert_eq!(decode_polyline(""), Some(Vec::new()));
        assert_eq!(decode_polyline("_p~iF"), None);
        assert_eq!(decode_polyline("\u{1}\u{1}"), None);
    }

    #[test]
    fn small_bumps_are_no_climb() {
        let heights = [100.0, 102.0, 99.0, 101.0, 120.0, 118.0, 90.0];
        let heights = heights.iter().enumerate().map(|(i, metres)| Height {
            along: i as f64 * 30.0,
            metres: *metres,
        });
        let route = Route {
            seconds: 0.0,
            metres: 0.0,
            path: Vec::new(),
            steps: Vec::new(),
            heights: heights.collect(),
            main_road: None,
            has_tolls: false,
            has_ferry: false,
        };
        assert_eq!(route.climb(), (20.0, 30.0));
    }
}
