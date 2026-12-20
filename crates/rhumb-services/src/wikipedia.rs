use crate::http::{Service, web_address};
use crate::{Error, Place};
use rhumb_geo::LonLat;
use serde::Deserialize;
use std::collections::HashMap;
use std::time::Duration;

const WIKIDATA: &str = "https://www.wikidata.org/w/api.php";
/// Stands for the language in the address of Wikipedia.
const LANGUAGE: &str = "{language}";

/// Finds encyclopedia articles about places.
#[derive(Debug)]
pub struct Wikipedia {
    /// The user's language first, then English.
    editions: Vec<(String, Service)>,
    wikidata: Service,
    photos: Service,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Article {
    pub title: String,
    /// The first sentences.
    pub extract: String,
    pub url: String,
    /// Address of the main picture.
    photo: Option<String>,
    /// The page that names the picture's author and licence.
    pub photo_page: Option<String>,
}

/// A decoded picture, four bytes per pixel.
#[derive(Clone)]
pub struct Photo {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl std::fmt::Debug for Photo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Photo({}x{})", self.width, self.height)
    }
}

impl Wikipedia {
    /// `address` is the site, in which `{language}` stands for the language.
    pub fn new(address: &str, user_agent: &str, language: &str) -> Result<Self, Error> {
        let pause = Duration::from_millis(200);
        let is_code = (2..=3).contains(&language.len())
            && language.bytes().all(|letter| letter.is_ascii_lowercase());
        let mut languages = vec![if is_code { language } else { "en" }];
        if languages != ["en"] && address.contains(LANGUAGE) {
            languages.push("en");
        }
        let editions = languages
            .into_iter()
            .map(|language| {
                let site = address.replace(LANGUAGE, language);
                Ok((language.to_owned(), Service::new(&site, user_agent, pause)?))
            })
            .collect::<Result<_, Error>>()?;
        let wikidata = if address.is_empty() { "" } else { WIKIDATA };
        Ok(Self {
            editions,
            wikidata: Service::new(wikidata, user_agent, pause)?,
            photos: Service::new("", user_agent, pause)?,
        })
    }

    /// Finds the article named like the place, if it is about something at the same spot.
    pub async fn about(&self, place: &Place) -> Result<Option<Article>, Error> {
        for (_, edition) in &self.editions {
            let near = Some((place.position, place.reach() * 1.5));
            let found = article(edition, &place.name, near).await?;
            if found.is_some() {
                return Ok(found);
            }
        }
        Ok(None)
    }

    /// Finds the article that belongs to an entry in Wikidata.
    pub async fn by_wikidata(&self, id: &str) -> Result<Option<Article>, Error> {
        let sites: Vec<_> = self
            .editions
            .iter()
            .map(|(language, _)| format!("{language}wiki"))
            .collect();
        let url = self.wikidata.url(
            "",
            &[
                ("action", "wbgetentities"),
                ("ids", id),
                ("props", "sitelinks"),
                ("sitefilter", &sites.join("|")),
                ("format", "json"),
            ],
        )?;
        let answer: Entities = self.wikidata.json(url).await?;
        let Some(entity) = answer.entities.get(id) else {
            return Ok(None);
        };
        for ((_, edition), site) in self.editions.iter().zip(&sites) {
            if let Some(link) = entity.sitelinks.get(site) {
                return article(edition, &link.title, None).await;
            }
        }
        Ok(None)
    }

    pub async fn photo(&self, article: &Article) -> Result<Option<Photo>, Error> {
        let Some(address) = &article.photo else {
            return Ok(None);
        };
        let url = web_address(address)?;
        let trusted = url.scheme() == "https"
            && url
                .host_str()
                .is_some_and(|host| host.ends_with(".wikimedia.org"));
        if !trusted {
            return Err(Error::Address(address.clone()));
        }
        let data = self.photos.bytes(url).await?;
        tokio::task::spawn_blocking(move || decode(&data))
            .await
            .map_err(|error| Error::Unexpected(error.to_string()))?
            .map(Some)
    }
}

fn decode(data: &[u8]) -> Result<Photo, Error> {
    let unreadable = |error: image::ImageError| Error::Unexpected(error.to_string());
    let mut reader = image::ImageReader::new(std::io::Cursor::new(data))
        .with_guessed_format()
        .map_err(|error| Error::Unexpected(error.to_string()))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    reader.limits(limits);
    let pixels = reader.decode().map_err(unreadable)?.into_rgba8();
    Ok(Photo {
        width: pixels.width(),
        height: pixels.height(),
        pixels: pixels.into_raw(),
    })
}

/// Leaves out the first brackets if they explain how to pronounce the name.
fn without_pronunciation(text: &str) -> String {
    let brackets = text.find(" (").and_then(|start| {
        let mut depth = 0;
        let end = text[start..].char_indices().find_map(|(index, letter)| {
            match letter {
                '(' => depth += 1,
                ')' => depth -= 1,
                _ => {}
            }
            (letter == ')' && depth == 0).then_some(start + index + 1)
        })?;
        Some((start, end))
    });
    match brackets {
        Some((start, end)) if text[start..end].contains(['[', 'ˈ', 'ˌ', 'ː']) => {
            format!("{}{}", &text[..start], &text[end..])
        }
        _ => text.to_owned(),
    }
}

async fn article(
    edition: &Service,
    title: &str,
    near: Option<(LonLat, f64)>,
) -> Result<Option<Article>, Error> {
    let url = edition.url(
        "w/api.php",
        &[
            ("action", "query"),
            ("format", "json"),
            ("formatversion", "2"),
            ("redirects", "1"),
            ("titles", title),
            ("prop", "extracts|coordinates|pageimages|info"),
            ("exintro", "1"),
            ("explaintext", "1"),
            ("exsentences", "2"),
            ("piprop", "thumbnail|name"),
            ("pithumbsize", "640"),
            ("inprop", "url"),
        ],
    )?;
    let file_page = edition.url("wiki", &[])?;
    let answer: Answer = edition.json(url).await?;
    let page = answer
        .query
        .and_then(|query| query.pages.into_iter().next());
    let Some(page) = page.filter(|page| !page.missing && !page.extract.is_empty()) else {
        return Ok(None);
    };
    if let Some((position, reach)) = near {
        // Pages that only share the name have other coordinates, or none.
        let is_here = page.coordinates.iter().any(|at| {
            LonLat::checked(at.lon, at.lat).is_some_and(|at| at.distance_to(position) <= reach)
        });
        if !is_here {
            return Ok(None);
        }
    }
    let photo_page = page.pageimage.map(|name| {
        let mut url = file_page;
        url.set_query(None);
        if let Ok(mut path) = url.path_segments_mut() {
            path.push(&format!("File:{name}"));
        }
        url.to_string()
    });
    Ok(Some(Article {
        title: page.title,
        extract: without_pronunciation(page.extract.trim()),
        url: web_address(&page.fullurl)?.to_string(),
        photo: page.thumbnail.map(|thumbnail| thumbnail.source),
        photo_page,
    }))
}

#[derive(Deserialize)]
struct Answer {
    query: Option<Query>,
}

#[derive(Deserialize)]
struct Query {
    #[serde(default)]
    pages: Vec<Page>,
}

#[derive(Deserialize)]
struct Page {
    title: String,
    #[serde(default)]
    missing: bool,
    #[serde(default)]
    extract: String,
    #[serde(default)]
    fullurl: String,
    #[serde(default)]
    coordinates: Vec<Coordinate>,
    thumbnail: Option<Thumbnail>,
    pageimage: Option<String>,
}

#[derive(Deserialize)]
struct Coordinate {
    lat: f64,
    lon: f64,
}

#[derive(Deserialize)]
struct Thumbnail {
    source: String,
}

#[derive(Deserialize)]
struct Entities {
    #[serde(default)]
    entities: HashMap<String, Entity>,
}

#[derive(Deserialize)]
struct Entity {
    #[serde(default)]
    sitelinks: HashMap<String, SiteLink>,
}

#[derive(Deserialize)]
struct SiteLink {
    title: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    async fn wikipedia() -> (Wikipedia, MockServer) {
        let server = MockServer::start().await;
        let answer = include_str!("../tests/data/article.json");
        Mock::given(path("/w/api.php"))
            .and(query_param("titles", "Brandenburg Gate"))
            .respond_with(ResponseTemplate::new(200).set_body_string(answer))
            .mount(&server)
            .await;
        Mock::given(path("/data"))
            .and(query_param("sitefilter", "enwiki"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_string(include_str!("../tests/data/wikidata.json")),
            )
            .mount(&server)
            .await;
        let mut wikipedia = Wikipedia::new(&server.uri(), "test", "en").unwrap();
        let data = format!("{}/data", server.uri());
        wikipedia.wikidata = Service::new(&data, "test", Duration::ZERO).unwrap();
        (wikipedia, server)
    }

    #[tokio::test]
    async fn the_article_must_be_about_the_same_spot() {
        let (wikipedia, _server) = wikipedia().await;
        let here = LonLat::new(13.3777, 52.5163);
        let gate = Place::at(here, "Brandenburg Gate", "Gate");
        let article = wikipedia.about(&gate).await.unwrap().unwrap();
        assert!(article.extract.contains("monument"));
        let photo_page = article.photo_page.unwrap();
        assert!(
            photo_page.ends_with("/wiki/File:Brandenburger_Tor_abends.jpg"),
            "{photo_page}"
        );

        let street = Place::at(LonLat::new(-91.5, 34.5), "Brandenburg Gate", "Street");
        assert_eq!(wikipedia.about(&street).await.unwrap(), None);
    }

    #[tokio::test]
    async fn wikidata_leads_to_the_article() {
        let (wikipedia, _server) = wikipedia().await;
        let article = wikipedia.by_wikidata("Q82425").await.unwrap().unwrap();
        assert_eq!(article.title, "Brandenburg Gate");
        assert_eq!(wikipedia.by_wikidata("Q1").await.unwrap(), None);
    }

    #[tokio::test]
    async fn photos_only_come_from_wikimedia() {
        let (wikipedia, _server) = wikipedia().await;
        let article = Article {
            title: String::new(),
            extract: String::new(),
            url: String::new(),
            photo: Some("https://example.org/wikimedia.org.jpg".into()),
            photo_page: None,
        };
        assert!(matches!(
            wikipedia.photo(&article).await,
            Err(Error::Address(_))
        ));
    }

    #[test]
    fn pronunciations_are_left_out() {
        let shorten = without_pronunciation;
        assert_eq!(
            shorten("Bonn (German: [bɔn] (listen)) is a city."),
            "Bonn is a city."
        );
        assert_eq!(shorten("York (a city) is old."), "York (a city) is old.");
        assert_eq!(shorten("Odd ([bracket"), "Odd ([bracket");
    }

    #[test]
    fn damaged_photos_are_errors() {
        assert!(decode(b"not a picture").is_err());
    }
}
