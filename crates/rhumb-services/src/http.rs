//! Polite access to a web service.

use crate::Error;
use lru::LruCache;
use reqwest::StatusCode;
use reqwest::header::{HeaderMap, HeaderValue};
use serde::de::DeserializeOwned;
use std::num::NonZeroUsize;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::time::{Instant, sleep_until};
use url::Url;

/// Answers kept in memory. They are never written to disk, as they tell what was looked up.
const REMEMBERED: NonZeroUsize = NonZeroUsize::new(64).expect("not zero");
const MAX_BYTES: usize = 8 * 1024 * 1024;
const FIRST_BREAK: Duration = Duration::from_secs(5);
const LONGEST_BREAK: Duration = Duration::from_secs(600);

/// Sends requests one after another with a pause between them, remembers answers, and leaves
/// a struggling service alone for a while.
#[derive(Debug)]
pub(crate) struct Service {
    base: Option<Url>,
    client: reqwest::Client,
    headers: HeaderMap,
    pause: Duration,
    state: Mutex<State>,
}

#[derive(Debug)]
struct State {
    answers: LruCache<String, Vec<u8>>,
    next_request: Instant,
    failures: u32,
    resting_until: Instant,
}

impl Service {
    /// An empty `address` turns the service off.
    pub fn new(address: &str, user_agent: &str, pause: Duration) -> Result<Self, Error> {
        let base = match address.trim() {
            "" => None,
            address => Some(web_address(address)?),
        };
        let client = reqwest::Client::builder()
            .user_agent(user_agent)
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(20))
            .build()?;
        let now = Instant::now();
        Ok(Self {
            base,
            client,
            headers: HeaderMap::new(),
            pause,
            state: Mutex::new(State {
                answers: LruCache::new(REMEMBERED),
                next_request: now,
                failures: 0,
                resting_until: now,
            }),
        })
    }

    /// Sends a header with every request.
    pub fn with_header(mut self, name: &'static str, value: &'static str) -> Self {
        self.headers.insert(name, HeaderValue::from_static(value));
        self
    }

    /// The address of `path` with a query. The path replaces nothing: it is added to the base.
    pub fn url(&self, path: &str, query: &[(&str, &str)]) -> Result<Url, Error> {
        let mut url = self.base.clone().ok_or(Error::Disabled)?;
        if !path.is_empty() {
            let joined = format!("{}/{path}", url.path().trim_end_matches('/'));
            url.set_path(&joined);
        }
        url.query_pairs_mut().extend_pairs(query);
        Ok(url)
    }

    pub async fn json<T: DeserializeOwned>(&self, url: Url) -> Result<T, Error> {
        let key = url.to_string();
        let data = self.bytes(url).await?;
        serde_json::from_slice(&data).map_err(|error| {
            // Asking again may help, so do not hold on to a broken answer.
            self.lock().answers.pop(&key);
            error.into()
        })
    }

    pub async fn bytes(&self, url: Url) -> Result<Vec<u8>, Error> {
        let key = url.to_string();
        let start = {
            let mut state = self.lock();
            if let Some(answer) = state.answers.get(&key) {
                return Ok(answer.clone());
            }
            let now = Instant::now();
            if state.resting_until > now {
                return Err(Error::Busy);
            }
            let start = state.next_request.max(now);
            state.next_request = start + self.pause;
            start
        };
        sleep_until(start).await;
        let answer = self.download(url).await;
        let mut state = self.lock();
        match &answer {
            Ok(data) => {
                state.failures = 0;
                state.answers.put(key, data.clone());
            }
            Err(Error::Busy) => {
                let rest = FIRST_BREAK * 2u32.pow(state.failures.min(8));
                state.failures += 1;
                state.resting_until = Instant::now() + rest.min(LONGEST_BREAK);
            }
            Err(_) => {}
        }
        answer
    }

    async fn download(&self, url: Url) -> Result<Vec<u8>, Error> {
        let response = self.client.get(url).headers(self.headers.clone());
        let mut response = response.send().await?;
        let status = response.status();
        if status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error() {
            return Err(Error::Busy);
        }
        let refused = status == StatusCode::BAD_REQUEST;
        if !refused {
            response = response.error_for_status()?;
        }
        let mut data = Vec::new();
        while let Some(part) = response.chunk().await? {
            if data.len() + part.len() > MAX_BYTES {
                return Err(Error::Unexpected("the answer is too long".to_owned()));
            }
            data.extend_from_slice(&part);
        }
        if refused {
            return Err(Error::Refused(String::from_utf8_lossy(&data).into_owned()));
        }
        Ok(data)
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Accepts only addresses that a browser would open as a web page.
pub(crate) fn web_address(text: &str) -> Result<Url, Error> {
    Url::parse(text)
        .ok()
        .filter(|url| matches!(url.scheme(), "http" | "https") && url.has_host())
        .ok_or_else(|| Error::Address(text.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::path;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn service(server: &MockServer) -> Service {
        Service::new(&server.uri(), "test", Duration::ZERO).unwrap()
    }

    #[tokio::test]
    async fn the_same_question_is_asked_once() {
        let server = MockServer::start().await;
        Mock::given(path("/a"))
            .respond_with(ResponseTemplate::new(200).set_body_string("[1]"))
            .expect(1)
            .mount(&server)
            .await;
        let service = service(&server);
        for _ in 0..2 {
            let url = service.url("a", &[("q", "x")]).unwrap();
            assert_eq!(service.json::<Vec<u8>>(url).await.unwrap(), [1]);
        }
    }

    #[tokio::test]
    async fn a_failing_service_gets_a_break() {
        let server = MockServer::start().await;
        Mock::given(path("/a"))
            .respond_with(ResponseTemplate::new(503))
            .expect(1)
            .mount(&server)
            .await;
        let service = service(&server);
        for _ in 0..3 {
            let url = service.url("a", &[]).unwrap();
            assert!(matches!(service.bytes(url).await, Err(Error::Busy)));
        }
    }

    #[tokio::test]
    async fn requests_keep_their_distance() {
        let server = MockServer::start().await;
        Mock::given(path("/a"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        let pause = Duration::from_millis(60);
        let service = Service::new(&server.uri(), "test", pause).unwrap();
        let started = Instant::now();
        let ask = |q| service.bytes(service.url("a", &[("q", q)]).unwrap());
        let (one, two, three) = tokio::join!(ask("1"), ask("2"), ask("3"));
        assert!(one.is_ok() && two.is_ok() && three.is_ok());
        assert!(started.elapsed() >= pause * 2);
    }

    #[test]
    fn addresses_are_checked() {
        assert!(Service::new("file:///etc/passwd", "test", Duration::ZERO).is_err());
        let off = Service::new("", "test", Duration::ZERO).unwrap();
        assert!(matches!(off.url("a", &[]), Err(Error::Disabled)));
        let nested = Service::new("https://example.org/maps/", "test", Duration::ZERO).unwrap();
        let url = nested.url("api", &[("q", "a b&c")]).unwrap();
        assert_eq!(url.as_str(), "https://example.org/maps/api?q=a+b%26c");
    }
}
