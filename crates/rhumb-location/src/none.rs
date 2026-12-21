//! Systems without a location service that Rhumb knows.

use crate::Status;

pub struct Locator;

impl Locator {
    pub fn start() -> Self {
        Self
    }

    pub fn status(&self) -> Status {
        Status::Unavailable
    }
}
