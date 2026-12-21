//! Core Location. Its manager delivers positions on the run loop of the thread that made
//! it, which is the main thread, and they are read from there as well.
#![allow(unsafe_code)]

use crate::{Fix, Status};
use objc2::rc::Retained;
use objc2_core_location::{CLAuthorizationStatus, CLLocationManager};
use rhumb_geo::LonLat;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

/// Whether Location Services are on for the whole computer, while that is unknown.
const UNKNOWN: u8 = 0;
const ON: u8 = 1;
const OFF: u8 = 2;

pub struct Locator {
    manager: Retained<CLLocationManager>,
    services: Arc<AtomicU8>,
}

impl Locator {
    pub fn start() -> Self {
        // SAFETY: a location manager may be made on any thread with a run loop; Rhumb makes
        // it on the main thread and keeps it there, as the type is not `Send`.
        let manager = unsafe { CLLocationManager::new() };
        // SAFETY: plain messages to a live manager on its own thread. Asking for permission
        // shows the system's prompt once; later calls do nothing.
        unsafe {
            manager.requestWhenInUseAuthorization();
            manager.startUpdatingLocation();
        }
        // Apple warns that this question can block, so it is asked away from the main thread.
        let services = Arc::new(AtomicU8::new(UNKNOWN));
        let answer = Arc::clone(&services);
        let asked = std::thread::Builder::new()
            .name("rhumb-location".to_owned())
            .spawn(move || {
                // SAFETY: a class method that may be called on any thread.
                let on = unsafe { CLLocationManager::locationServicesEnabled_class() };
                answer.store(if on { ON } else { OFF }, Ordering::Relaxed);
            });
        if asked.is_err() {
            services.store(ON, Ordering::Relaxed);
        }
        Self { manager, services }
    }

    pub fn status(&self) -> Status {
        // SAFETY: reading properties of a live manager on its own thread.
        if self.services.load(Ordering::Relaxed) == OFF {
            return Status::Off;
        }
        let (authorization, location) =
            unsafe { (self.manager.authorizationStatus(), self.manager.location()) };
        if authorization == CLAuthorizationStatus::Denied
            || authorization == CLAuthorizationStatus::Restricted
        {
            return Status::Denied;
        }
        let Some(location) = location else {
            return Status::Waiting;
        };
        // SAFETY: reading properties of a location the manager handed out.
        let (coordinate, accuracy) =
            unsafe { (location.coordinate(), location.horizontalAccuracy()) };
        // A negative accuracy marks a position that is not valid.
        if accuracy < 0.0 {
            return Status::Waiting;
        }
        Status::Found(Fix {
            position: LonLat::new(coordinate.longitude, coordinate.latitude),
            accuracy,
        })
    }
}

impl Drop for Locator {
    fn drop(&mut self) {
        // SAFETY: a plain message to a live manager on its own thread.
        unsafe { self.manager.stopUpdatingLocation() };
    }
}
