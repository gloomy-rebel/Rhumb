//! The location portal of the desktop, which GeoClue usually serves, on a thread of its
//! own.

use crate::shared::Shared;
use crate::{Fix, Status};
use ashpd::desktop::location::{Accuracy, CreateSessionOptions, LocationProxy};
use futures::StreamExt;
use rhumb_geo::LonLat;
use std::time::Duration;

/// How often the thread looks whether it should stop.
const CHECK: Duration = Duration::from_millis(500);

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
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build();
                let result = match runtime {
                    Ok(runtime) => runtime.block_on(run(&worker)),
                    Err(error) => Err(error.to_string()),
                };
                if let Err(error) = result {
                    tracing::warn!(%error, "the location portal failed");
                    if worker.status() == Status::Waiting {
                        worker.set(Status::Unavailable);
                    }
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

async fn run(shared: &Shared) -> Result<(), String> {
    let proxy = LocationProxy::new().await.map_err(|e| e.to_string())?;
    let session = proxy
        .create_session(CreateSessionOptions::default().set_accuracy(Accuracy::Exact))
        .await
        .map_err(|e| e.to_string())?;
    let mut updates = proxy
        .receive_location_updated()
        .await
        .map_err(|e| e.to_string())?;
    if let Err(error) = proxy.start(&session, None, Default::default()).await {
        // The user said no, or the desktop does not allow it.
        tracing::info!(%error, "the location portal refused");
        shared.set(Status::Denied);
        return Ok(());
    }
    while !shared.is_stopped() {
        match tokio::time::timeout(CHECK, updates.next()).await {
            Ok(Some(location)) => shared.set(Status::Found(Fix {
                position: LonLat::new(location.longitude(), location.latitude()),
                accuracy: location.accuracy(),
            })),
            Ok(None) => break,
            Err(_) => {}
        }
    }
    session.close().await.map_err(|e| e.to_string())
}
