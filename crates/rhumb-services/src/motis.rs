//! Public transport from a MOTIS server, such as Transitous.

use crate::Error;
use crate::hours::time_zone_at;
use crate::http::Service;
use crate::valhalla::decode_scaled;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use rhumb_geo::LonLat;
use serde::Deserialize;
use std::time::Duration;

/// How many journeys one question asks for.
const JOURNEYS: &str = "5";
/// How far from a station its departures are looked for, in metres.
const STATION_REACH: &str = "200";

/// Finds journeys and departures with a MOTIS server.
#[derive(Debug)]
pub struct Motis {
    service: Service,
    language: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct JourneyRequest {
    pub from: LonLat,
    pub to: LonLat,
    pub time: Timestamp,
    /// Whether `time` is when to arrive, rather than when to leave.
    pub arrive_by: bool,
    /// Asks for the journeys before or after an earlier answer.
    pub page: Option<String>,
}

/// Journeys, and how to ask for the ones around them.
#[derive(Debug, Clone, PartialEq)]
pub struct Journeys {
    pub journeys: Vec<Journey>,
    pub earlier: Option<String>,
    pub later: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Journey {
    pub departure: Timestamp,
    pub arrival: Timestamp,
    pub transfers: u32,
    pub legs: Vec<Leg>,
}

/// A part of a journey: a walk, or a ride without changing.
#[derive(Debug, Clone, PartialEq)]
pub struct Leg {
    /// `None` for a walk.
    pub ride: Option<Ride>,
    pub from: Stop,
    pub to: Stop,
    pub path: Vec<LonLat>,
    /// Only known for walks.
    pub metres: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Ride {
    pub vehicle: Vehicle,
    pub line: Line,
    /// Where the vehicle is going, as shown on it.
    pub headsign: String,
    pub operator: Option<String>,
    /// Stops between getting on and getting off.
    pub stops_between: usize,
    pub cancelled: bool,
}

/// A line, as passengers know it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub name: String,
    pub color: Option<[u8; 3]>,
    pub text_color: Option<[u8; 3]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vehicle {
    Bus,
    Coach,
    Tram,
    Subway,
    /// S-Bahn, RER and the like.
    Suburban,
    Regional,
    LongDistance,
    Ferry,
    Plane,
    /// Funiculars, gondolas and other lifts.
    Lift,
    Other,
}

/// Where a leg begins or ends.
#[derive(Debug, Clone, PartialEq)]
pub struct Stop {
    /// `None` for the start and destination that were asked for.
    pub name: Option<String>,
    pub position: LonLat,
    pub time: When,
    /// Platform or track.
    pub track: Option<String>,
    /// Times are shown as they are on the clocks there.
    pub zone: TimeZone,
}

/// A time from a timetable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct When {
    pub planned: Timestamp,
    /// The time to expect, which is the planned one without live data.
    pub expected: Timestamp,
    /// Whether `expected` comes from live data.
    pub live: bool,
}

/// A vehicle that leaves a station.
#[derive(Debug, Clone, PartialEq)]
pub struct Departure {
    pub vehicle: Vehicle,
    pub line: Line,
    pub headsign: String,
    /// The stop it leaves from, which may be one of several at a station.
    pub stop: String,
    pub time: When,
    pub track: Option<String>,
    pub zone: TimeZone,
    pub cancelled: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlanAnswer {
    #[serde(default)]
    itineraries: Vec<Itinerary>,
    /// Walks, for places that are close.
    #[serde(default)]
    direct: Vec<Itinerary>,
    previous_page_cursor: Option<String>,
    next_page_cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Itinerary {
    start_time: Timestamp,
    end_time: Timestamp,
    #[serde(default)]
    transfers: u32,
    legs: Vec<RawLeg>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawLeg {
    mode: String,
    from: RawPlace,
    to: RawPlace,
    start_time: Timestamp,
    end_time: Timestamp,
    scheduled_start_time: Timestamp,
    scheduled_end_time: Timestamp,
    #[serde(default)]
    real_time: bool,
    distance: Option<f64>,
    #[serde(flatten)]
    line: RawLine,
    headsign: Option<String>,
    agency_name: Option<String>,
    #[serde(default)]
    intermediate_stops: Vec<serde::de::IgnoredAny>,
    #[serde(default)]
    cancelled: bool,
    leg_geometry: Geometry,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawLine {
    display_name: Option<String>,
    route_short_name: Option<String>,
    route_color: Option<String>,
    route_text_color: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPlace {
    name: String,
    lat: f64,
    lon: f64,
    tz: Option<String>,
    track: Option<String>,
    /// Absent for places that are not stops, such as the start.
    stop_id: Option<String>,
}

#[derive(Deserialize)]
struct Geometry {
    points: String,
    precision: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StopTimesAnswer {
    stop_times: Vec<StopTime>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StopTime {
    place: DeparturePlace,
    mode: String,
    #[serde(default)]
    real_time: bool,
    #[serde(default)]
    headsign: String,
    #[serde(flatten)]
    line: RawLine,
    #[serde(default)]
    cancelled: bool,
    #[serde(default)]
    trip_cancelled: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeparturePlace {
    name: String,
    lat: f64,
    lon: f64,
    tz: Option<String>,
    track: Option<String>,
    departure: Option<Timestamp>,
    scheduled_departure: Option<Timestamp>,
}

impl Motis {
    pub fn new(address: &str, user_agent: &str, language: &str) -> Result<Self, Error> {
        let service = Service::new(address, user_agent, Duration::from_secs(1))?;
        Ok(Self {
            service,
            language: language.to_owned(),
        })
    }

    /// Journeys by public transport, the soonest first.
    pub async fn journeys(&self, request: &JourneyRequest) -> Result<Journeys, Error> {
        let time = request
            .time
            .round(jiff::Unit::Second)
            .unwrap_or(request.time);
        let (from, to) = (place(request.from), place(request.to));
        let time = time.to_string();
        let mut query = vec![
            ("fromPlace", from.as_str()),
            ("toPlace", to.as_str()),
            ("time", time.as_str()),
            ("arriveBy", if request.arrive_by { "true" } else { "false" }),
            ("numItineraries", JOURNEYS),
            ("language", self.language.as_str()),
        ];
        if let Some(page) = &request.page {
            query.push(("pageCursor", page));
        }
        let url = self.service.url("api/v6/plan", &query)?;
        let answer: PlanAnswer = self.service.json(url).await.map_err(explain)?;
        let mut journeys: Vec<_> = answer.itineraries.into_iter().map(Journey::new).collect();
        if journeys.is_empty() {
            // Close places can be reached on foot.
            journeys.extend(answer.direct.into_iter().map(Journey::new));
        }
        let journeys: Vec<_> = journeys.into_iter().collect::<Result<_, _>>()?;
        if journeys.is_empty() {
            return Err(Error::NoRoute);
        }
        Ok(Journeys {
            journeys,
            earlier: answer.previous_page_cursor,
            later: answer.next_page_cursor,
        })
    }

    /// The next departures from the stops near a place.
    pub async fn departures(
        &self,
        at: LonLat,
        time: Timestamp,
        count: usize,
    ) -> Result<Vec<Departure>, Error> {
        // Rounded, so that a card opened twice in a minute asks only once.
        let time = time.round(jiff::Unit::Minute).unwrap_or(time).to_string();
        let (center, count) = (place(at), count.to_string());
        let query = [
            ("center", center.as_str()),
            ("radius", STATION_REACH),
            ("time", time.as_str()),
            ("n", count.as_str()),
            ("language", self.language.as_str()),
        ];
        let url = self.service.url("api/v6/stoptimes", &query)?;
        let answer: StopTimesAnswer = self.service.json(url).await.map_err(explain)?;
        Ok(answer
            .stop_times
            .into_iter()
            .filter_map(Departure::new)
            .collect())
    }
}

/// Latitude first, as MOTIS expects, rounded to about a tenth of a metre.
fn place(at: LonLat) -> String {
    format!("{:.6},{:.6}", at.lat, at.lon)
}

/// MOTIS gives reasons only in words, which are not meant for people.
fn explain(error: Error) -> Error {
    match error {
        Error::Refused(_) => Error::NoRoute,
        error => error,
    }
}

impl Journey {
    fn new(raw: Itinerary) -> Result<Self, Error> {
        let legs = raw.legs.into_iter().map(Leg::new);
        Ok(Self {
            departure: raw.start_time,
            arrival: raw.end_time,
            transfers: raw.transfers,
            legs: legs.collect::<Result<_, _>>()?,
        })
    }

    pub fn duration(&self) -> jiff::SignedDuration {
        self.arrival.duration_since(self.departure)
    }

    /// The legs on board, without the walks.
    pub fn rides(&self) -> impl Iterator<Item = (&Leg, &Ride)> {
        self.legs
            .iter()
            .filter_map(|leg| leg.ride.as_ref().map(|ride| (leg, ride)))
    }

    /// Metres on foot, as far as they are known.
    pub fn walking(&self) -> f64 {
        self.legs.iter().filter_map(|leg| leg.metres).sum()
    }
}

impl Leg {
    fn new(raw: RawLeg) -> Result<Self, Error> {
        let scale = 10f64.powi(i32::try_from(raw.leg_geometry.precision).unwrap_or(6));
        let path = decode_scaled(&raw.leg_geometry.points, scale)
            .ok_or_else(|| Error::Unexpected("a journey cannot be read".to_owned()))?;
        let ride = Vehicle::from_mode(&raw.mode).map(|vehicle| Ride {
            vehicle,
            line: raw.line.into_line(),
            headsign: raw.headsign.unwrap_or_default(),
            operator: raw.agency_name,
            stops_between: raw.intermediate_stops.len(),
            cancelled: raw.cancelled,
        });
        let when = |planned, expected| When {
            planned,
            expected,
            live: raw.real_time,
        };
        Ok(Self {
            from: raw
                .from
                .into_stop(when(raw.scheduled_start_time, raw.start_time)),
            to: raw.to.into_stop(when(raw.scheduled_end_time, raw.end_time)),
            metres: if ride.is_none() { raw.distance } else { None },
            ride,
            path,
        })
    }
}

impl RawPlace {
    fn into_stop(self, time: When) -> Stop {
        let position = LonLat::new(self.lon, self.lat);
        Stop {
            name: self.stop_id.map(|_| self.name),
            position,
            time,
            track: self.track.filter(|track| !track.is_empty()),
            zone: zone(self.tz.as_deref(), position),
        }
    }
}

impl RawLine {
    fn into_line(self) -> Line {
        let name = self.display_name.or(self.route_short_name);
        Line {
            name: name.unwrap_or_default(),
            color: self.route_color.as_deref().and_then(color),
            text_color: self.route_text_color.as_deref().and_then(color),
        }
    }
}

impl Departure {
    fn new(raw: StopTime) -> Option<Self> {
        let place = raw.place;
        let expected = place.departure?;
        Some(Self {
            vehicle: Vehicle::from_mode(&raw.mode).unwrap_or(Vehicle::Other),
            line: raw.line.into_line(),
            headsign: raw.headsign,
            stop: place.name,
            time: When {
                planned: place.scheduled_departure.unwrap_or(expected),
                expected,
                live: raw.real_time,
            },
            track: place.track.filter(|track| !track.is_empty()),
            zone: zone(place.tz.as_deref(), LonLat::new(place.lon, place.lat)),
            cancelled: raw.cancelled || raw.trip_cancelled,
        })
    }
}

impl When {
    /// Whole minutes late, or early when negative.
    pub fn delay(&self) -> i64 {
        self.expected.duration_since(self.planned).as_secs() / 60
    }
}

impl Vehicle {
    /// `None` for ways to travel that are not public transport.
    fn from_mode(mode: &str) -> Option<Self> {
        Some(match mode {
            "WALK" | "BIKE" | "CAR" | "RENTAL" | "CAR_PARKING" | "CAR_DROPOFF" | "FLEX" => {
                return None;
            }
            "BUS" | "ODM" | "RIDE_SHARING" => Self::Bus,
            "COACH" => Self::Coach,
            "TRAM" | "CABLE_CAR" => Self::Tram,
            "SUBWAY" | "METRO" => Self::Subway,
            "SUBURBAN" => Self::Suburban,
            "REGIONAL_RAIL" | "REGIONAL_FAST_RAIL" | "RAIL" => Self::Regional,
            "LONG_DISTANCE" | "HIGHSPEED_RAIL" | "NIGHT_RAIL" => Self::LongDistance,
            "FERRY" => Self::Ferry,
            "AIRPLANE" => Self::Plane,
            "FUNICULAR" | "AERIAL_LIFT" | "AREAL_LIFT" => Self::Lift,
            _ => Self::Other,
        })
    }
}

/// The time zone of a stop. Places that are not stops come without one, as do some stops.
fn zone(name: Option<&str>, position: LonLat) -> TimeZone {
    name.and_then(|name| TimeZone::get(name).ok())
        .unwrap_or_else(|| time_zone_at(position))
}

/// Reads a colour such as `da6ba2`.
fn color(hex: &str) -> Option<[u8; 3]> {
    let hex = hex.trim_start_matches('#');
    if hex.len() != 6 {
        return None;
    }
    let value = u32::from_str_radix(hex, 16).ok()?;
    let [_, r, g, b] = value.to_be_bytes();
    Some([r, g, b])
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn motis(server: &MockServer) -> Motis {
        let mut motis = Motis::new(&server.uri(), "test", "en").unwrap();
        motis.service = Service::new(&server.uri(), "test", Duration::ZERO).unwrap();
        motis
    }

    fn request() -> JourneyRequest {
        JourneyRequest {
            from: LonLat::new(13.3777, 52.5163),
            to: LonLat::new(13.0386, 52.4044),
            time: "2026-12-21T02:40:12.5Z".parse().unwrap(),
            arrive_by: false,
            page: None,
        }
    }

    /// The local time at a stop, as a clock there shows it.
    fn clock(stop: &Stop) -> String {
        stop.zone
            .to_datetime(stop.time.expected)
            .strftime("%H:%M")
            .to_string()
    }

    #[tokio::test]
    async fn journeys_are_read_with_their_changes() {
        let server = MockServer::start().await;
        Mock::given(path("/api/v6/plan"))
            .and(query_param("fromPlace", "52.516300,13.377700"))
            .and(query_param("time", "2026-12-21T02:40:13Z"))
            .and(query_param("arriveBy", "false"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_string(include_str!("../tests/data/journeys.json")),
            )
            .expect(1)
            .mount(&server)
            .await;
        let answer = motis(&server).journeys(&request()).await.unwrap();
        assert_eq!(answer.journeys.len(), 2);
        assert_eq!(answer.later.as_deref(), Some("LATER|1797822600"));

        let journey = &answer.journeys[0];
        assert_eq!(journey.transfers, 2);
        assert_eq!(journey.duration().as_mins(), 79);
        let lines: Vec<_> = journey.rides().map(|(_, ride)| &*ride.line.name).collect();
        assert_eq!(lines, ["S1", "S7", "605"]);

        let (leg, s1) = journey.rides().next().unwrap();
        assert_eq!(s1.vehicle, Vehicle::Suburban);
        assert_eq!(s1.line.color, Some([0xda, 0x6b, 0xa2]));
        assert_eq!(s1.headsign, "S Wannsee Bhf (Berlin)");
        assert_eq!(s1.stops_between, 14);
        assert_eq!(
            leg.from.name.as_deref(),
            Some("S+U Potsdamer Platz Bhf (Berlin)")
        );
        // In winter, Berlin is an hour ahead of UTC.
        assert_eq!(clock(&leg.from), "03:59");
        assert_eq!(clock(&leg.to), "04:31");
        assert!(leg.path.len() > 100);

        let walk = &journey.legs[0];
        assert!(walk.ride.is_none() && walk.from.name.is_none());
        assert_eq!(walk.metres, Some(812.0));
        assert!(journey.walking() > 2000.0);
    }

    #[test]
    fn times_follow_the_clocks_at_the_stop() {
        // The same moment, read at a stop in New York, whatever this computer's zone is.
        let raw = RawPlace {
            name: "Times Sq-42 St".into(),
            lat: 40.755,
            lon: -73.987,
            tz: Some("America/New_York".into()),
            track: Some(String::new()),
            stop_id: Some("127".into()),
        };
        let at = "2026-07-01T12:00:00Z".parse().unwrap();
        let stop = raw.into_stop(When {
            planned: at,
            expected: at,
            live: false,
        });
        assert_eq!(clock(&stop), "08:00");
        assert_eq!(stop.track, None);
    }

    #[tokio::test]
    async fn departures_leave_from_a_station() {
        let server = MockServer::start().await;
        Mock::given(path("/api/v6/stoptimes"))
            .and(query_param("center", "52.525100,13.369400"))
            .and(query_param("time", "2026-12-21T01:08:00Z"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_string(include_str!("../tests/data/departures.json")),
            )
            .mount(&server)
            .await;
        let time = "2026-12-21T01:07:40Z".parse().unwrap();
        let departures = motis(&server)
            .departures(LonLat::new(13.3694, 52.5251), time, 6)
            .await
            .unwrap();
        assert_eq!(departures.len(), 6);
        let tram = &departures[0];
        assert_eq!((tram.vehicle, &*tram.line.name), (Vehicle::Tram, "M10"));
        assert_eq!(tram.headsign, "U Turmstr.");
        assert_eq!(tram.track.as_deref(), Some("Pos. 4"));
        assert!(tram.time.live);
        let late = departures.iter().find(|d| d.time.delay() != 0).unwrap();
        assert_eq!(late.time.delay(), 4);
    }

    #[tokio::test]
    async fn no_journey_is_a_clear_answer() {
        let server = MockServer::start().await;
        Mock::given(path("/api/v6/plan"))
            .respond_with(
                ResponseTemplate::new(200).set_body_string(r#"{"itineraries":[],"direct":[]}"#),
            )
            .mount(&server)
            .await;
        let answer = motis(&server).journeys(&request()).await;
        assert!(matches!(answer, Err(Error::NoRoute)));
    }

    #[tokio::test]
    async fn walks_without_time_zones_use_the_one_where_they_are() {
        let server = MockServer::start().await;
        let place = |name, lon| format!(r#"{{"name":"{name}","lat":52.5163,"lon":{lon}}}"#);
        let walk = format!(
            r#"{{"itineraries":[],"direct":[{{"startTime":"2026-12-21T01:21:00Z",
            "endTime":"2026-12-21T01:22:00Z","transfers":0,"legs":[{{"mode":"WALK",
            "from":{},"to":{},"startTime":"2026-12-21T01:21:00Z",
            "endTime":"2026-12-21T01:22:00Z","scheduledStartTime":"2026-12-21T01:21:00Z",
            "scheduledEndTime":"2026-12-21T01:22:00Z","distance":40.0,
            "legGeometry":{{"points":"","precision":6,"length":0}}}}]}}]}}"#,
            place("START", 13.3777),
            place("END", 13.3783),
        );
        Mock::given(path("/api/v6/plan"))
            .respond_with(ResponseTemplate::new(200).set_body_string(walk))
            .mount(&server)
            .await;
        let answer = motis(&server).journeys(&request()).await.unwrap();
        let leg = &answer.journeys[0].legs[0];
        assert!(leg.ride.is_none());
        assert_eq!(clock(&leg.from), "02:21");
    }

    #[test]
    fn colours_are_read() {
        assert_eq!(color("ffffff"), Some([255; 3]));
        assert_eq!(color("#007b3d"), Some([0, 0x7b, 0x3d]));
        assert_eq!(color("fff"), None);
    }
}
