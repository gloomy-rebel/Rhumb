use crate::{AreaState, Areas, Cache, Error, NameSet, VectorTile, decode::unpack, names_in};
use futures::{StreamExt, stream};
use reqwest::{StatusCode, header};
use rhumb_geo::{LonLat, TileId};
use serde::Deserialize;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::OnceCell;

/// Stored tiles older than this are refreshed when the network allows.
const FRESH: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// The service description names the current map build, so it is checked more often.
const DESCRIPTION_FRESH: Duration = Duration::from_secs(24 * 60 * 60);

/// Where tiles come from.
#[derive(Debug, Clone)]
pub struct SourceConfig {
    /// Address of a TileJSON document, or of the tiles themselves with `{z}`, `{x}` and `{y}`.
    pub url: String,
    pub user_agent: String,
}

/// A tile service with an optional on-disk cache in front of it.
#[derive(Debug)]
pub struct Source {
    config: SourceConfig,
    client: reqwest::Client,
    cache: Option<Arc<Cache>>,
    /// Downloaded areas, used when the cache has no copy of a tile.
    areas: Option<Arc<Areas>>,
    template: OnceCell<String>,
}

/// What to download for an area, and how much it may take.
#[derive(Debug, Clone)]
pub struct Download {
    pub area: i64,
    /// Coarsest first. Names are read from the tiles of the deepest level.
    pub tiles: Vec<TileId>,
    /// The download stops early when it has fetched this much.
    pub max_bytes: u64,
    /// How many tiles may download at once.
    pub parallel: usize,
    /// The middle of the area, to find the place it is named after.
    pub centre: LonLat,
}

/// How a download ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// Ready, or incomplete when it grew past its limit or was stopped.
    pub state: AreaState,
    /// The largest town or city in the area, if it has one.
    pub place: Option<String>,
}

/// How far a download has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kept {
    pub tiles: u32,
    pub of: u32,
    /// The size of the area so far.
    pub bytes: u64,
    /// What this download fetched; a resumed one skips what the area has.
    pub fetched: u64,
}

#[derive(Deserialize)]
struct TileJson {
    tiles: Vec<String>,
}

impl Source {
    pub fn new(config: SourceConfig, cache: Option<Cache>) -> Result<Self, Error> {
        let client = reqwest::Client::builder()
            .user_agent(&config.user_agent)
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .build()?;
        Ok(Self {
            config,
            client,
            cache: cache.map(Arc::new),
            areas: None,
            template: OnceCell::new(),
        })
    }

    /// Lets tiles of downloaded areas stand in when there is no other copy.
    #[must_use]
    pub fn with_areas(mut self, areas: Arc<Areas>) -> Self {
        self.areas = Some(areas);
        self
    }

    /// Keeps the tiles of an area and makes its names searchable. Tiles the area already
    /// has are not fetched again, so an interrupted download can be resumed.
    ///
    /// When `progress` returns false, the download stops early.
    pub async fn keep(
        &self,
        download: Download,
        mut progress: impl FnMut(Kept) -> bool,
    ) -> Result<Outcome, Error> {
        let areas = self.areas.clone().ok_or(Error::NoAreas)?;
        let Download {
            area,
            tiles,
            max_bytes,
            parallel,
            centre,
        } = download;
        // Without its description, the service's tiles cannot be found again.
        if !self.config.url.contains("{z}") {
            let url = self.config.url.clone();
            let data = self
                .through_cache(url.clone(), DESCRIPTION_FRESH, self.download(&url))
                .await?;
            let areas = Arc::clone(&areas);
            blocking(move || areas.add_tile(area, &url, &data)).await?;
        }
        let deepest = tiles.iter().map(|tile| tile.z).max().unwrap_or(0);
        let mut kept = Kept {
            tiles: 0,
            of: u32::try_from(tiles.len()).unwrap_or(u32::MAX),
            bytes: 0,
            fetched: 0,
        };
        let mut names = NameSet::default();
        let mut fetched = stream::iter(tiles)
            .map(|id| {
                let areas = Arc::clone(&areas);
                async move { self.keep_tile(&areas, area, id, id.z == deepest).await }
            })
            .buffered(parallel.max(1));
        let mut state = AreaState::Ready;
        while let Some(result) = fetched.next().await {
            let (bytes, is_new, found) = result?;
            kept.tiles += 1;
            kept.bytes += bytes;
            if is_new {
                kept.fetched += bytes;
            }
            names.add(found);
            if !progress(kept) {
                state = AreaState::Incomplete;
                break;
            }
            if kept.fetched >= max_bytes && kept.tiles < kept.of {
                state = AreaState::Incomplete;
                break;
            }
        }
        drop(fetched);
        let place = names.main_place(centre).map(str::to_owned);
        let names = names.into_names();
        blocking(move || {
            // Every tile of a resumed download is read again, so its names are complete.
            areas.replace_names(area, &names)?;
            areas.set_state(area, state)?;
            Ok(Outcome { state, place })
        })
        .await
    }

    /// Keeps one tile for an area. Returns its size, whether it had to be fetched, and,
    /// when asked, its names.
    async fn keep_tile(
        &self,
        areas: &Arc<Areas>,
        area: i64,
        id: TileId,
        read_names: bool,
    ) -> Result<(u64, bool, Vec<crate::Name>), Error> {
        let key = self.key(id);
        let (has, check) = (Arc::clone(areas), key.clone());
        let stored = blocking(move || {
            Ok(match has.has_tile(area, &check)? {
                true => has.get(&check)?.map(|cached| cached.data),
                false => None,
            })
        })
        .await?;
        let is_new = stored.is_none();
        let data = match stored {
            Some(data) => data,
            None => {
                let data = self.tile(id).await?;
                let (keep, data) = (Arc::clone(areas), Arc::new(data));
                let kept = Arc::clone(&data);
                blocking(move || keep.add_tile(area, &key, &kept)).await?;
                Arc::unwrap_or_clone(data)
            }
        };
        let bytes = data.len() as u64;
        let names = if read_names {
            // A tile that cannot be read still counts; only its names are missed.
            blocking(move || match VectorTile::decode(&data) {
                Ok(tile) => Ok(names_in(&tile, id)),
                Err(error) => {
                    tracing::warn!(%error, ?id, "no names from a damaged tile");
                    Ok(Vec::new())
                }
            })
            .await?
        } else {
            Vec::new()
        };
        Ok((bytes, is_new, names))
    }

    fn key(&self, id: TileId) -> String {
        format!("{}#{}/{}/{}", self.config.url, id.z, id.x, id.y)
    }

    /// Returns the bytes of a tile, from disk when possible.
    ///
    /// A stored copy that has gone stale is still used when the service cannot be reached.
    pub async fn tile(&self, id: TileId) -> Result<Vec<u8>, Error> {
        let key = self.key(id);
        let fetch = async {
            let template = self.template().await?;
            let url = template
                .replace("{z}", &id.z.to_string())
                .replace("{x}", &id.x.to_string())
                .replace("{y}", &id.y.to_string());
            self.download(&url).await
        };
        self.through_cache(key, FRESH, fetch).await
    }

    async fn template(&self) -> Result<&str, Error> {
        self.template
            .get_or_try_init(|| async {
                let url = &self.config.url;
                if url.contains("{z}") {
                    return Ok(url.clone());
                }
                let data = self
                    .through_cache(url.clone(), DESCRIPTION_FRESH, self.download(url))
                    .await?;
                let description: TileJson = serde_json::from_slice(&unpack(&data)?)?;
                description.tiles.into_iter().next().ok_or(Error::NoTiles)
            })
            .await
            .map(String::as_str)
    }

    async fn through_cache(
        &self,
        key: String,
        fresh: Duration,
        fetch: impl Future<Output = Result<Vec<u8>, Error>>,
    ) -> Result<Vec<u8>, Error> {
        let (cache, areas, wanted) = (self.cache.clone(), self.areas.clone(), key.clone());
        let stored = blocking(move || {
            let cached = match cache {
                // A cache that fails must not hide the downloaded areas.
                Some(cache) => cache.get(&wanted).unwrap_or_else(|error| {
                    tracing::warn!(%error, "could not read the tile cache");
                    None
                }),
                None => None,
            };
            match (cached, areas) {
                (None, Some(areas)) => areas.get(&wanted),
                (cached, _) => Ok(cached),
            }
        })
        .await
        .unwrap_or_else(|error| {
            tracing::warn!(%error, "could not read stored tiles");
            None
        });
        let stale = match stored {
            Some(cached) if cached.age < fresh => return Ok(cached.data),
            other => other,
        };
        match fetch.await {
            Ok(data) => {
                let (cache, areas) = (self.cache.clone(), self.areas.clone());
                if cache.is_none() && areas.is_none() {
                    return Ok(data);
                }
                blocking(move || {
                    if let Some(cache) = cache
                        && let Err(error) = cache.put(&key, &data)
                    {
                        tracing::warn!(%error, "could not write to the tile cache");
                    }
                    // Downloaded areas stay as up to date as the rest of the map.
                    if let Some(areas) = areas
                        && let Err(error) = areas.refresh(&key, &data)
                    {
                        tracing::warn!(%error, "could not update a downloaded area");
                    }
                    Ok(data)
                })
                .await
            }
            Err(error) => stale.map(|cached| cached.data).ok_or(error),
        }
    }

    async fn download(&self, url: &str) -> Result<Vec<u8>, Error> {
        let response = self
            .client
            .get(url)
            // Tiles stay compressed until they are decoded.
            .header(header::ACCEPT_ENCODING, "gzip")
            .send()
            .await?;
        // Services leave out tiles that would be empty.
        if matches!(
            response.status(),
            StatusCode::NOT_FOUND | StatusCode::NO_CONTENT
        ) {
            return Ok(Vec::new());
        }
        Ok(response.error_for_status()?.bytes().await?.to_vec())
    }
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Error> + Send + 'static,
) -> Result<T, Error> {
    match tokio::task::spawn_blocking(work).await {
        Ok(result) => result,
        Err(error) => Err(Error::Io(std::io::Error::other(error))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    async fn server() -> MockServer {
        let server = MockServer::start().await;
        let json = format!(
            r#"{{"tiles":["{}/v1/{{z}}/{{x}}/{{y}}.pbf"]}}"#,
            server.uri()
        );
        Mock::given(method("GET"))
            .and(path("/planet"))
            .respond_with(ResponseTemplate::new(200).set_body_string(json))
            .mount(&server)
            .await;
        server
    }

    fn source(server: &MockServer, cache: Option<Cache>) -> Source {
        let config = SourceConfig {
            url: format!("{}/planet", server.uri()),
            user_agent: "test".into(),
        };
        Source::new(config, cache).unwrap()
    }

    #[tokio::test]
    async fn downloads_once_and_then_uses_the_cache() {
        let server = server().await;
        Mock::given(path("/v1/3/4/2.pbf"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(b"tile"))
            .expect(1)
            .mount(&server)
            .await;
        let folder = tempfile::tempdir().unwrap();
        let cache = Cache::open(&folder.path().join("tiles"), 1_000_000).unwrap();
        let source = source(&server, Some(cache));
        for _ in 0..2 {
            assert_eq!(source.tile(TileId::new(3, 4, 2)).await.unwrap(), b"tile");
        }
    }

    fn areas() -> Arc<Areas> {
        Arc::new(Areas::in_memory().unwrap())
    }

    #[tokio::test]
    async fn kept_areas_work_without_the_service() {
        let server = server().await;
        Mock::given(path("/v1/1/0/0.pbf"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(b"one"))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(path("/v1/1/1/0.pbf"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(b"two"))
            .expect(1)
            .mount(&server)
            .await;
        let areas = areas();
        let area = areas
            .create("Here", [rhumb_geo::LonLat::new(0.0, 0.0); 2])
            .unwrap();
        let download = Download {
            area,
            tiles: vec![TileId::new(1, 0, 0), TileId::new(1, 1, 0)],
            max_bytes: 1_000,
            parallel: 4,
            centre: LonLat::new(0.0, 0.0),
        };
        let online = source(&server, None).with_areas(Arc::clone(&areas));
        let mut seen = Vec::new();
        let outcome = online
            .keep(download.clone(), |kept| {
                seen.push(kept);
                true
            })
            .await
            .unwrap();
        assert_eq!(outcome.state, AreaState::Ready);
        let all = Kept {
            tiles: 2,
            of: 2,
            bytes: 6,
            fetched: 6,
        };
        assert_eq!(seen.last().unwrap(), &all);
        // Kept again, nothing is downloaded a second time.
        let mut last = None;
        online
            .keep(download, |kept| {
                last = Some(kept);
                true
            })
            .await
            .unwrap();
        assert_eq!(last.unwrap(), Kept { fetched: 0, ..all });

        // A new start of Rhumb, with the service failing.
        server.reset().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(503))
            .mount(&server)
            .await;
        let offline = source(&server, None).with_areas(areas);
        assert_eq!(offline.tile(TileId::new(1, 1, 0)).await.unwrap(), b"two");
        assert!(offline.tile(TileId::new(1, 1, 1)).await.is_err());
    }

    #[tokio::test]
    async fn downloads_stop_at_their_limit() {
        let server = server().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![7; 600]))
            .mount(&server)
            .await;
        let areas = areas();
        let area = areas
            .create("Big", [rhumb_geo::LonLat::new(0.0, 0.0); 2])
            .unwrap();
        let download = Download {
            area,
            tiles: rhumb_geo::TileId::new(0, 0, 0)
                .children()
                .into_iter()
                .collect(),
            max_bytes: 1_000,
            parallel: 1,
            centre: LonLat::new(0.0, 0.0),
        };
        let source = source(&server, None).with_areas(Arc::clone(&areas));
        let outcome = source.keep(download.clone(), |_| true).await.unwrap();
        assert_eq!(outcome.state, AreaState::Incomplete);
        let listed = &areas.list().unwrap()[0];
        assert_eq!((listed.tiles, listed.state), (2, AreaState::Incomplete));
        // Resumed, it fetches up to the limit again, and keeps what it had.
        let outcome = source.keep(download, |_| true).await.unwrap();
        assert_eq!(outcome.state, AreaState::Ready);
        assert_eq!(areas.list().unwrap()[0].tiles, 4);
    }

    #[tokio::test]
    async fn tiles_can_be_addressed_directly() {
        let server = MockServer::start().await;
        Mock::given(path("/imagery/3/2/4.jpg"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(b"jpeg"))
            .mount(&server)
            .await;
        let config = SourceConfig {
            url: format!("{}/imagery/{{z}}/{{y}}/{{x}}.jpg", server.uri()),
            user_agent: "test".into(),
        };
        let source = Source::new(config, None).unwrap();
        assert_eq!(source.tile(TileId::new(3, 4, 2)).await.unwrap(), b"jpeg");
    }

    #[tokio::test]
    async fn missing_tiles_are_empty_but_failures_are_errors() {
        let server = server().await;
        Mock::given(path("/v1/1/0/0.pbf"))
            .respond_with(ResponseTemplate::new(503))
            .mount(&server)
            .await;
        let source = source(&server, None);
        assert!(source.tile(TileId::new(1, 1, 1)).await.unwrap().is_empty());
        assert!(source.tile(TileId::new(1, 0, 0)).await.is_err());
    }
}
