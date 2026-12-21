use crate::{Error, Source, VectorTile};
use rhumb_geo::TileId;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tokio::runtime::Handle;
use tokio::sync::{Semaphore, mpsc};

/// How many tiles may be downloading at once.
const PARALLEL: usize = 10;
const MAX_BACKOFF: Duration = Duration::from_secs(60);

/// A tile that has been prepared for use.
#[derive(Debug)]
pub struct Loaded<T> {
    pub id: TileId,
    pub value: T,
}

type Prepare<T> = dyn Fn(TileId, &[u8]) -> Result<T, Error> + Send + Sync;

/// Loads tiles in the background and prepares them on worker threads.
pub struct TileLoader<T> {
    shared: Arc<Shared<T>>,
    runtime: Handle,
}

struct Shared<T> {
    source: Arc<Source>,
    prepare: Box<Prepare<T>>,
    slots: Semaphore,
    state: Mutex<State>,
    finished: mpsc::UnboundedSender<Loaded<T>>,
}

#[derive(Default)]
struct State {
    wanted: HashSet<TileId>,
    running: HashSet<TileId>,
    failed: HashMap<TileId, Failure>,
}

struct Failure {
    attempts: u32,
    retry_at: Instant,
}

impl<T: Send + 'static> TileLoader<T> {
    /// Creates a loader of vector tiles and the channel on which finished tiles arrive.
    pub fn new(
        runtime: Handle,
        source: Arc<Source>,
        prepare: impl Fn(TileId, &VectorTile) -> T + Send + Sync + 'static,
    ) -> (Self, mpsc::UnboundedReceiver<Loaded<T>>) {
        Self::raw(runtime, source, move |id, data| {
            VectorTile::decode(data).map(|tile| prepare(id, &tile))
        })
    }

    /// Creates a loader of tiles of any kind, such as images, that `prepare` reads.
    pub fn raw(
        runtime: Handle,
        source: Arc<Source>,
        prepare: impl Fn(TileId, &[u8]) -> Result<T, Error> + Send + Sync + 'static,
    ) -> (Self, mpsc::UnboundedReceiver<Loaded<T>>) {
        let (finished, receiver) = mpsc::unbounded_channel();
        let shared = Arc::new(Shared {
            source,
            prepare: Box::new(prepare),
            slots: Semaphore::new(PARALLEL),
            state: Mutex::default(),
            finished,
        });
        (Self { shared, runtime }, receiver)
    }

    /// Replaces the set of tiles to load, most important first.
    ///
    /// Tiles that are no longer wanted are dropped unless their download has begun.
    pub fn want(&self, tiles: &[TileId]) {
        let now = Instant::now();
        let mut state = self.shared.lock();
        state.wanted = tiles.iter().copied().collect();
        for &id in tiles {
            let waiting = state
                .failed
                .get(&id)
                .is_some_and(|failure| failure.retry_at > now);
            if !waiting && state.running.insert(id) {
                self.runtime.spawn(Arc::clone(&self.shared).load(id));
            }
        }
    }

    /// Whether any wanted tile is still on its way.
    pub fn is_loading(&self) -> bool {
        let state = self.shared.lock();
        state.wanted.iter().any(|id| state.running.contains(id))
    }

    /// Whether any wanted tile failed and waits to be tried again.
    pub fn is_failing(&self) -> bool {
        let state = self.shared.lock();
        state.wanted.iter().any(|id| state.failed.contains_key(id))
    }
}

impl<T: Send + 'static> Shared<T> {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn load(self: Arc<Self>, id: TileId) {
        let result = match self.slots.acquire().await {
            Ok(_slot) if self.lock().wanted.contains(&id) => self.source.tile(id).await,
            _ => {
                self.lock().running.remove(&id);
                return;
            }
        };
        let worker = Arc::clone(&self);
        let result = match result {
            Ok(data) => tokio::task::spawn_blocking(move || (worker.prepare)(id, &data))
                .await
                .unwrap_or_else(|error| Err(Error::Decode(error.to_string()))),
            Err(error) => Err(error),
        };

        let mut state = self.lock();
        state.running.remove(&id);
        match result {
            Ok(value) => {
                state.failed.remove(&id);
                drop(state);
                // The receiver only goes away when the app is closing.
                let _ = self.finished.send(Loaded { id, value });
            }
            Err(error) => {
                tracing::warn!(?id, %error, "could not load tile");
                let failure = state.failed.entry(id).or_insert(Failure {
                    attempts: 0,
                    retry_at: Instant::now(),
                });
                failure.attempts += 1;
                let wait = Duration::from_secs(1 << failure.attempts.min(6)).min(MAX_BACKOFF);
                failure.retry_at = Instant::now() + wait;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SourceConfig;
    use wiremock::matchers::path;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    async fn loader(
        status: u16,
    ) -> (
        TileLoader<usize>,
        mpsc::UnboundedReceiver<Loaded<usize>>,
        MockServer,
    ) {
        let server = MockServer::start().await;
        let json = format!(r#"{{"tiles":["{}/{{z}}/{{x}}/{{y}}"]}}"#, server.uri());
        Mock::given(path("/planet"))
            .respond_with(ResponseTemplate::new(200).set_body_string(json))
            .mount(&server)
            .await;
        Mock::given(path("/0/0/0"))
            .respond_with(ResponseTemplate::new(status))
            .expect(1)
            .mount(&server)
            .await;
        let config = SourceConfig {
            url: format!("{}/planet", server.uri()),
            user_agent: "test".into(),
        };
        let source = Source::new(config, None).unwrap();
        let (loader, receiver) = TileLoader::new(Handle::current(), Arc::new(source), |_, tile| {
            tile.layers.len()
        });
        (loader, receiver, server)
    }

    #[tokio::test]
    async fn loads_each_tile_once() {
        let (loader, mut finished, _server) = loader(200).await;
        let id = TileId::new(0, 0, 0);
        loader.want(&[id]);
        loader.want(&[id]);
        let loaded = finished.recv().await.unwrap();
        assert_eq!((loaded.id, loaded.value), (id, 0));
        assert!(!loader.is_failing());
    }

    #[tokio::test]
    async fn waits_before_trying_again() {
        let (loader, _finished, _server) = loader(500).await;
        let id = TileId::new(0, 0, 0);
        loader.want(&[id]);
        while !loader.is_failing() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        // The mock server fails the test if this causes a second request.
        loader.want(&[id]);
        assert!(!loader.is_loading());
    }
}
