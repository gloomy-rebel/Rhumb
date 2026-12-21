//! Clients for the public services that know about places.
//!
//! Every service can be replaced by another address, or turned off with an empty one.

mod hours;
mod http;
mod motis;
mod overpass;
mod photon;
mod place;
mod valhalla;
mod wikipedia;

pub use hours::{Day, Hours, Status, time_zone_at};
pub use motis::{
    Departure, Journey, JourneyRequest, Journeys, Leg, Line, Motis, Ride, Stop, Vehicle, When,
};
pub use overpass::{Facts, Overpass};
pub use photon::Photon;
pub use place::{Address, OsmId, OsmKind, Place};
pub use valhalla::{Avoid, Height, Route, RouteRequest, Step, Travel, Turn, Valhalla};
pub use wikipedia::{Article, Photo, Wikipedia};

/// Why a service could not answer.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("this service is turned off")]
    Disabled,
    #[error("the address {0:?} is not valid")]
    Address(String),
    #[error("network request failed: {0}")]
    Network(#[from] reqwest::Error),
    /// The service asked for a break, or keeps failing.
    #[error("the service is busy")]
    Busy,
    /// The service understood the address, but not the question.
    #[error("the service refused the request: {0}")]
    Refused(String),
    #[error("the places are too far apart")]
    TooFar,
    #[error("there is no road near one of the places")]
    NoRoad,
    #[error("the places are not connected")]
    NoRoute,
    #[error("the service sent an unexpected answer: {0}")]
    Unexpected(String),
}

impl From<serde_json::Error> for Error {
    fn from(error: serde_json::Error) -> Self {
        Self::Unexpected(error.to_string())
    }
}
