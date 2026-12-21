//! The answer of a service that runs on a thread of its own.

use crate::Status;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// Shared between the locator and its thread.
#[derive(Debug, Clone)]
pub struct Shared {
    status: Arc<Mutex<Status>>,
    stopped: Arc<AtomicBool>,
}

impl Shared {
    pub fn new() -> Self {
        Self {
            status: Arc::new(Mutex::new(Status::Waiting)),
            stopped: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn status(&self) -> Status {
        *self.status.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn set(&self, status: Status) {
        *self.status.lock().unwrap_or_else(PoisonError::into_inner) = status;
    }

    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }
}
