//! The Windows location service, asked on a thread of its own every few seconds.

use crate::shared::Shared;
use crate::{Fix, Status};
use rhumb_geo::LonLat;
use std::time::Duration;
use windows::Devices::Geolocation::{GeolocationAccessStatus, Geolocator};

const EVERY: Duration = Duration::from_secs(5);

pub struct Locator {
    shared: Shared,
}

impl Locator {
    pub fn start() -> Self {
        let shared = Shared::new();
        let worker = shared.clone();
        let started = std::thread::Builder::new()
            .name("rhumb-location".to_owned())
            .spawn(move || {
                if let Err(error) = run(&worker) {
                    tracing::warn!(%error, "the location service failed");
                    worker.set(Status::Unavailable);
                }
            });
        if let Err(error) = started {
            tracing::warn!(%error, "could not ask for the location");
            shared.set(Status::Unavailable);
        }
        Self { shared }
    }

    pub fn status(&self) -> Status {
        self.shared.status()
    }
}

impl Drop for Locator {
    fn drop(&mut self) {
        self.shared.stop();
    }
}

fn run(shared: &Shared) -> windows::core::Result<()> {
    if Geolocator::RequestAccessAsync()?.join()? != GeolocationAccessStatus::Allowed {
        shared.set(Status::Denied);
        return Ok(());
    }
    let locator = Geolocator::new()?;
    while !shared.is_stopped() {
        let coordinate = locator.GetGeopositionAsync()?.join()?.Coordinate()?;
        let point = coordinate.Point()?.Position()?;
        shared.set(Status::Found(Fix {
            position: LonLat::new(point.Longitude, point.Latitude),
            accuracy: coordinate.Accuracy()?,
        }));
        std::thread::sleep(EVERY);
    }
    Ok(())
}
