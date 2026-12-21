use crate::{Cache, Error, decode::unpack};
use reqwest::{StatusCode, header};
use rhumb_geo::TileId;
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
    template: OnceCell<String>,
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
            template: OnceCell::new(),
        })
    }

    /// Returns the bytes of a tile, from disk when possible.
    ///
    /// A stored copy that has gone stale is still used when the service cannot be reached.
    pub async fn tile(&self, id: TileId) -> Result<Vec<u8>, Error> {
        let key = format!("{}#{}/{}/{}", self.config.url, id.z, id.x, id.y);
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
        let stored = match &self.cache {
            Some(cache) => {
                let (cache, key) = (Arc::clone(cache), key.clone());
                blocking(move || cache.get(&key))
                    .await
                    .unwrap_or_else(|error| {
                        tracing::warn!(%error, "could not read the tile cache");
                        None
                    })
            }
            None => None,
        };
        let stale = match stored {
            Some(cached) if cached.age < fresh => return Ok(cached.data),
            other => other,
        };
        match fetch.await {
            Ok(data) => {
                let Some(cache) = self.cache.clone() else {
                    return Ok(data);
                };
                blocking(move || {
                    if let Err(error) = cache.put(&key, &data) {
                        tracing::warn!(%error, "could not write to the tile cache");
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
