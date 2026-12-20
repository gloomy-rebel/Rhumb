use crate::http::{Service, web_address};
use crate::{Error, OsmId};
use serde::Deserialize;
use std::collections::HashMap;
use std::time::Duration;

/// Looks up what OpenStreetMap knows about a place, using an Overpass server.
#[derive(Debug)]
pub struct Overpass {
    service: Service,
}

/// Details that only some places have.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Facts {
    /// Opening hours in OpenStreetMap's notation.
    pub hours: Option<String>,
    pub website: Option<String>,
    pub phone: Option<String>,
    /// The place's number in Wikidata, such as `Q82425`.
    pub wikidata: Option<String>,
}

#[derive(Deserialize)]
struct Answer {
    elements: Vec<Element>,
    /// Set when the server gave up half-way.
    remark: Option<String>,
}

#[derive(Deserialize)]
struct Element {
    #[serde(default)]
    tags: HashMap<String, String>,
}

impl Overpass {
    pub fn new(address: &str, user_agent: &str) -> Result<Self, Error> {
        Ok(Self {
            service: Service::new(address, user_agent, Duration::from_secs(1))?,
        })
    }

    pub async fn facts(&self, OsmId { kind, id }: OsmId) -> Result<Facts, Error> {
        let query = format!("[out:json][timeout:10];{kind}({id});out tags;");
        let url = self.service.url("", &[("data", &query)])?;
        let answer: Answer = self.service.json(url).await?;
        match (answer.elements.into_iter().next(), answer.remark) {
            (Some(element), _) => Ok(Facts::from_tags(&element.tags)),
            (None, Some(remark)) => Err(Error::Unexpected(remark)),
            (None, None) => Ok(Facts::default()),
        }
    }
}

impl Facts {
    fn from_tags(tags: &HashMap<String, String>) -> Self {
        let first = |keys: &[&str]| {
            let value = keys.iter().find_map(|key| tags.get(*key))?.trim();
            (!value.is_empty()).then(|| value.to_owned())
        };
        Self {
            hours: first(&["opening_hours"]),
            website: first(&["website", "contact:website", "url"]).and_then(|address| {
                let complete = if address.contains(':') {
                    address
                } else {
                    format!("https://{address}")
                };
                web_address(&complete).ok().map(String::from)
            }),
            phone: first(&["phone", "contact:phone"])
                .map(|phones| phones.split(';').next().unwrap_or_default().to_owned()),
            wikidata: first(&["wikidata"]).filter(|id| {
                id.strip_prefix('Q')
                    .is_some_and(|number| number.parse::<u64>().is_ok())
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::OsmKind;
    use wiremock::matchers::query_param;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn reads_the_useful_tags() {
        let server = MockServer::start().await;
        let answer = include_str!("../tests/data/facts.json");
        Mock::given(query_param(
            "data",
            "[out:json][timeout:10];node(1);out tags;",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_string(answer))
        .mount(&server)
        .await;
        let overpass = Overpass::new(&server.uri(), "test").unwrap();
        let id = OsmId {
            kind: OsmKind::Node,
            id: 1,
        };
        let facts = overpass.facts(id).await.unwrap();
        assert_eq!(facts.website.unwrap(), "https://www.example.org/cafe");
        assert_eq!(facts.phone.unwrap(), "+49 30 123456");
        assert_eq!(facts.wikidata.unwrap(), "Q82425");
        assert!(facts.hours.unwrap().starts_with("Mo-Fr"));
    }

    #[test]
    fn only_web_pages_become_links() {
        let website = |address: &str| {
            let tags = HashMap::from([("website".to_owned(), address.to_owned())]);
            Facts::from_tags(&tags).website
        };
        assert_eq!(website("file:///etc/passwd"), None);
        assert_eq!(website("javascript:alert(1)"), None);
        assert_eq!(website("http://a.org/x").unwrap(), "http://a.org/x");
    }

    #[tokio::test]
    async fn an_answer_cut_short_is_an_error() {
        let server = MockServer::start().await;
        let answer = r#"{"elements":[],"remark":"runtime error: out of memory"}"#;
        Mock::given(wiremock::matchers::any())
            .respond_with(ResponseTemplate::new(200).set_body_string(answer))
            .mount(&server)
            .await;
        let overpass = Overpass::new(&server.uri(), "test").unwrap();
        let id = OsmId {
            kind: OsmKind::Way,
            id: 2,
        };
        assert!(overpass.facts(id).await.is_err());
    }
}
