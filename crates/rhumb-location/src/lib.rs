//! Finds where the computer is, with the location service of each system.
//!
//! A [`Locator`] asks the system once it is made, and keeps the latest answer until it is
//! dropped. Its answers are read with [`Locator::status`], which is cheap enough to call
//! for every frame.

use rhumb_geo::LonLat;

#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod system;

#[cfg(windows)]
#[path = "windows.rs"]
mod system;

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod system;

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
#[path = "none.rs"]
mod system;

#[cfg(any(windows, target_os = "linux"))]
mod shared;

/// A position and how far from it the computer may be.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fix {
    pub position: LonLat,
    /// In metres.
    pub accuracy: f64,
}

/// What the system has said so far.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Status {
    /// Waiting for permission or for the first position.
    Waiting,
    Found(Fix),
    /// The user, or the system's settings, did not allow Rhumb to know where it is.
    Denied,
    /// Location Services are turned off for the whole computer.
    Off,
    /// This computer has no way to find its position, or the service failed.
    Unavailable,
}

/// Asks the system where the computer is, for as long as it lives.
///
/// On macOS it has to be made and used on the main thread, where the app's event loop
/// runs.
pub struct Locator {
    system: system::Locator,
}

impl Locator {
    /// Starts asking. The system may ask the user for permission first.
    pub fn start() -> Self {
        Self {
            system: system::Locator::start(),
        }
    }

    /// The latest answer.
    pub fn status(&self) -> Status {
        self.system.status()
    }
}

impl std::fmt::Debug for Locator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Locator")
            .field("status", &self.status())
            .finish()
    }
}
