//! Finding places and showing what is known about them.

use crate::app::{App, Message as AppMessage};
use crate::offline;
use crate::settings::Settings;
use iced::widget::{image, operation};
use iced::{Task, clipboard};
use rhumb_geo::{Camera, LonLat, World, parse_position};
use rhumb_render::{Hit, MapPlace, Pin};
use rhumb_services::{
    Article, Departure, Error, Facts, Hours, Motis, Overpass, Photon, Place, Valhalla, Wikipedia,
};
use std::sync::Arc;
use std::time::Duration;

pub const FIELD: &str = "search";
/// Width of the panel, including the margin on its left.
pub const PANEL: f64 = 374.0;
/// Below this width the panel is not taken into account when the map moves.
const WIDE: f64 = 700.0;
const RECENT_SHOWN: usize = 8;
/// How long to wait for more letters before asking the service, if that is allowed at all.
const TYPING_PAUSE: Duration = Duration::from_millis(300);

#[derive(Debug, Clone)]
pub enum Message {
    Open,
    /// Empties the search field and closes everything.
    Clear,
    /// Leaves the place card, or the list, or the field.
    Back,
    Typed(String),
    Submit,
    /// Looks for the text if nothing was typed since.
    Paused(u64),
    Highlight(i32),
    Choose(usize),
    Found(u64, Result<Vec<Place>, String>),
    Resolved(u64, Box<Place>),
    Facts(u64, Result<(Facts, Option<Hours>), String>),
    Article(u64, Option<Article>),
    Photo(u64, image::Handle),
    Departures(u64, Result<Vec<Departure>, String>),
    ToggleHours,
    Copy(&'static str, String),
    ForgetCopy(u64),
    ClearRecent,
    OpenPage(String),
}

pub struct Finder {
    pub is_open: bool,
    pub query: String,
    pub list: List,
    pub highlighted: Option<usize>,
    pub card: Option<Card>,
    /// What was copied a moment ago.
    pub copied: Option<&'static str>,
    copies: u64,
    /// Answers to earlier searches and cards are ignored.
    search: u64,
    opened: u64,
    pub services: Arc<Services>,
    /// What each pin on the map stands for.
    pins: Vec<PinTarget>,
}

#[derive(Debug, Clone)]
enum PinTarget {
    /// A search result, by its number.
    Result(usize),
    Place(Box<Place>),
}

pub enum List {
    Empty,
    Suggestions(Vec<Suggestion>),
    Searching,
    Results(Vec<Place>),
    Problem(String),
}

#[derive(Debug, Clone)]
pub struct Suggestion {
    pub source: Origin,
    pub place: Place,
}

impl Suggestion {
    /// Coordinates and codes are exact, so there is nothing to search for.
    pub fn is_exact(&self) -> bool {
        self.source == Origin::Position
    }
}

impl List {
    /// The number of rows that can be highlighted.
    pub fn rows(&self, query: &str) -> usize {
        match self {
            // The last row starts a search.
            Self::Suggestions(items) => items.len() + usize::from(!query.trim().is_empty()),
            Self::Results(places) => places.len(),
            _ => 0,
        }
    }

    /// The row to highlight after moving up or down.
    pub fn next_row(row: Option<usize>, step: i32, rows: usize) -> Option<usize> {
        let rows = rows as i32;
        let next = match row {
            Some(row) => row as i32 + step,
            None if step > 0 => 0,
            None => rows - 1,
        };
        (rows > 0).then(|| next.rem_euclid(rows) as usize)
    }
}

/// Where a suggestion comes from, and so how much is known about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Recent,
    Position,
    /// A name on the map, which belongs to an area such as a city or to a single spot.
    Map {
        is_area: bool,
    },
}

/// How many departures a station's card shows.
const DEPARTURES: usize = 8;

/// Whether a kind of place is where public transport stops.
fn is_stop(kind: &str) -> bool {
    let kind = kind.to_lowercase();
    [
        "station",
        "bus stop",
        "tram stop",
        "halt",
        "stop position",
        "platform",
        "ferry terminal",
    ]
    .iter()
    .any(|stop| kind.ends_with(stop))
}

/// The place that is shown in detail.
pub struct Card {
    pub place: Place,
    pub facts: Lookup<Facts>,
    pub hours: Option<Hours>,
    pub shows_week: bool,
    pub article: Lookup<Article>,
    pub photo: Option<image::Handle>,
    /// Only for stations and stops.
    pub departures: Lookup<Vec<Departure>>,
    asked_wikidata: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Lookup<T> {
    Pending,
    Missing,
    Failed,
    Done(T),
}

pub struct Services {
    photon: Photon,
    overpass: Overpass,
    wikipedia: Wikipedia,
    pub valhalla: Valhalla,
    pub motis: Motis,
}

impl Services {
    fn new(settings: &Settings, user_agent: &str, language: &str) -> Result<Self, Error> {
        Ok(Self {
            photon: or_off(&settings.search_service, |address| {
                Photon::new(address, user_agent, language)
            })?,
            overpass: or_off(&settings.details_service, |address| {
                Overpass::new(address, user_agent)
            })?,
            wikipedia: or_off(&settings.wikipedia, |address| {
                Wikipedia::new(address, user_agent, language)
            })?,
            valhalla: or_off(&settings.route_service, |address| {
                Valhalla::new(address, user_agent, language)
            })?,
            motis: or_off(&settings.transit_service, |address| {
                Motis::new(address, user_agent, language)
            })?,
        })
    }

    /// Completes a place of which only the name and the position are known.
    async fn resolve(&self, mut place: Place, is_area: bool, zoom: f64) -> Place {
        let at = place.position;
        let result = if is_area {
            self.photon.search(&place.name, at, zoom).await
        } else {
            self.photon.around(at, 10).await
        };
        let found = result.unwrap_or_else(|error| {
            tracing::warn!(%error, "could not look up a place");
            Vec::new()
        });
        let name = place.name.to_lowercase();
        let distance = |other: &Place| other.position.distance_to(at);
        let same = found
            .iter()
            .filter(|other| {
                let reach = if is_area {
                    other.reach().max(30_000.0)
                } else {
                    300.0
                };
                other.name.to_lowercase() == name && distance(other) < reach
            })
            .min_by(|a, b| distance(a).total_cmp(&distance(b)));
        if let Some(same) = same {
            place.address = same.address.clone();
            place.extent = same.extent;
            place.osm = same.osm;
        } else if !is_area {
            place.address = address_near(at, &found);
        }
        place
    }

    /// Names the address of a bare position.
    async fn describe(&self, mut place: Place) -> Place {
        match self.photon.around(place.position, 1).await {
            Ok(found) => place.address = address_near(place.position, &found),
            Err(error) => tracing::warn!(%error, "could not look up an address"),
        }
        let street = place.address.street_line();
        if !street.is_empty() {
            place.name = street;
        }
        place
    }
}

/// A mistake in one address should only turn off the service it belongs to.
fn or_off<T>(address: &str, build: impl Fn(&str) -> Result<T, Error>) -> Result<T, Error> {
    build(address).or_else(|error| {
        tracing::error!(%error, "a service is turned off");
        build("")
    })
}

/// The nearest address, without the street when that is too far away to be right.
fn address_near(position: LonLat, found: &[Place]) -> rhumb_services::Address {
    let Some(nearest) = found.first() else {
        return rhumb_services::Address::default();
    };
    let mut address = nearest.address.clone();
    if nearest.position.distance_to(position) > 100.0 {
        address.street.clear();
        address.house_number.clear();
        address.postcode.clear();
    }
    address
}

fn explain(error: &Error) -> String {
    match error {
        Error::Disabled => tr!("search-off"),
        Error::Busy => tr!("search-busy"),
        Error::Network(_) => tr!("search-unreachable"),
        _ => tr!("search-unreadable"),
    }
    .to_owned()
}

impl Finder {
    pub fn new(settings: &Settings, user_agent: &str, language: &str) -> Result<Self, Error> {
        Ok(Self {
            is_open: false,
            query: String::new(),
            list: List::Empty,
            highlighted: None,
            card: None,
            copied: None,
            copies: 0,
            search: 0,
            opened: 0,
            services: Arc::new(Services::new(settings, user_agent, language)?),
            pins: Vec::new(),
        })
    }

    /// Closes the card, so that answers about its place are ignored.
    pub fn close_card(&mut self) {
        if self.card.take().is_some() {
            self.opened += 1;
        }
    }

    fn rows(&self) -> usize {
        self.list.rows(&self.query)
    }

    /// Closes the panel and forgets what was searched for.
    pub fn reset(&mut self) {
        self.is_open = false;
        self.query.clear();
        self.list = List::Empty;
        self.highlighted = None;
        self.card = None;
        self.search += 1;
        self.opened += 1;
    }
}

impl Card {
    fn new(place: Place) -> Self {
        Self {
            place,
            facts: Lookup::Pending,
            hours: None,
            shows_week: false,
            article: Lookup::Pending,
            photo: None,
            departures: Lookup::Missing,
            asked_wikidata: false,
        }
    }
}

impl App {
    /// Whether the up and down keys belong to a list.
    pub fn finder_has_rows(&self) -> bool {
        self.finder.is_open && self.finder.card.is_none() && self.finder.rows() > 0
    }

    pub fn find(&mut self, message: Message) -> Task<AppMessage> {
        match message {
            Message::Open => {
                self.popover = None;
                self.library.shown = None;
                if self.directions.is_some() {
                    self.close_directions();
                }
                self.finder.is_open = true;
                if self.finder.card.take().is_some() {
                    self.finder.opened += 1;
                }
                if !matches!(self.finder.list, List::Results(_)) {
                    self.suggest();
                }
                self.update_pins();
                return Task::batch([operation::focus(FIELD), operation::select_all(FIELD)]);
            }
            Message::Clear => {
                self.library.shown = None;
                self.finder.reset();
                self.update_pins();
            }
            Message::Back => {
                let has_results = matches!(self.finder.list, List::Results(_));
                let has_shelf = self.library.shown.is_some();
                if self.finder.card.is_some() && (has_results || has_shelf) {
                    self.finder.close_card();
                } else {
                    self.finder.reset();
                }
                self.update_pins();
            }
            Message::Typed(query) => {
                self.finder.query = query;
                self.finder.search += 1;
                self.suggest();
                self.update_pins();
                if self.settings.search_while_typing && self.finder.query.trim().len() > 2 {
                    let search = self.finder.search;
                    return Task::perform(tokio::time::sleep(TYPING_PAUSE), move |()| {
                        Message::Paused(search).into()
                    });
                }
            }
            Message::Submit => return self.submit(),
            Message::Paused(search) if search == self.finder.search => return self.search(),
            Message::Highlight(step) => {
                let rows = self.finder.rows();
                self.finder.highlighted = List::next_row(self.finder.highlighted, step, rows);
            }
            Message::Choose(index) => return self.choose(index),
            Message::Found(search, result) if search == self.finder.search => {
                return self.found(result);
            }
            Message::Resolved(opened, place) if opened == self.finder.opened => {
                if let Some(card) = &mut self.finder.card {
                    card.place = (*place).clone();
                }
                self.card_opened();
                self.remember(&place);
                self.update_pins();
                return self.load_details(&place);
            }
            Message::Departures(opened, result) if opened == self.finder.opened => {
                if let Some(card) = &mut self.finder.card {
                    card.departures = match result {
                        Ok(departures) if departures.is_empty() => Lookup::Missing,
                        Ok(departures) => Lookup::Done(departures),
                        Err(error) => {
                            tracing::warn!(error, "could not look up departures");
                            Lookup::Failed
                        }
                    };
                }
            }
            Message::Facts(opened, result) if opened == self.finder.opened => {
                if let Some(card) = &mut self.finder.card {
                    card.facts = match result {
                        Ok((facts, hours)) => {
                            card.hours = hours;
                            Lookup::Done(facts)
                        }
                        Err(error) => {
                            tracing::warn!(error, "could not look up details");
                            Lookup::Failed
                        }
                    };
                }
                return self.ask_wikidata();
            }
            Message::Article(opened, article) if opened == self.finder.opened => {
                let Some(card) = &mut self.finder.card else {
                    return Task::none();
                };
                let Some(article) = article else {
                    card.article = Lookup::Missing;
                    return self.ask_wikidata();
                };
                card.article = Lookup::Done(article.clone());
                let services = Arc::clone(&self.finder.services);
                return Task::perform(
                    async move {
                        let photo = services.wikipedia.photo(&article).await;
                        photo
                            .inspect_err(|error| tracing::warn!(%error, "could not load a photo"))
                            .ok()
                            .flatten()
                    },
                    |photo| photo,
                )
                .and_then(move |photo| {
                    let handle = image::Handle::from_rgba(photo.width, photo.height, photo.pixels);
                    Task::done(Message::Photo(opened, handle).into())
                });
            }
            Message::Photo(opened, photo) if opened == self.finder.opened => {
                if let Some(card) = &mut self.finder.card {
                    card.photo = Some(photo);
                }
            }
            Message::ToggleHours => {
                if let Some(card) = &mut self.finder.card {
                    card.shows_week = !card.shows_week;
                }
            }
            Message::Copy(what, text) => {
                self.finder.copied = Some(what);
                self.finder.copies += 1;
                let copy = self.finder.copies;
                let forget = tokio::time::sleep(Duration::from_millis(1600));
                return Task::batch([
                    clipboard::write(text),
                    Task::perform(forget, move |()| Message::ForgetCopy(copy).into()),
                ]);
            }
            Message::ForgetCopy(copy) => {
                if copy == self.finder.copies {
                    self.finder.copied = None;
                }
            }
            Message::ClearRecent => {
                self.library.clear_recent();
                self.suggest();
            }
            Message::OpenPage(address) => self.open_page(&address),
            // Answers that came too late.
            Message::Paused(_)
            | Message::Found(..)
            | Message::Resolved(..)
            | Message::Facts(..)
            | Message::Article(..)
            | Message::Photo(..)
            | Message::Departures(..) => {}
        }
        Task::none()
    }

    /// The map was clicked without being moved.
    pub fn clicked(&mut self, x: f32, y: f32) -> Task<AppMessage> {
        let hit = self.map.hit(x, y);
        if self.directions.is_some() {
            let position = self.position_at(x, y);
            return self.click_for_directions(hit, position);
        }
        match hit {
            Some(Hit::Pin(index)) => match self.finder.pins.get(index).cloned() {
                Some(PinTarget::Result(index)) => self.choose(index),
                Some(PinTarget::Place(place)) => self.open_saved(*place),
                None => Task::none(),
            },
            Some(Hit::Place(place)) => {
                self.leave_list();
                let is_area = place.is_area;
                self.open(from_map(&place), Some(Origin::Map { is_area }), false)
            }
            Some(Hit::Route(_)) | None => {
                // A click beside an open list closes it, but a card stays.
                if self.finder.is_open && self.finder.card.is_none() {
                    self.finder.is_open = false;
                    if !matches!(self.finder.list, List::Results(_)) {
                        self.finder.reset();
                    }
                }
                Task::none()
            }
        }
    }

    pub fn drop_pin(&mut self, position: LonLat) -> Task<AppMessage> {
        if self.directions.is_some() {
            return self.stop_at(position);
        }
        self.leave_list();
        let place = Place::at(position, tr!("dropped-pin"), tr!("dropped-pin"));
        self.open(place, Some(Origin::Position), false)
    }

    /// Forgets the search, as the next place has nothing to do with it.
    fn leave_list(&mut self) {
        self.finder.reset();
    }

    fn suggest(&mut self) {
        self.finder.list = List::Suggestions(self.suggestions(&self.finder.query));
        self.finder.highlighted = None;
        self.finder.card = None;
    }

    /// What is known without asking a service.
    pub fn suggestions(&self, query: &str) -> Vec<Suggestion> {
        let query = query.trim();
        let mut items: Vec<Suggestion> = Vec::new();
        let mut add = |source, place: Place| {
            let known = items.iter().any(|item| {
                item.place.name == place.name
                    && item.place.position.distance_to(place.position) < 500.0
            });
            if !known {
                items.push(Suggestion { source, place });
            }
        };
        let recent = self.library.recent().into_iter();
        if query.is_empty() {
            for place in recent.take(RECENT_SHOWN) {
                add(Origin::Recent, place);
            }
            return items;
        }
        if let Some(position) = parse_position(query, self.camera.centre.to_lon_lat()) {
            let place = Place::at(position, position.to_degrees_text(), tr!("coordinates"));
            add(Origin::Position, place);
        }
        let wanted = query.to_lowercase();
        let matching = recent.filter(|place| place.name.to_lowercase().contains(&wanted));
        for place in matching.take(3) {
            add(Origin::Recent, place);
        }
        for place in self.map.find(query, 5) {
            let is_area = place.is_area;
            add(Origin::Map { is_area }, from_map(&place));
        }
        items
    }

    fn submit(&mut self) -> Task<AppMessage> {
        if let Some(row) = self.finder.highlighted {
            return self.choose(row);
        }
        if let List::Suggestions(items) = &self.finder.list
            && items.first().is_some_and(Suggestion::is_exact)
        {
            return self.choose(0);
        }
        self.search()
    }

    fn search(&mut self) -> Task<AppMessage> {
        let query = self.finder.query.trim().to_owned();
        if query.is_empty() {
            return Task::none();
        }
        self.finder.search += 1;
        let search = self.finder.search;
        self.finder.list = List::Searching;
        self.finder.highlighted = None;
        self.look_up(query, move |result| Message::Found(search, result).into())
    }

    /// Asks the search service.
    pub fn look_up(
        &self,
        query: String,
        done: impl Fn(Result<Vec<Place>, String>) -> AppMessage + Send + 'static,
    ) -> Task<AppMessage> {
        let services = Arc::clone(&self.finder.services);
        let areas = self.offline.store.clone();
        let (near, zoom) = (self.camera.centre.to_lon_lat(), self.camera.zoom);
        Task::perform(
            async move {
                let result = services.photon.search(&query, near, zoom).await;
                // Without the service, downloaded areas can still be searched.
                let local = match (&result, areas) {
                    (Err(_), Some(areas)) => offline::search(&areas, &query, near),
                    _ => Vec::new(),
                };
                (result, local)
            },
            move |(result, local)| {
                done(result.or_else(|error| {
                    tracing::warn!(%error, "search failed");
                    if local.is_empty() {
                        Err(explain(&error))
                    } else {
                        Ok(local)
                    }
                }))
            },
        )
    }

    /// Looks up the address of a bare position.
    pub fn name_position(
        &self,
        place: Place,
        done: impl Fn(Place) -> AppMessage + Send + 'static,
    ) -> Task<AppMessage> {
        let services = Arc::clone(&self.finder.services);
        Task::perform(async move { services.describe(place).await }, done)
    }

    fn found(&mut self, result: Result<Vec<Place>, String>) -> Task<AppMessage> {
        let places = match result {
            Ok(places) if places.is_empty() => {
                self.finder.list = List::Problem(tr!("no-places").to_owned());
                return Task::none();
            }
            Ok(places) => places,
            Err(problem) => {
                self.finder.list = List::Problem(problem);
                return Task::none();
            }
        };
        let is_single = places.len() == 1;
        let here = self.camera.centre.to_lon_lat();
        let (area, best) = area_of(&places, &self.finder.query, here);
        self.finder.list = List::Results(places);
        self.finder.highlighted = Some(best);
        if is_single {
            return self.choose(0);
        }
        self.show(area, 15.0);
        self.update_pins();
        Task::none()
    }

    fn choose(&mut self, index: usize) -> Task<AppMessage> {
        match &self.finder.list {
            List::Suggestions(items) => match items.get(index).cloned() {
                Some(Suggestion { source, place }) => {
                    self.finder.list = List::Empty;
                    self.finder.query = place.name.clone();
                    let unresolved = (source != Origin::Recent).then_some(source);
                    self.open(place, unresolved, true)
                }
                None => self.search(),
            },
            List::Results(places) => match places.get(index).cloned() {
                Some(place) => {
                    self.finder.highlighted = Some(index);
                    self.open(place, None, true)
                }
                None => Task::none(),
            },
            _ => Task::none(),
        }
    }

    /// Opens the card of a saved place, over the list it is in.
    pub fn open_saved(&mut self, place: Place) -> Task<AppMessage> {
        if self.library.shown.is_none() {
            self.leave_list();
        }
        self.finder.query = place.name.clone();
        self.open(place, None, true)
    }

    /// Opens a card. Places that did not come from the search service are looked up first.
    fn open(&mut self, place: Place, unresolved: Option<Origin>, fly: bool) -> Task<AppMessage> {
        self.popover = None;
        self.finder.opened += 1;
        let opened = self.finder.opened;
        self.finder.is_open = false;
        self.finder.card = Some(Card::new(place.clone()));
        self.card_opened();
        self.update_pins();
        if fly {
            let area = place.extent.unwrap_or([place.position; 2]);
            self.show(area, 16.0);
        } else {
            self.uncover(place.position);
        }

        let Some(source) = unresolved else {
            self.remember(&place);
            return self.load_details(&place);
        };
        let services = Arc::clone(&self.finder.services);
        let zoom = self.camera.zoom;
        Task::perform(
            async move {
                match source {
                    Origin::Map { is_area } => services.resolve(place, is_area, zoom).await,
                    Origin::Recent | Origin::Position => services.describe(place).await,
                }
            },
            move |place| Message::Resolved(opened, Box::new(place)).into(),
        )
    }

    fn load_details(&mut self, place: &Place) -> Task<AppMessage> {
        let opened = self.finder.opened;
        let Some(card) = &mut self.finder.card else {
            return Task::none();
        };
        let mut tasks = Vec::new();
        if is_stop(&place.kind) {
            card.departures = Lookup::Pending;
            let services = Arc::clone(&self.finder.services);
            let position = place.position;
            tasks.push(Task::perform(
                async move {
                    let now = jiff::Timestamp::now();
                    let departures = services.motis.departures(position, now, DEPARTURES);
                    departures.await.map_err(|error| error.to_string())
                },
                move |result| Message::Departures(opened, result).into(),
            ));
        }
        if let Some(id) = place.osm {
            let services = Arc::clone(&self.finder.services);
            let position = place.position;
            tasks.push(Task::perform(
                async move {
                    let facts = services.overpass.facts(id).await;
                    let facts = facts.map_err(|error| error.to_string())?;
                    let hours = facts.hours.clone();
                    let hours = tokio::task::spawn_blocking(move || {
                        hours.and_then(|hours| Hours::now(&hours, position))
                    });
                    Ok((facts, hours.await.ok().flatten()))
                },
                move |result| Message::Facts(opened, result).into(),
            ));
        } else {
            card.facts = Lookup::Missing;
        }
        // Addresses and streets have no article, and others of that name would be misleading.
        let plain = [
            "Address",
            "Street",
            "Path",
            tr!("dropped-pin"),
            tr!("coordinates"),
        ];
        if plain.contains(&&*place.kind) {
            card.article = Lookup::Missing;
        } else {
            let services = Arc::clone(&self.finder.services);
            let place = place.clone();
            tasks.push(Task::perform(
                async move { found_or_none(services.wikipedia.about(&place).await) },
                move |article| Message::Article(opened, article).into(),
            ));
        }
        Task::batch(tasks)
    }

    /// Uses the link from OpenStreetMap when no article has the name of the place.
    fn ask_wikidata(&mut self) -> Task<AppMessage> {
        let opened = self.finder.opened;
        let Some(card) = &mut self.finder.card else {
            return Task::none();
        };
        let id = match (&card.article, &card.facts) {
            (Lookup::Missing, Lookup::Done(facts)) if !card.asked_wikidata => {
                facts.wikidata.clone()
            }
            _ => None,
        };
        let Some(id) = id else {
            return Task::none();
        };
        card.asked_wikidata = true;
        let services = Arc::clone(&self.finder.services);
        Task::perform(
            async move { found_or_none(services.wikipedia.by_wikidata(&id).await) },
            move |article| Message::Article(opened, article).into(),
        )
    }

    pub fn remember(&self, place: &Place) {
        if !self.settings.keep_recent {
            return;
        }
        self.library.add_recent(place);
    }

    pub fn update_pins(&mut self) {
        self.finder.pins.clear();
        if let Some(directions) = &self.directions {
            self.map.set_pins(directions.pins());
            return;
        }
        let card = self.finder.card.as_ref().map(|card| &card.place);
        let saved_tint = |place: &Place| {
            let saved = self.library.saved_for(place)?;
            Some(crate::library_view::pin_color(self.library.tint_of(saved)))
        };
        let pin = |place: &Place, selected: bool| Pin {
            position: place.position.to_world(),
            label: selected.then(|| place.name.as_str().into()),
            selected,
            tint: saved_tint(place),
        };
        let mut pins = Vec::new();
        let mut targets = Vec::new();
        // Saved places come first, so that they are drawn below the others.
        let results: &[Place] = match &self.finder.list {
            List::Results(places) => places,
            _ => &[],
        };
        for saved in &self.library.saved {
            let place = &saved.place;
            let elsewhere = card.is_some_and(|card| saved.is(card))
                || results.iter().any(|result| saved.is(result));
            if !elsewhere {
                pins.push(pin(place, false));
                targets.push(PinTarget::Place(Box::new(place.clone())));
            }
        }
        for (index, place) in results.iter().enumerate() {
            pins.push(pin(place, card == Some(place)));
            targets.push(PinTarget::Result(index));
        }
        if let Some(place) = card
            && !pins.iter().any(|pin| pin.selected)
        {
            pins.push(pin(place, true));
            targets.push(PinTarget::Place(Box::new(place.clone())));
        }
        self.finder.pins = targets;
        self.map.set_pins(pins);
    }

    /// The middle of the part of the map that the panel leaves free, and its size.
    fn free_area(&self) -> (glam::DVec2, f64, f64) {
        let view = self.viewport;
        let left = if view.width > WIDE { PANEL } else { 0.0 };
        let width = view.width - left;
        (
            (left + width / 2.0, view.height / 2.0).into(),
            width,
            view.height,
        )
    }

    pub fn show(&mut self, [a, b]: [LonLat; 2], closest: f64) {
        self.show_area(a.to_world(), b.to_world(), closest);
    }

    /// Flies to an area between two opposite corners.
    pub fn show_area(&mut self, a: World, b: World, closest: f64) {
        let (at, width, height) = self.free_area();
        let zoom = Camera::zoom_to_fit(a, b, width * 0.72, height * 0.72).min(closest);
        let middle = World::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
        let centre = self.camera.centre_for(middle, zoom, at, self.viewport);
        self.motion
            .fly_to(&self.camera, centre, zoom, self.viewport);
    }

    /// Moves the map if the panel hides `position`.
    fn uncover(&mut self, position: LonLat) {
        let (at, ..) = self.free_area();
        let world = position.to_world();
        let turns = (self.camera.centre.x - world.x).round();
        let world = World::new(world.x + turns, world.y);
        let zoom = self.camera.zoom;
        let Some(now) = self.camera.world_to_screen(world, self.viewport) else {
            // It is on the far side of the globe.
            self.motion.fly_to(&self.camera, world, zoom, self.viewport);
            return;
        };
        if self.viewport.width > WIDE && now.x < PANEL + 30.0 {
            let target = glam::DVec2::new(at.x.min(PANEL + 160.0), now.y);
            let centre = self.camera.centre_for(world, zoom, target, self.viewport);
            self.motion
                .fly_to(&self.camera, centre, zoom, self.viewport);
        }
    }
}

fn found_or_none(result: Result<Option<Article>, Error>) -> Option<Article> {
    result.unwrap_or_else(|error| {
        if !matches!(error, Error::Disabled) {
            tracing::warn!(%error, "could not look up an article");
        }
        None
    })
}

pub fn from_map(place: &MapPlace) -> Place {
    // Names on the map may be broken into lines.
    let name = place.name.split_whitespace().collect::<Vec<_>>().join(" ");
    Place::at(place.position.to_lon_lat(), name, place.kind)
}

/// The area where most results are, and the best of the results there.
///
/// Results count as together when they are less than 40 km apart. When groups are equally
/// large, the one nearest to `here` wins, so that the map stays where it was if it can.
/// When the best result is exactly what was asked for, only its namesakes matter.
fn area_of(places: &[Place], query: &str, here: LonLat) -> ([LonLat; 2], usize) {
    const TOGETHER: f64 = 40_000.0;
    let Some(first) = places.first() else {
        return ([LonLat::new(0.0, 0.0); 2], 0);
    };
    let query = query.trim().to_lowercase();
    let is_exact = |place: &Place| place.name.to_lowercase() == query;
    let only_exact = is_exact(first);
    let counted: Vec<(usize, LonLat)> = places
        .iter()
        .enumerate()
        .filter(|(_, place)| !only_exact || is_exact(place))
        .map(|(index, place)| (index, place.position))
        .collect();
    let near = |centre: LonLat| {
        counted
            .iter()
            .filter(move |(_, position)| position.distance_to(centre) < TOGETHER)
    };
    // Results come best first, so the first of equally good groups is the best ranked.
    let (_, centre) = counted
        .iter()
        .copied()
        .min_by(|(_, a), (_, b)| {
            let (size_a, size_b) = (near(*a).count(), near(*b).count());
            size_b
                .cmp(&size_a)
                .then(a.distance_to(here).total_cmp(&b.distance_to(here)))
        })
        .unwrap_or((0, first.position));
    let best = near(centre).map(|(index, _)| *index).min().unwrap_or(0);
    let area = near(centre).fold([centre; 2], |[a, b], (_, position)| {
        [
            LonLat::new(a.lon.min(position.lon), a.lat.min(position.lat)),
            LonLat::new(b.lon.max(position.lon), b.lat.max(position.lat)),
        ]
    });
    (area, best)
}

impl From<Message> for AppMessage {
    fn from(message: Message) -> Self {
        Self::Find(message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(lon: f64, lat: f64) -> Place {
        let mut place = Place::at(LonLat::new(lon, lat), "Place", "Test");
        place.address.street = "Street".into();
        place.address.city = "City".into();
        place
    }

    #[test]
    fn distant_results_do_not_widen_the_view() {
        let here = LonLat::new(13.4, 52.5);
        let places = [at(13.4, 52.5), at(13.5, 52.4), at(-91.5, 34.5)];
        let (area, best) = area_of(&places, "pla", here);
        assert_eq!(area, [LonLat::new(13.4, 52.4), LonLat::new(13.5, 52.5)]);
        assert_eq!(best, 0);

        let mut places = places;
        places[1].name = "Other place".into();
        assert_eq!(
            area_of(&places, " place", here),
            ([places[0].position; 2], 0)
        );
    }

    #[test]
    fn the_view_goes_where_most_results_are() {
        // The best result is far away, but most of the others are together.
        let places = [
            at(14.43, 50.09),
            at(13.40, 52.52),
            at(13.38, 52.51),
            at(13.30, 52.45),
        ];
        let (area, best) = area_of(&places, "museum", LonLat::new(0.0, 0.0));
        assert_eq!(area, [LonLat::new(13.30, 52.45), LonLat::new(13.40, 52.52)]);
        assert_eq!(best, 1);
    }

    #[test]
    fn equal_groups_favour_the_one_in_view() {
        let places = [at(-97.5, 33.7), at(2.35, 48.86)];
        let ([a, b], best) = area_of(&places, "Place", LonLat::new(13.4, 52.5));
        assert_eq!((a, b, best), (places[1].position, places[1].position, 1));
        let (_, best) = area_of(&places, "Place", LonLat::new(-95.0, 35.0));
        assert_eq!(best, 0);
    }

    #[test]
    fn far_away_streets_are_not_claimed() {
        let here = LonLat::new(13.4, 52.5);
        assert_eq!(address_near(here, &[at(13.4005, 52.5)]).street, "Street");
        let far = address_near(here, &[at(13.41, 52.5)]);
        assert_eq!((&*far.street, &*far.city), ("", "City"));
        assert!(address_near(here, &[]).is_empty());
    }
}
