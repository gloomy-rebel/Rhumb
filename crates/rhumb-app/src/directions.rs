//! Planning a way from one place to another.

use crate::app::{App, Message as AppMessage};
use crate::export::Export;
use crate::finder::{FIELD, List, Suggestion};
use iced::Task;
use iced::widget::operation;
use jiff::civil::{DateTime, DateTimeRound};
use jiff::tz::TimeZone;
use jiff::{RoundMode, Timestamp, ToSpan, Unit};
use rhumb_geo::{LonLat, World, project_path};
use rhumb_render::{Hit, Look, Pin, RouteLine};
use rhumb_services::{
    Avoid, Error, Journey, JourneyRequest, Journeys, Place, Route, RouteRequest, Travel,
    time_zone_at,
};
use std::sync::Arc;
use std::time::Duration;

/// More stops than this would not fit into a request to every server.
pub const MAX_STOPS: usize = 10;
/// How long to wait for another change before asking for a route.
const PAUSE: Duration = Duration::from_millis(250);
/// The colour of lines that have none of their own.
const PLAIN_LINE: [u8; 3] = [0x5c, 0x63, 0x73];

#[derive(Debug, Clone)]
pub enum Message {
    /// Plans a way to the place that is open, if there is one.
    Open,
    Close,
    /// Leaves the field, or the directions if none is in use.
    Back,
    Edit(usize),
    Typed(String),
    Submit,
    Highlight(i32),
    Choose(usize),
    Found(u64, Result<Vec<Place>, String>),
    /// The address of a stop that was chosen on the map.
    Named(Box<Place>),
    AddStop,
    RemoveStop(usize),
    Reverse,
    Travel(Travel),
    ToggleOptions,
    Avoid(Avoid),
    Calculate(u64),
    Calculated(u64, Result<Vec<Route>, String>),
    /// Chooses a route, or a journey by public transport.
    ChooseRoute(usize),
    ChooseStep(usize),
    /// When to travel by public transport.
    Timing(Timing),
    /// Moves the time to travel by this many minutes.
    ShiftTime(i64),
    /// Asks for later journeys, or earlier ones.
    Page {
        later: bool,
    },
    Journeys(u64, Result<Journeys, String>),
    ChooseLeg(usize),
    /// Saves the chosen route or journey.
    Export(Export),
    /// Time to capture the window for a picture of the route with this name.
    Capture(String),
    /// The window, captured for a picture of the route with this name.
    Shot(String, iced::window::Screenshot),
    /// The name of the saved file, nothing when no file was chosen, or what went wrong.
    Exported(Result<Option<String>, String>),
}

/// When to travel by public transport, on the clocks at the start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Timing {
    Now,
    Leave(DateTime),
    Arrive(DateTime),
}

impl Timing {
    /// The moment to plan for, and whether it is the arrival.
    fn moment(self, zone: &TimeZone, now: Timestamp) -> (Timestamp, bool) {
        let at = |time| zone.to_timestamp(time).unwrap_or(now);
        match self {
            Self::Now => (now, false),
            Self::Leave(time) => (at(time), false),
            Self::Arrive(time) => (at(time), true),
        }
    }

    pub fn time(self) -> Option<DateTime> {
        match self {
            Self::Now => None,
            Self::Leave(time) | Self::Arrive(time) => Some(time),
        }
    }

    /// The same kind of timing at another time.
    fn at(self, time: DateTime) -> Self {
        match self {
            Self::Now => Self::Now,
            Self::Leave(_) => Self::Leave(time),
            Self::Arrive(_) => Self::Arrive(time),
        }
    }

    fn shifted(self, minutes: i64) -> Self {
        let shift = |time: DateTime| time.saturating_add(minutes.minutes());
        match self {
            Self::Now => Self::Now,
            Self::Leave(time) => Self::Leave(shift(time)),
            Self::Arrive(time) => Self::Arrive(shift(time)),
        }
    }

    /// The next quarter of an hour, to start from when a time is chosen.
    pub fn soon(zone: &TimeZone, now: Timestamp) -> DateTime {
        let time = zone.to_datetime(now);
        let quarter = DateTimeRound::new()
            .smallest(Unit::Minute)
            .increment(15)
            .mode(RoundMode::Ceil);
        time.round(quarter).unwrap_or(time)
    }
}

/// The way that is being planned.
pub struct Directions {
    /// Start, places on the way, and destination. Those not chosen yet are empty.
    pub stops: Vec<Option<Place>>,
    pub editing: Option<Editing>,
    pub shows_options: bool,
    pub timing: Timing,
    /// The time zone at the start, in which times to travel are chosen.
    pub zone: TimeZone,
    pub trip: Trip,
    /// What happened to the last export.
    pub notice: Option<String>,
    /// Answers to earlier questions are ignored.
    request: u64,
    search: u64,
}

/// The stop that is being typed.
pub struct Editing {
    pub stop: usize,
    pub text: String,
    pub list: List,
    pub highlighted: Option<usize>,
}

pub enum Trip {
    /// Some stops are missing.
    Incomplete,
    Pending,
    Failed(String),
    Ready {
        routes: Vec<Planned>,
        chosen: usize,
        step: Option<usize>,
    },
    Transit {
        journeys: Vec<PlannedJourney>,
        chosen: usize,
        leg: Option<usize>,
        earlier: Option<String>,
        later: Option<String>,
    },
}

/// A journey and the paths of its legs on the map.
pub struct PlannedJourney {
    pub journey: Journey,
    paths: Vec<Arc<[World]>>,
}

/// A route and its path on the map.
pub struct Planned {
    pub route: Route,
    path: Arc<[World]>,
}

impl Directions {
    fn to(destination: Option<Place>) -> Self {
        Self {
            stops: vec![None, destination],
            editing: None,
            shows_options: false,
            timing: Timing::Now,
            zone: TimeZone::system(),
            trip: Trip::Incomplete,
            notice: None,
            request: 0,
            search: 0,
        }
    }

    /// Whether the up and down keys belong to the list of suggestions.
    pub fn has_rows(&self) -> bool {
        self.editing
            .as_ref()
            .is_some_and(|editing| editing.list.rows(&editing.text) > 0)
    }

    fn positions(&self) -> Option<Vec<LonLat>> {
        self.stops
            .iter()
            .map(|stop| stop.as_ref().map(|place| place.position))
            .collect()
    }

    fn first_empty(&self) -> Option<usize> {
        self.stops.iter().position(Option::is_none)
    }

    /// The stop that a place chosen on the map belongs to.
    fn next_stop(&mut self, can_add: bool) -> Option<usize> {
        let editing = self.editing.as_ref().map(|editing| editing.stop);
        if let Some(stop) = editing.or_else(|| self.first_empty()) {
            return Some(stop);
        }
        if !can_add {
            return None;
        }
        // All stops are known, so this is one more on the way.
        self.add_stop()
    }

    /// Makes room for a place before the destination.
    fn add_stop(&mut self) -> Option<usize> {
        if self.stops.len() >= MAX_STOPS {
            return None;
        }
        let stop = self.stops.len() - 1;
        self.stops.insert(stop, None);
        Some(stop)
    }

    pub fn pins(&self) -> Vec<Pin> {
        let last = self.stops.len() - 1;
        let pin = |(index, stop): (usize, &Option<Place>)| {
            let place = stop.as_ref()?;
            let selected = index == last;
            Some(Pin {
                position: place.position.to_world(),
                label: selected.then(|| place.name.as_str().into()),
                selected,
                tint: None,
            })
        };
        self.stops.iter().enumerate().filter_map(pin).collect()
    }

    fn lines(&self) -> Vec<RouteLine> {
        match &self.trip {
            Trip::Ready { routes, chosen, .. } => {
                let line = |(index, planned): (usize, &Planned)| RouteLine {
                    path: Arc::clone(&planned.path),
                    look: if index == *chosen {
                        Look::Chosen
                    } else {
                        Look::Other
                    },
                };
                routes.iter().enumerate().map(line).collect()
            }
            Trip::Transit {
                journeys, chosen, ..
            } => {
                let planned = &journeys[*chosen];
                let legs = planned.journey.legs.iter().zip(&planned.paths);
                legs.map(|(leg, path)| RouteLine {
                    path: Arc::clone(path),
                    look: match &leg.ride {
                        Some(ride) => Look::Ride(ride.line.color.unwrap_or(PLAIN_LINE)),
                        None => Look::Walk,
                    },
                })
                .collect()
            }
            _ => Vec::new(),
        }
    }

    /// The paths of the chosen route or journey.
    fn chosen_paths(&self) -> Vec<&[World]> {
        match &self.trip {
            Trip::Ready { routes, chosen, .. } => vec![&*routes[*chosen].path],
            Trip::Transit {
                journeys, chosen, ..
            } => journeys[*chosen].paths.iter().map(|path| &**path).collect(),
            _ => Vec::new(),
        }
    }
}

/// Whether there is nowhere to go, so that no service needs to be asked.
fn same_places(stops: &[LonLat]) -> bool {
    stops
        .windows(2)
        .all(|pair| pair[0].distance_to(pair[1]) < 1.0)
}

/// The corners of the area that holds all points.
fn bounds<'a>(paths: impl IntoIterator<Item = &'a [World]>) -> Option<(World, World)> {
    let mut points = paths.into_iter().flatten();
    let first = *points.next()?;
    Some(points.fold((first, first), |(low, high), point| {
        (
            World::new(low.x.min(point.x), low.y.min(point.y)),
            World::new(high.x.max(point.x), high.y.max(point.y)),
        )
    }))
}

fn explain_transit(error: &Error) -> &'static str {
    match error {
        Error::Disabled => "Public transport is turned off in the settings.",
        Error::Busy => "The public transport service is busy. Try again in a moment.",
        Error::Network(_) => "The public transport service can't be reached.",
        Error::NoRoute | Error::TooFar | Error::NoRoad => {
            "No connection was found for this time. Try another time."
        }
        Error::Address(_) | Error::Unexpected(_) | Error::Refused(_) => {
            "The public transport service sent an answer Rhumb can't read."
        }
    }
}

fn explain(error: &Error) -> &'static str {
    match error {
        Error::Disabled => "Directions are turned off in the settings.",
        Error::Busy => "The route service is busy. Try again in a moment.",
        Error::Network(_) => "The route service can't be reached.",
        Error::TooFar => "These places are too far apart for this way of travelling.",
        Error::NoRoad => "There is no road or path near one of these places.",
        Error::NoRoute => "No route connects these places.",
        Error::Address(_) | Error::Unexpected(_) | Error::Refused(_) => {
            "The route service sent an answer Rhumb can't read."
        }
    }
}

impl App {
    pub fn direct(&mut self, message: Message) -> Task<AppMessage> {
        if let Message::Open = message {
            return self.open_directions();
        }
        let Some(directions) = &mut self.directions else {
            return Task::none();
        };
        match message {
            Message::Open => {}
            Message::Close => self.close_directions(),
            Message::Back => {
                let has_stops = directions.stops.iter().any(Option::is_some);
                if directions.editing.take().is_none() || !has_stops {
                    self.close_directions();
                }
            }
            Message::Edit(stop) => return self.edit_stop(stop),
            Message::Typed(text) => {
                directions.search += 1;
                let list = List::Suggestions(self.suggestions(&text));
                self.set_editing(|editing| {
                    editing.text = text;
                    editing.list = list;
                    editing.highlighted = None;
                });
            }
            Message::Submit => return self.submit_stop(),
            Message::Highlight(step) => {
                if let Some(editing) = &mut directions.editing {
                    let rows = editing.list.rows(&editing.text);
                    editing.highlighted = List::next_row(editing.highlighted, step, rows);
                }
            }
            Message::Choose(row) => return self.choose_stop(row),
            Message::Found(search, result) if search == directions.search => {
                self.set_editing(|editing| {
                    editing.highlighted = None;
                    editing.list = match result {
                        Ok(places) if places.is_empty() => {
                            List::Problem("No places found.".to_owned())
                        }
                        Ok(places) => {
                            editing.highlighted = Some(0);
                            List::Results(places)
                        }
                        Err(problem) => List::Problem(problem),
                    };
                });
            }
            Message::Named(named) => {
                for stop in directions.stops.iter_mut().flatten() {
                    if stop.position == named.position {
                        stop.clone_from(&named);
                    }
                }
                self.update_pins();
            }
            Message::AddStop => {
                if let Some(stop) = directions.add_stop() {
                    self.route_changed();
                    return self.edit_stop(stop);
                }
            }
            Message::RemoveStop(stop) => {
                if directions.stops.len() > 2 && stop < directions.stops.len() {
                    directions.stops.remove(stop);
                    directions.editing = None;
                    return self.calculate_soon();
                }
            }
            Message::Reverse => {
                directions.stops.reverse();
                directions.editing = None;
                return self.calculate_soon();
            }
            Message::Travel(travel) => {
                self.settings.directions.travel = travel;
                self.save();
                return self.calculate_soon();
            }
            Message::ToggleOptions => directions.shows_options = !directions.shows_options,
            Message::Avoid(avoid) => {
                self.settings.directions.avoid = avoid;
                self.save();
                return self.calculate_soon();
            }
            Message::Calculate(request) if request == directions.request => {
                return self.calculate();
            }
            Message::Calculated(request, result) if request == directions.request => {
                self.calculated(result);
            }
            Message::ChooseRoute(route) => self.choose_route(route),
            Message::ChooseStep(step) => self.choose_step(step),
            Message::Timing(timing) => {
                directions.timing = timing;
                return self.calculate_soon();
            }
            Message::ShiftTime(minutes) => {
                directions.timing = directions.timing.shifted(minutes);
                return self.calculate_soon();
            }
            Message::Page { later } => return self.page(later),
            Message::Journeys(request, result) if request == directions.request => {
                self.journeys_found(result);
            }
            Message::ChooseLeg(leg) => self.choose_leg(leg),
            Message::Export(export) => return self.export_route(export),
            Message::Capture(name) => return Self::capture(name),
            Message::Shot(name, shot) => return self.shot(name, shot),
            Message::Exported(result) => self.export_done(result),
            // Answers that came too late.
            Message::Found(..)
            | Message::Calculate(_)
            | Message::Calculated(..)
            | Message::Journeys(..) => {}
        }
        Task::none()
    }

    fn open_directions(&mut self) -> Task<AppMessage> {
        if self.directions.is_some() {
            return Task::none();
        }
        self.popover = None;
        let destination = self.finder.card.as_ref().map(|card| card.place.clone());
        let directions = Directions::to(destination);
        let first = directions.first_empty().unwrap_or(0);
        self.directions = Some(directions);
        self.update_pins();
        self.edit_stop(first)
    }

    pub fn close_directions(&mut self) {
        self.directions = None;
        self.map.set_routes(Vec::new());
        self.update_pins();
    }

    fn set_editing(&mut self, change: impl FnOnce(&mut Editing)) {
        let directions = self.directions.as_mut();
        if let Some(editing) = directions.and_then(|directions| directions.editing.as_mut()) {
            change(editing);
        }
    }

    fn edit_stop(&mut self, stop: usize) -> Task<AppMessage> {
        let list = List::Suggestions(self.suggestions(""));
        let Some(directions) = &mut self.directions else {
            return Task::none();
        };
        directions.search += 1;
        let place = directions.stops.get(stop).and_then(Option::as_ref);
        directions.editing = Some(Editing {
            stop,
            text: place.map(|place| place.name.clone()).unwrap_or_default(),
            list,
            highlighted: None,
        });
        Task::batch([operation::focus(FIELD), operation::select_all(FIELD)])
    }

    fn submit_stop(&mut self) -> Task<AppMessage> {
        let editing = self.directions.as_ref().and_then(|d| d.editing.as_ref());
        let Some(editing) = editing else {
            return Task::none();
        };
        if let Some(row) = editing.highlighted {
            return self.choose_stop(row);
        }
        match &editing.list {
            List::Suggestions(items) if items.first().is_some_and(Suggestion::is_exact) => {
                self.choose_stop(0)
            }
            _ => self.search_stop(),
        }
    }

    fn search_stop(&mut self) -> Task<AppMessage> {
        let Some(directions) = &mut self.directions else {
            return Task::none();
        };
        let Some(editing) = &mut directions.editing else {
            return Task::none();
        };
        let query = editing.text.trim().to_owned();
        if query.is_empty() {
            return Task::none();
        }
        editing.list = List::Searching;
        editing.highlighted = None;
        directions.search += 1;
        let search = directions.search;
        self.look_up(query, move |result| Message::Found(search, result).into())
    }

    fn choose_stop(&mut self, row: usize) -> Task<AppMessage> {
        let editing = self.directions.as_ref().and_then(|d| d.editing.as_ref());
        let Some(editing) = editing else {
            return Task::none();
        };
        let place = match &editing.list {
            List::Suggestions(items) => match items.get(row) {
                Some(item) => item.place.clone(),
                None => return self.search_stop(),
            },
            List::Results(places) => match places.get(row) {
                Some(place) => place.clone(),
                None => return Task::none(),
            },
            _ => return Task::none(),
        };
        self.set_stop(editing.stop, place)
    }

    fn set_stop(&mut self, stop: usize, place: Place) -> Task<AppMessage> {
        // Places from the map lack details that their card would need later.
        if place.osm.is_some() {
            self.remember(&place);
        }
        let Some(directions) = &mut self.directions else {
            return Task::none();
        };
        directions.editing = None;
        if let Some(slot) = directions.stops.get_mut(stop) {
            *slot = Some(place);
        }
        match directions.first_empty() {
            Some(empty) => {
                self.route_changed();
                self.edit_stop(empty)
            }
            None => self.calculate_soon(),
        }
    }

    /// The map was clicked while directions are open.
    pub fn click_for_directions(&mut self, hit: Option<Hit>, position: LonLat) -> Task<AppMessage> {
        let Some(directions) = &self.directions else {
            return Task::none();
        };
        let editing = directions.editing.as_ref().map(|editing| editing.stop);
        match (hit, editing) {
            (Some(Hit::Route(route)), None) => {
                self.choose_route(route);
                Task::none()
            }
            (Some(Hit::Place(place)), Some(stop)) => {
                self.set_stop(stop, crate::finder::from_map(&place))
            }
            (None | Some(Hit::Route(_)), Some(_)) => self.stop_at(position),
            _ => Task::none(),
        }
    }

    /// Uses a point on the map as the next stop.
    pub fn stop_at(&mut self, position: LonLat) -> Task<AppMessage> {
        // Public transport goes straight from the start to the destination.
        let can_add = self.settings.directions.travel != Travel::Transit;
        let directions = self.directions.as_mut();
        let Some(stop) = directions.and_then(|directions| directions.next_stop(can_add)) else {
            return Task::none();
        };
        let place = Place::at(position, position.to_degrees_text(), "Coordinates");
        let name = self.name_position(place.clone(), |named| {
            Message::Named(Box::new(named)).into()
        });
        Task::batch([self.set_stop(stop, place), name])
    }

    /// Forgets the routes, as they belong to other stops.
    fn route_changed(&mut self) {
        if let Some(directions) = &mut self.directions {
            directions.request += 1;
            directions.trip = Trip::Incomplete;
            let start = directions.stops.first().and_then(Option::as_ref);
            let zone = start.map(|place| time_zone_at(place.position));
            if let Some(zone) = zone.filter(|zone| *zone != directions.zone) {
                // A time that was chosen keeps its meaning: the same moment, on the new clocks.
                if let Some(time) = directions.timing.time() {
                    let moment = directions
                        .zone
                        .to_timestamp(time)
                        .unwrap_or(Timestamp::now());
                    directions.timing = directions.timing.at(zone.to_datetime(moment));
                }
                directions.zone = zone;
            }
        }
        self.map.set_routes(Vec::new());
        self.update_pins();
    }

    fn calculate_soon(&mut self) -> Task<AppMessage> {
        self.route_changed();
        let Some(directions) = &mut self.directions else {
            return Task::none();
        };
        let Some(positions) = directions.positions() else {
            return Task::none();
        };
        if same_places(&positions) {
            let problem = "The start and the destination are the same place.";
            directions.trip = Trip::Failed(problem.to_owned());
            return Task::none();
        }
        directions.trip = Trip::Pending;
        let request = directions.request;
        Task::perform(tokio::time::sleep(PAUSE), move |()| {
            Message::Calculate(request).into()
        })
    }

    fn calculate(&mut self) -> Task<AppMessage> {
        let Some(directions) = &self.directions else {
            return Task::none();
        };
        let Some(stops) = directions.positions() else {
            return Task::none();
        };
        if self.settings.directions.travel == Travel::Transit {
            return self.ask_journeys(None);
        }
        let number = directions.request;
        let request = RouteRequest {
            stops,
            travel: self.settings.directions.travel,
            avoid: self.settings.directions.avoid,
        };
        let services = Arc::clone(&self.finder.services);
        Task::perform(
            async move { services.valhalla.routes(&request).await },
            move |result| {
                let result = result.map_err(|error| {
                    tracing::warn!(%error, "could not find a route");
                    explain(&error).to_owned()
                });
                Message::Calculated(number, result).into()
            },
        )
    }

    fn calculated(&mut self, result: Result<Vec<Route>, String>) {
        let Some(directions) = &mut self.directions else {
            return;
        };
        directions.trip = match result {
            Ok(routes) => {
                let routes = routes.into_iter().map(|route| Planned {
                    path: project_path(&route.path).into(),
                    route,
                });
                Trip::Ready {
                    routes: routes.collect(),
                    chosen: 0,
                    step: None,
                }
            }
            Err(problem) => Trip::Failed(problem),
        };
        self.map.set_routes(directions.lines());
        self.show_route();
    }

    fn choose_route(&mut self, index: usize) {
        let Some(directions) = &mut self.directions else {
            return;
        };
        let (count, chosen, detail) = match &mut directions.trip {
            Trip::Ready {
                routes,
                chosen,
                step,
            } => (routes.len(), chosen, step),
            Trip::Transit {
                journeys,
                chosen,
                leg,
                ..
            } => (journeys.len(), chosen, leg),
            _ => return,
        };
        if index < count {
            *chosen = index;
            *detail = None;
            self.map.set_routes(directions.lines());
            self.show_route();
        }
    }

    /// Fits the chosen route or journey into the view.
    fn show_route(&mut self) {
        let area = self.directions.as_ref().map(|d| bounds(d.chosen_paths()));
        if let Some(Some((low, high))) = area {
            self.show_area(low, high, 17.0);
        }
    }

    /// Asks for journeys by public transport, or for a page before or after the last ones.
    fn ask_journeys(&mut self, page: Option<String>) -> Task<AppMessage> {
        let Some(directions) = &self.directions else {
            return Task::none();
        };
        let stops = directions.positions().unwrap_or_default();
        let (Some(from), Some(to)) = (stops.first(), stops.last()) else {
            return Task::none();
        };
        let (time, arrive_by) = directions.timing.moment(&directions.zone, Timestamp::now());
        let request = JourneyRequest {
            from: *from,
            to: *to,
            time,
            arrive_by,
            page,
        };
        let number = directions.request;
        let services = Arc::clone(&self.finder.services);
        Task::perform(
            async move { services.motis.journeys(&request).await },
            move |result| {
                let result = result.map_err(|error| {
                    tracing::warn!(%error, "could not find a journey");
                    explain_transit(&error).to_owned()
                });
                Message::Journeys(number, result).into()
            },
        )
    }

    fn page(&mut self, later: bool) -> Task<AppMessage> {
        let Some(Trip::Transit {
            earlier,
            later: next,
            ..
        }) = self.directions.as_ref().map(|directions| &directions.trip)
        else {
            return Task::none();
        };
        let Some(page) = (if later { next } else { earlier }).clone() else {
            return Task::none();
        };
        self.route_changed();
        if let Some(directions) = &mut self.directions {
            directions.trip = Trip::Pending;
        }
        self.ask_journeys(Some(page))
    }

    fn journeys_found(&mut self, result: Result<Journeys, String>) {
        let Some(directions) = &mut self.directions else {
            return;
        };
        directions.trip = match result {
            Ok(found) => {
                let journeys = found.journeys.into_iter().map(|journey| PlannedJourney {
                    paths: journey
                        .legs
                        .iter()
                        .map(|leg| project_path(&leg.path).into())
                        .collect(),
                    journey,
                });
                Trip::Transit {
                    journeys: journeys.collect(),
                    chosen: 0,
                    leg: None,
                    earlier: found.earlier,
                    later: found.later,
                }
            }
            Err(problem) => Trip::Failed(problem),
        };
        self.map.set_routes(directions.lines());
        self.show_route();
    }

    fn choose_leg(&mut self, index: usize) {
        let directions = self.directions.as_mut();
        let Some(Trip::Transit {
            journeys,
            chosen,
            leg,
            ..
        }) = directions.map(|directions| &mut directions.trip)
        else {
            return;
        };
        let path = journeys[*chosen].paths.get(index).map(Arc::clone);
        if let Some((low, high)) = path.as_deref().and_then(|path| bounds([path])) {
            *leg = Some(index);
            self.show_area(low, high, 17.0);
        }
    }

    fn choose_step(&mut self, index: usize) {
        let directions = self.directions.as_mut();
        let Some(Trip::Ready {
            routes,
            chosen,
            step,
        }) = directions.map(|directions| &mut directions.trip)
        else {
            return;
        };
        let planned = &routes[*chosen];
        let at = planned.route.steps.get(index).map(|step| step.at);
        if let Some(point) = at.and_then(|at| planned.path.get(at)).copied() {
            *step = Some(index);
            self.show_area(point, point, 17.0);
        }
    }
}

impl From<Message> for AppMessage {
    fn from(message: Message) -> Self {
        Self::Direct(message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(name: &str) -> Place {
        Place::at(LonLat::new(13.0, 52.0), name, "Test")
    }

    #[test]
    fn places_from_the_map_fill_the_gaps_first() {
        let mut directions = Directions::to(Some(place("End")));
        assert_eq!(directions.next_stop(true), Some(0));
        assert!(directions.positions().is_none());
        directions.stops[0] = Some(place("Start"));
        assert_eq!(directions.positions().unwrap().len(), 2);

        assert_eq!(directions.next_stop(false), None);
        assert_eq!(directions.next_stop(true), Some(1));
        assert_eq!(directions.stops.len(), 3);
        assert_eq!(directions.stops[2].as_ref().unwrap().name, "End");
    }

    #[test]
    fn times_are_chosen_in_quarter_hours() {
        let zone = TimeZone::get("Europe/Berlin").unwrap();
        let now: Timestamp = "2026-12-20T17:02:10Z".parse().unwrap();
        let soon = Timing::soon(&zone, now);
        assert_eq!(soon.to_string(), "2026-12-20T18:15:00");
        let leave = Timing::Leave(soon).shifted(-30);
        assert_eq!(leave, Timing::Leave("2026-12-20T17:45".parse().unwrap()));
        // The time is meant in Berlin, which is an hour ahead of UTC in winter.
        let (moment, arrive_by) = leave.moment(&zone, now);
        assert_eq!(
            (moment.to_string().as_str(), arrive_by),
            ("2026-12-20T16:45:00Z", false)
        );
        let (_, arrive_by) = Timing::Arrive(soon).moment(&zone, now);
        assert!(arrive_by);
        assert_eq!(Timing::Now.moment(&zone, now), (now, false));
    }

    #[test]
    fn a_way_needs_somewhere_to_go() {
        let here = LonLat::new(13.3777, 52.5163);
        let there = LonLat::new(13.3694, 52.5251);
        assert!(same_places(&[here, here]));
        assert!(!same_places(&[here, there]));
        assert!(!same_places(&[here, there, here]));
    }

    #[test]
    fn the_number_of_stops_is_limited() {
        let mut directions = Directions::to(None);
        while directions.add_stop().is_some() {}
        assert_eq!(directions.stops.len(), MAX_STOPS);
    }

    #[test]
    fn only_the_destination_stands_out() {
        let mut directions = Directions::to(Some(place("End")));
        directions.stops[0] = Some(place("Start"));
        let pins = directions.pins();
        assert_eq!([pins[0].selected, pins[1].selected], [false, true]);
        assert_eq!(pins[1].label.as_deref(), Some("End"));
    }
}
