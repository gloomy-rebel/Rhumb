//! Favourites and collections, and the files they are shared in.

use crate::app::{App, Message as AppMessage};
use crate::finder;
use iced::Task;
use iced::widget::operation;
use rhumb_geo::LonLat;
use rhumb_services::Place;
use rhumb_store::{Collection, Format, Imported, Library, Saved, Tint};
use std::cell::Cell;
use uuid::Uuid;

/// The field for the note on a saved place.
pub const NOTE: &str = "note";
/// The field for the name of a collection.
pub const NAME: &str = "collection-name";
/// Largest file that is read, in bytes.
const MAX_FILE: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone)]
pub enum Message {
    /// Saves or forgets the open place as a favourite.
    ToggleFavourite,
    /// Shows or hides the collections the open place can go into.
    ToggleChooser,
    /// Puts the open place into a collection, or takes it out.
    ToggleIn(Uuid),
    /// Makes a collection with the open place in it.
    NewWithPlace,
    NoteTyped(String),
    Show(Shelf),
    /// Opens the card of a saved place.
    Open(Box<Place>),
    CreateCollection,
    StartRename,
    Renamed(String),
    FinishRename,
    SetTint(Tint),
    /// Takes a place out of what is shown.
    Remove(Uuid),
    AskDelete,
    CancelDelete,
    Delete,
    Export(Format),
    Exported(Result<Option<String>, String>),
    Import,
    Imported(Result<Option<(String, Imported)>, String>),
    DismissNotice,
    Back,
    Close,
}

/// A list of saved places.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shelf {
    Favourites,
    Collection(Uuid),
}

/// The user's saved places as they are shown.
pub struct Shelves {
    store: Library,
    /// Every saved place, favourites first.
    pub saved: Vec<Saved>,
    pub collections: Vec<Collection>,
    pub shown: Option<Shown>,
    /// Whether the card lists the collections its place can go into.
    pub choosing: bool,
    /// The note of the open place, as it is typed.
    pub note: String,
    pub notice: Option<Notice>,
    /// Set when the library could not be read or changed, until the user is told.
    pub failed: Cell<bool>,
}

/// The favourites or a collection, opened in the panel.
pub struct Shown {
    pub shelf: Shelf,
    pub places: Vec<Saved>,
    /// The new name while it is typed.
    pub renaming: Option<String>,
    /// Whether deleting the collection waits to be confirmed.
    pub deleting: bool,
}

/// What happened to a file.
pub struct Notice {
    pub text: String,
    pub is_problem: bool,
}

impl Notice {
    fn done(text: String) -> Option<Self> {
        Some(Self {
            text,
            is_problem: false,
        })
    }

    fn problem(text: String) -> Option<Self> {
        Some(Self {
            text,
            is_problem: true,
        })
    }
}

/// Logs a failure of the library, which should not stop the app, and sets `failed`.
fn logged<T: Default>(
    failed: &Cell<bool>,
    result: Result<T, rhumb_store::Error>,
    doing: &str,
) -> T {
    result.unwrap_or_else(|error| {
        tracing::error!(%error, "could not {doing}");
        failed.set(true);
        T::default()
    })
}

impl Shelves {
    pub fn new(store: Library) -> Self {
        let mut shelves = Self {
            store,
            saved: Vec::new(),
            collections: Vec::new(),
            shown: None,
            choosing: false,
            note: String::new(),
            notice: None,
            failed: Cell::new(false),
        };
        shelves.refresh();
        shelves
    }

    pub fn recent(&self) -> Vec<Place> {
        logged(&self.failed, self.store.recent(), "read the recent places")
    }

    pub fn add_recent(&self, place: &Place) {
        logged(
            &self.failed,
            self.store.add_recent(place),
            "store a recent place",
        );
    }

    pub fn clear_recent(&self) {
        logged(
            &self.failed,
            self.store.clear_recent(),
            "clear the recent places",
        );
    }

    /// Reads everything that is shown again.
    fn refresh(&mut self) {
        self.saved = logged(
            &self.failed,
            self.store.all_saved(),
            "read the saved places",
        );
        self.collections = logged(
            &self.failed,
            self.store.collections(),
            "read the collections",
        );
        let Some(shown) = &mut self.shown else {
            return;
        };
        shown.places = match shown.shelf {
            Shelf::Favourites => {
                logged(&self.failed, self.store.favourites(), "read the favourites")
            }
            Shelf::Collection(id) if self.collections.iter().any(|c| c.id == id) => {
                logged(&self.failed, self.store.places_in(id), "read a collection")
            }
            Shelf::Collection(_) => {
                self.shown = None;
                return;
            }
        };
    }

    pub fn saved_for(&self, place: &Place) -> Option<&Saved> {
        self.saved.iter().find(|saved| saved.is(place))
    }

    pub fn collection(&self, id: Uuid) -> Option<&Collection> {
        self.collections
            .iter()
            .find(|collection| collection.id == id)
    }

    /// The colour of a saved place: that of its first collection, if it is in one.
    pub fn tint_of(&self, saved: &Saved) -> Option<Tint> {
        let first = saved.collections.first()?;
        self.collection(*first).map(|collection| collection.tint)
    }

    /// A colour that the latest collection does not have.
    fn next_tint(&self) -> Tint {
        self.collections
            .last()
            .map_or(Tint::Blue, |collection| collection.tint.next())
    }

    /// The name of what is shown.
    pub fn title(&self, shelf: Shelf) -> &str {
        match shelf {
            Shelf::Favourites => tr!("favourites"),
            Shelf::Collection(id) => self
                .collection(id)
                .map_or(tr!("collection"), |collection| &collection.name),
        }
    }
}

/// A name for a file that all systems accept.
fn file_name(name: &str, format: Format) -> String {
    let safe: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if c.is_control() => '-',
            c => c,
        })
        .collect();
    let safe = safe.trim().trim_matches('.');
    let stem = if safe.is_empty() {
        tr!("places-file")
    } else {
        safe
    };
    format!("{stem}.{}", format.extension())
}

/// The opposite corners of the area that holds all places.
fn bounds(places: &[Saved]) -> Option<[LonLat; 2]> {
    let first = places.first()?.place.position;
    Some(places.iter().fold([first; 2], |[a, b], saved| {
        let p = saved.place.position;
        [
            LonLat::new(a.lon.min(p.lon), a.lat.min(p.lat)),
            LonLat::new(b.lon.max(p.lon), b.lat.max(p.lat)),
        ]
    }))
}

impl App {
    /// Prepares the card's note and list of collections for a newly opened place.
    pub fn card_opened(&mut self) {
        let shelves = &mut self.library;
        shelves.choosing = false;
        let place = self.finder.card.as_ref().map(|card| &card.place);
        shelves.note = place
            .and_then(|place| shelves.saved_for(place))
            .map(|saved| saved.note.clone())
            .unwrap_or_default();
    }

    fn card_place(&self) -> Option<Place> {
        self.finder.card.as_ref().map(|card| card.place.clone())
    }

    pub fn shelve(&mut self, message: Message) -> Task<AppMessage> {
        let mut task = Task::none();
        match message {
            Message::ToggleFavourite => {
                if let Some(place) = self.card_place() {
                    let library = &self.library;
                    let is_favourite = library.saved_for(&place).is_some_and(|s| s.favourite);
                    let result = library.store.set_favourite(&place, !is_favourite);
                    logged(&self.library.failed, result, "change a favourite");
                }
            }
            Message::ToggleChooser => self.library.choosing = !self.library.choosing,
            Message::ToggleIn(collection) => {
                if let Some(place) = self.card_place() {
                    let library = &self.library;
                    match library.saved_for(&place) {
                        Some(saved) if saved.collections.contains(&collection) => {
                            let result = library.store.remove_from(collection, saved.id);
                            logged(
                                &self.library.failed,
                                result,
                                "take a place out of a collection",
                            );
                        }
                        _ => {
                            let result = library.store.add_to(collection, &place);
                            logged(
                                &self.library.failed,
                                result.map(drop),
                                "add a place to a collection",
                            );
                        }
                    }
                }
            }
            Message::NewWithPlace => {
                if let Some(place) = self.card_place() {
                    let library = &self.library;
                    let name = match &*place.address.city {
                        "" => tr!("new-collection"),
                        city => city,
                    };
                    let created = library.store.create_collection(name, library.next_tint());
                    if let Some(id) =
                        logged(&self.library.failed, created.map(Some), "make a collection")
                    {
                        logged(
                            &self.library.failed,
                            library.store.add_to(id, &place).map(drop),
                            "add a place",
                        );
                    }
                }
            }
            Message::NoteTyped(note) => {
                self.library.note = note;
                let saved = self.card_place().and_then(|place| {
                    let saved = self.library.saved_for(&place)?;
                    Some(saved.id)
                });
                if let Some(id) = saved {
                    let library = &mut self.library;
                    logged(
                        &library.failed,
                        library.store.set_note(id, &library.note),
                        "store a note",
                    );
                    let note = library.note.trim().to_owned();
                    let shown = library.shown.iter_mut().flat_map(|s| s.places.iter_mut());
                    for saved in library.saved.iter_mut().chain(shown) {
                        if saved.id == id {
                            saved.note.clone_from(&note);
                        }
                    }
                }
                // Reading the whole library for every letter would be wasted.
                return Task::none();
            }
            Message::Show(shelf) => {
                self.popover = None;
                self.finder.close_card();
                self.finder.is_open = false;
                self.library.shown = Some(Shown {
                    shelf,
                    places: Vec::new(),
                    renaming: None,
                    deleting: false,
                });
                self.library.refresh();
                if let Some(shown) = &self.library.shown
                    && let Some(area) = bounds(&shown.places)
                {
                    self.show(area, 15.0);
                }
            }
            Message::Open(place) => task = self.open_saved(*place),
            Message::CreateCollection => {
                let library = &self.library;
                let created = library.store.create_collection("", library.next_tint());
                if let Some(id) =
                    logged(&self.library.failed, created.map(Some), "make a collection")
                {
                    self.library.refresh();
                    task = self.shelve(Message::Show(Shelf::Collection(id)));
                    return Task::batch([task, self.shelve(Message::StartRename)]);
                }
            }
            Message::StartRename => {
                if let Some(Shown {
                    shelf: Shelf::Collection(id),
                    ..
                }) = self.library.shown
                {
                    let name = self.library.title(Shelf::Collection(id)).to_owned();
                    if let Some(shown) = &mut self.library.shown {
                        shown.renaming = Some(name);
                    }
                    return Task::batch([operation::focus(NAME), operation::select_all(NAME)]);
                }
            }
            Message::Renamed(name) => {
                if let Some(shown) = &mut self.library.shown {
                    shown.renaming = Some(name);
                }
                return Task::none();
            }
            Message::FinishRename => {
                if let Some(shown) = &mut self.library.shown
                    && let (Shelf::Collection(id), Some(name)) =
                        (shown.shelf, shown.renaming.take())
                {
                    let result = self.library.store.rename_collection(id, &name);
                    logged(&self.library.failed, result, "rename a collection");
                }
            }
            Message::SetTint(tint) => {
                if let Some(Shown {
                    shelf: Shelf::Collection(id),
                    ..
                }) = self.library.shown
                {
                    logged(
                        &self.library.failed,
                        self.library.store.set_tint(id, tint),
                        "change a colour",
                    );
                }
            }
            Message::Remove(saved) => {
                let library = &self.library;
                if let Some(shown) = &library.shown {
                    let result = match shown.shelf {
                        Shelf::Favourites => match shown.places.iter().find(|s| s.id == saved) {
                            Some(saved) => library.store.set_favourite(&saved.place, false),
                            None => Ok(()),
                        },
                        Shelf::Collection(id) => library.store.remove_from(id, saved),
                    };
                    logged(&self.library.failed, result, "remove a place");
                }
            }
            Message::AskDelete | Message::CancelDelete => {
                if let Some(shown) = &mut self.library.shown {
                    shown.deleting = matches!(message, Message::AskDelete);
                }
            }
            Message::Delete => {
                if let Some(Shown {
                    shelf: Shelf::Collection(id),
                    ..
                }) = self.library.shown
                {
                    logged(
                        &self.library.failed,
                        self.library.store.delete_collection(id),
                        "delete a collection",
                    );
                    self.library.shown = None;
                    task = self.find(finder::Message::Open);
                }
            }
            Message::Export(format) => task = self.export(format),
            Message::Exported(result) => {
                self.library.notice = match result {
                    Ok(Some(name)) => Notice::done(tr!("saved", file = name)),
                    Ok(None) => None,
                    Err(problem) => Notice::problem(problem),
                };
            }
            Message::Import => task = import(),
            Message::Imported(result) => task = self.imported(result),
            Message::DismissNotice => self.library.notice = None,
            Message::Back => {
                if let Some(shown) = &mut self.library.shown
                    && shown.renaming.take().is_some()
                {
                    return Task::none();
                }
                self.library.shown = None;
                task = self.find(finder::Message::Open);
            }
            Message::Close => {
                self.library.shown = None;
                task = self.find(finder::Message::Clear);
            }
        }
        self.library.refresh();
        self.update_pins();
        task
    }

    fn export(&mut self, format: Format) -> Task<AppMessage> {
        let Some(shown) = &self.library.shown else {
            return Task::none();
        };
        let name = self.library.title(shown.shelf).to_owned();
        let bytes = match rhumb_store::export(format, &name, &shown.places) {
            Ok(bytes) => bytes,
            Err(error) => {
                tracing::warn!(%error, "could not export");
                self.library.notice = Notice::problem(tr!("file-not-made").to_owned());
                return Task::none();
            }
        };
        let file = file_name(&name, format);
        let dialog = rfd::AsyncFileDialog::new()
            .set_title(tr!("export-title", name = name.as_str()))
            .set_file_name(file)
            .add_filter(format.label(), &[format.extension()]);
        Task::perform(
            async move {
                let Some(handle) = dialog.save_file().await else {
                    return Ok(None);
                };
                match handle.write(&bytes).await {
                    Ok(()) => Ok(Some(handle.file_name())),
                    Err(error) => {
                        tracing::warn!(%error, "could not write a file");
                        Err(tr!("not-saved", file = handle.file_name()))
                    }
                }
            },
            |result| Message::Exported(result).into(),
        )
    }

    fn imported(&mut self, result: Result<Option<(String, Imported)>, String>) -> Task<AppMessage> {
        let (file, mut imported) = match result {
            Ok(Some(found)) => found,
            Ok(None) => return Task::none(),
            Err(problem) => {
                self.library.notice = Notice::problem(problem);
                return Task::none();
            }
        };
        if imported.places.is_empty() {
            self.library.notice = Notice::problem(tr!("no-places-in-file", file = file.as_str()));
            return Task::none();
        }
        let stem = file.rsplit_once('.').map_or(&*file, |(stem, _)| stem);
        imported.name = imported.name.or_else(|| Some(stem.to_owned()));
        let tint = self.library.next_tint();
        let Some(id) = logged(
            &self.library.failed,
            self.library.store.add_imported(&imported, tint).map(Some),
            "import places",
        ) else {
            self.library.notice = Notice::problem(tr!("not-imported", file = file.as_str()));
            return Task::none();
        };
        let mut text = tr!(
            "imported",
            count = imported.places.len(),
            file = file.as_str()
        );
        if imported.skipped > 0 {
            text.push(' ');
            text.push_str(&tr!("imported-skipped", count = imported.skipped));
        }
        self.library.refresh();
        let task = self.shelve(Message::Show(Shelf::Collection(id)));
        self.library.notice = Notice::done(text);
        task
    }
}

/// Asks for a file and reads the places in it.
fn import() -> Task<AppMessage> {
    let dialog = rfd::AsyncFileDialog::new()
        .set_title(tr!("import-places"))
        .add_filter(tr!("gpx-or-geojson"), &["gpx", "geojson", "json"]);
    Task::perform(
        async move {
            let Some(handle) = dialog.pick_file().await else {
                return Ok(None);
            };
            let name = handle.file_name();
            let size = std::fs::metadata(handle.path()).map_or(0, |metadata| metadata.len());
            if size > MAX_FILE {
                return Err(tr!("too-large", file = name.as_str()));
            }
            let content = handle.read().await;
            match rhumb_store::import(&content) {
                Ok(imported) => Ok(Some((name, imported))),
                Err(error) => {
                    tracing::warn!(%error, "could not import");
                    Err(format!(
                        "{} {}",
                        tr!("unreadable-file", file = name.as_str()),
                        explain(&error)
                    ))
                }
            }
        },
        |result| Message::Imported(result).into(),
    )
}

fn explain(error: &rhumb_store::Error) -> &'static str {
    match error {
        rhumb_store::Error::UnknownFormat => tr!("reads-gpx"),
        _ => tr!("may-be-damaged"),
    }
}

impl From<Message> for AppMessage {
    fn from(message: Message) -> Self {
        Self::Shelve(message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_suit_every_system() {
        assert_eq!(
            file_name("Trip: Rome/Naples", Format::Gpx),
            "Trip- Rome-Naples.gpx"
        );
        assert_eq!(file_name(" ..", Format::GeoJson), "Places.geojson");
        assert_eq!(file_name("Café", Format::Gpx), "Café.gpx");
    }

    #[test]
    fn numbers_take_the_right_word() {
        assert_eq!(tr!("places", count = 1), "1 place");
        assert_eq!(tr!("places", count = 0), "0 places");
        assert_eq!(tr!("places", count = 12), "12 places");
    }
}
