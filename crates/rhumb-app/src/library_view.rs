//! Favourites and collections in the panel and on place cards.

use crate::app::{App, Message as AppMessage};
use crate::finder_view::{BAR, INSET, field_style, line, note};
use crate::library::{Message, NAME, NOTE, Shelf, Shown};
use crate::view::{SEMIBOLD, separator};
use iced::widget::{button, column, container, row, space, text, text_input};
use iced::{Background, Border, Center, Color, Element, Fill, Padding};
use rhumb_services::Place;
use rhumb_store::{Format, Saved, Tint};
use rhumb_ui::icon::Icon;
use rhumb_ui::{Tokens, icon_button, list_button, text_button};

/// Favourites that the start of the panel lists before "Show all".
const FAVOURITES_SHOWN: usize = 3;
/// The colour of favourites that are in no collection.
const FAVOURITE: [u8; 3] = [0xe8, 0x9a, 0x0c];

/// The colour of a place on the map.
pub fn pin_color(tint: Option<Tint>) -> [u8; 3] {
    let Some(tint) = tint else {
        return FAVOURITE;
    };
    match tint {
        Tint::Red => [0xe5, 0x48, 0x4d],
        Tint::Orange => [0xf0, 0x6a, 0x1a],
        Tint::Yellow => [0xe0, 0xaa, 0x00],
        Tint::Green => [0x2f, 0x9e, 0x63],
        Tint::Teal => [0x12, 0x9e, 0x92],
        Tint::Blue => [0x1d, 0x84, 0xe6],
        Tint::Purple => [0x8e, 0x4e, 0xc6],
        Tint::Pink => [0xd6, 0x40, 0x9f],
        Tint::Brown => [0xa0, 0x74, 0x52],
    }
}

fn color(tint: Option<Tint>) -> Color {
    let [r, g, b] = pin_color(tint);
    Color::from_rgb8(r, g, b)
}

fn dot<'a>(tint: Option<Tint>, size: f32) -> Element<'a, AppMessage> {
    let fill = color(tint);
    container(space().width(size).height(size))
        .style(move |_| {
            container::Style::default()
                .background(fill)
                .border(Border::default().rounded(size / 2.0))
        })
        .into()
}

/// A rounded button for actions next to "Directions".
fn pill<'a>(
    content: impl Into<Element<'a, AppMessage>>,
    tokens: Tokens,
    message: AppMessage,
) -> Element<'a, AppMessage> {
    button(content)
        .padding([7, 12])
        .style(move |_, status| button::Style {
            background: Some(Background::Color(match status {
                button::Status::Hovered | button::Status::Pressed => tokens.pressed,
                _ => tokens.hover,
            })),
            text_color: tokens.text,
            border: Border::default().rounded(10),
            ..button::Style::default()
        })
        .on_press(message)
        .into()
}

pub fn heading<'a>(
    title: &'a str,
    tokens: Tokens,
    buttons: Vec<Element<'a, AppMessage>>,
) -> Element<'a, AppMessage> {
    let title = text(title).size(12).font(SEMIBOLD).color(tokens.muted);
    row![title, space().width(Fill)]
        .extend(buttons)
        .align_y(Center)
        .padding(Padding::default().left(9).right(2).top(4))
        .into()
}

/// What a saved place is, and its note or else where it is.
fn detail(saved: &Saved) -> String {
    let place = &saved.place;
    let note = saved.note.lines().next().unwrap_or_default();
    let summary = place.summary();
    let second = if note.is_empty() { &summary } else { note };
    [place.kind.as_str(), second]
        .into_iter()
        .filter(|part| !part.is_empty())
        .take(2)
        .collect::<Vec<_>>()
        .join(" · ")
}

impl App {
    /// The favourites and collections at the start of the panel.
    pub fn library_sections(&self) -> Element<'_, AppMessage> {
        let tokens = self.tokens();
        let library = &self.library;
        let mut rows = column![].spacing(1);
        if let Some(notice) = self.notice() {
            rows = rows.push(notice);
        }
        let favourites: Vec<&Saved> = library.saved.iter().filter(|s| s.favourite).collect();
        if !favourites.is_empty() {
            let mut buttons = Vec::new();
            if favourites.len() > FAVOURITES_SHOWN {
                let label = tr!("show-all", count = favourites.len());
                let show = Message::Show(Shelf::Favourites).into();
                buttons.push(text_button(label, 12.0, tokens.accent, tokens, show));
            } else {
                let show = Message::Show(Shelf::Favourites).into();
                buttons.push(text_button(tr!("show"), 12.0, tokens.accent, tokens, show));
            }
            rows = rows.push(heading(tr!("favourites"), tokens, buttons));
            for saved in favourites.into_iter().take(FAVOURITES_SHOWN) {
                let icon = Icon::StarFilled.view(18.0, color(None)).into();
                rows = rows.push(self.saved_row(icon, saved, None));
            }
        }
        let accent = tokens.accent;
        let buttons = vec![
            text_button(tr!("import"), 12.0, accent, tokens, Message::Import.into()),
            text_button(
                tr!("new"),
                12.0,
                accent,
                tokens,
                Message::CreateCollection.into(),
            ),
        ];
        rows = rows.push(heading(tr!("collections"), tokens, buttons));
        if library.collections.is_empty() {
            rows = rows.push(note(tr!("collections-hint"), tokens));
        }
        for collection in &library.collections {
            let content = row![
                container(dot(Some(collection.tint), 12.0)).center(18),
                line(text(&collection.name).size(13).color(tokens.text)),
                text(collection.size).size(12).color(tokens.muted),
            ]
            .spacing(11)
            .align_y(Center);
            let show = Message::Show(Shelf::Collection(collection.id)).into();
            rows = rows.push(list_button(content, tokens, show));
        }
        rows = rows.push(self.offline_section());
        rows.padding(Padding::new(6.0).bottom(0)).into()
    }

    fn saved_row<'a>(
        &self,
        icon: Element<'a, AppMessage>,
        saved: &'a Saved,
        remove: Option<AppMessage>,
    ) -> Element<'a, AppMessage> {
        let tokens = self.tokens();
        let content = row![
            container(icon).center(18),
            column![
                line(text(&saved.place.name).size(13).color(tokens.text)),
                line(text(detail(saved)).size(11.5).color(tokens.muted)),
            ]
            .spacing(2),
        ]
        .spacing(11)
        .align_y(Center);
        let open = Message::Open(Box::new(saved.place.clone())).into();
        let row_button = list_button(content, tokens, open);
        match remove {
            Some(remove) => row![row_button, icon_button(Icon::Close, 28.0, tokens, remove)]
                .spacing(2)
                .align_y(Center)
                .into(),
            None => row_button,
        }
    }

    fn notice(&self) -> Option<Element<'_, AppMessage>> {
        let tokens = self.tokens();
        let notice = self.library.notice.as_ref()?;
        let (icon, tint) = if notice.is_problem {
            (Icon::Info, tokens.negative)
        } else {
            (Icon::Check, tokens.positive)
        };
        let content = row![
            icon.view(17.0, tint),
            text(&notice.text).size(12.5).color(tokens.text).width(Fill),
            icon_button(Icon::Close, 26.0, tokens, Message::DismissNotice.into()),
        ]
        .spacing(9)
        .align_y(Center);
        let shown = container(content)
            .padding(Padding::new(6.0).left(9))
            .style(move |_| {
                container::Style::default()
                    .background(tokens.hover)
                    .border(Border::default().rounded(10))
            });
        Some(container(shown).padding([2, 0]).into())
    }

    /// The bar above the favourites or a collection.
    pub fn shelf_bar<'a>(&'a self, shown: &'a Shown) -> Element<'a, AppMessage> {
        let tokens = self.tokens();
        let title: Element<_> = match &shown.renaming {
            Some(name) => text_input(tr!("collection-name"), name)
                .id(NAME)
                .size(15)
                .padding([6, 2])
                .on_input(|name| Message::Renamed(name).into())
                .on_submit(Message::FinishRename.into())
                .style(field_style(tokens))
                .into(),
            None => line(
                text(self.library.title(shown.shelf))
                    .size(15)
                    .font(SEMIBOLD)
                    .color(tokens.text),
            ),
        };
        let end = match shown.renaming {
            Some(_) => text_button(
                tr!("done"),
                13.0,
                tokens.accent,
                tokens,
                Message::FinishRename.into(),
            ),
            None => icon_button(Icon::Close, 30.0, tokens, Message::Close.into()),
        };
        row![
            icon_button(Icon::Back, 32.0, tokens, Message::Back.into()),
            title,
            end
        ]
        .spacing(4)
        .padding([0, 7])
        .height(BAR)
        .align_y(Center)
        .into()
    }

    /// The places in the favourites or a collection, and what can be done with them.
    pub fn shelf_view<'a>(&'a self, shown: &'a Shown) -> Element<'a, AppMessage> {
        let tokens = self.tokens();
        let library = &self.library;
        let mut content = column![].spacing(1).padding(6);
        if let Some(notice) = self.notice() {
            content = content.push(notice);
        }
        let tint = match shown.shelf {
            Shelf::Collection(id) => library.collection(id).map(|c| c.tint),
            Shelf::Favourites => None,
        };
        if let Shelf::Collection(_) = shown.shelf {
            let swatches = Tint::ALL.map(|choice| {
                let chosen = tint == Some(choice);
                let fill = color(Some(choice));
                button(space().width(18).height(18))
                    .padding(0)
                    .style(move |_, status| {
                        button::Style {
                            background: Some(Background::Color(fill)),
                            border: Border::default()
                                .rounded(11)
                                .width(if chosen { 3.0 } else { 0.0 })
                                .color(tokens.text.scale_alpha(0.75)),
                            shadow: iced::Shadow::default(),
                            snap: true,
                            text_color: Color::WHITE,
                        }
                        .with_hover(status, tokens)
                    })
                    .on_press(Message::SetTint(choice).into())
                    .into()
            });
            content = content
                .push(container(row(swatches).spacing(10).align_y(Center)).padding([8.0, 9.0]));
        }
        let size = tr!("places", count = shown.places.len());
        content = content.push(container(text(size).size(12).color(tokens.muted)).padding([4, 9]));
        if shown.places.is_empty() {
            let hint = match shown.shelf {
                Shelf::Favourites => tr!("favourites-hint"),
                Shelf::Collection(_) => tr!("collection-hint"),
            };
            content = content.push(note(hint, tokens));
        }
        for saved in &shown.places {
            let icon = match shown.shelf {
                Shelf::Favourites => Icon::StarFilled.view(18.0, color(None)).into(),
                Shelf::Collection(_) => dot(tint, 12.0),
            };
            let remove = Message::Remove(saved.id).into();
            content = content.push(self.saved_row(icon, saved, Some(remove)));
        }

        let accent = tokens.accent;
        let mut actions = row![text(tr!("export-as")).size(12).color(tokens.muted)]
            .spacing(2)
            .align_y(Center);
        if !shown.places.is_empty() {
            for format in Format::ALL {
                let export = Message::Export(format).into();
                actions = actions.push(text_button(format.label(), 12.0, accent, tokens, export));
            }
        }
        actions = actions.push(space().width(Fill));
        if let Shelf::Collection(_) = shown.shelf {
            let rename = Message::StartRename.into();
            let delete = Message::AskDelete.into();
            actions = actions
                .push(text_button(tr!("rename"), 12.0, accent, tokens, rename))
                .push(text_button(
                    tr!("delete"),
                    12.0,
                    tokens.negative,
                    tokens,
                    delete,
                ));
        }
        let mut end = column![
            container(separator(tokens)).padding([6, 3]),
            container(actions).padding(Padding::default().left(9))
        ]
        .spacing(2);
        if shown.deleting {
            let question = tr!("delete-collection", name = library.title(shown.shelf));
            let answer = row![
                space().width(Fill),
                text_button(
                    tr!("cancel"),
                    12.0,
                    accent,
                    tokens,
                    Message::CancelDelete.into()
                ),
                text_button(
                    tr!("delete"),
                    12.0,
                    tokens.negative,
                    tokens,
                    Message::Delete.into()
                ),
            ]
            .spacing(4);
            end = end.push(note_owned(question, tokens)).push(answer);
        }
        if shown.places.is_empty() && !matches!(shown.shelf, Shelf::Collection(_)) {
            return content.into();
        }
        content.push(end).into()
    }

    /// The buttons that save the place on a card.
    pub fn save_buttons(&self, place: &Place) -> Element<'_, AppMessage> {
        let tokens = self.tokens();
        let saved = self.library.saved_for(place);
        let is_favourite = saved.is_some_and(|saved| saved.favourite);
        let (star, label) = if is_favourite {
            (Icon::StarFilled.view(16.0, color(None)), tr!("saved-place"))
        } else {
            (Icon::Star.view(16.0, tokens.text), tr!("save"))
        };
        let save = row![star, text(label).size(13).color(tokens.text)]
            .spacing(6)
            .align_y(Center);
        let collections = row![
            Icon::Collection.view(16.0, tokens.text),
            text(tr!("add-to")).size(13).color(tokens.text),
        ]
        .spacing(6)
        .align_y(Center);
        row![
            pill(save, tokens, Message::ToggleFavourite.into()),
            pill(collections, tokens, Message::ToggleChooser.into()),
        ]
        .spacing(8)
        .into()
    }

    /// The collections to choose from, and the note of a saved place.
    pub fn card_library(&self, place: &Place) -> Option<Element<'_, AppMessage>> {
        let tokens = self.tokens();
        let library = &self.library;
        let saved = library.saved_for(place);
        let mut content = column![].spacing(1);
        if library.choosing {
            content = content.push(heading(tr!("add-to-collection"), tokens, Vec::new()));
            for collection in &library.collections {
                let is_in = saved.is_some_and(|saved| saved.collections.contains(&collection.id));
                let mark: Element<_> = if is_in {
                    Icon::Check.view(16.0, tokens.accent).into()
                } else {
                    space().width(16).into()
                };
                let content_row = row![
                    container(dot(Some(collection.tint), 12.0)).center(18),
                    line(text(&collection.name).size(13).color(tokens.text)),
                    mark,
                ]
                .spacing(11)
                .align_y(Center);
                let toggle = Message::ToggleIn(collection.id).into();
                content = content.push(list_button(content_row, tokens, toggle));
            }
            let new = row![
                container(Icon::Plus.view(16.0, tokens.accent)).center(18),
                text(tr!("new-collection")).size(13).color(tokens.accent),
            ]
            .spacing(11)
            .align_y(Center);
            content = content.push(list_button(new, tokens, Message::NewWithPlace.into()));
        }
        if saved.is_some() {
            let field = text_input(tr!("add-note"), &library.note)
                .id(NOTE)
                .size(13)
                .padding([6, 2])
                .on_input(|note| Message::NoteTyped(note).into())
                .style(field_style(tokens));
            let field = container(
                row![Icon::Note.view(16.0, tokens.muted), field]
                    .spacing(9)
                    .align_y(Center),
            )
            .padding([1, 9])
            .style(move |_| {
                container::Style::default()
                    .background(tokens.hover)
                    .border(Border::default().rounded(10))
            });
            content = content.push(container(field).padding([6, 4]));
        }
        if !library.choosing && saved.is_none() {
            return None;
        }
        Some(container(content).padding([0.0, INSET - 9.0]).into())
    }
}

fn note_owned<'a>(content: String, tokens: Tokens) -> Element<'a, AppMessage> {
    container(text(content).size(12.5).color(tokens.muted))
        .padding([8, 9])
        .into()
}

trait Hover {
    fn with_hover(self, status: button::Status, tokens: Tokens) -> Self;
}

impl Hover for button::Style {
    /// Rings a swatch lightly under the pointer.
    fn with_hover(mut self, status: button::Status, tokens: Tokens) -> Self {
        if self.border.width == 0.0 && matches!(status, button::Status::Hovered) {
            self.border = self.border.width(2).color(tokens.text.scale_alpha(0.35));
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rhumb_geo::LonLat;
    use uuid::Uuid;

    #[test]
    fn rows_say_what_a_place_is_and_its_note() {
        let mut place = Place::at(LonLat::new(1.0, 2.0), "Café", "Café");
        place.address.city = "Paris".into();
        let mut saved = Saved {
            id: Uuid::nil(),
            place,
            note: String::new(),
            favourite: true,
            collections: Vec::new(),
        };
        let plain = detail(&saved);
        assert!(plain.starts_with("Café · "), "{plain}");
        saved.note = "Great croissants\nClosed Mondays".into();
        assert_eq!(detail(&saved), "Café · Great croissants");
        saved.place.kind.clear();
        assert_eq!(detail(&saved), "Great croissants");
    }

    #[test]
    fn every_tint_has_its_own_colour() {
        let mut colours: Vec<_> = Tint::ALL
            .iter()
            .map(|tint| pin_color(Some(*tint)))
            .collect();
        colours.push(pin_color(None));
        colours.sort_unstable();
        colours.dedup();
        assert_eq!(colours.len(), Tint::ALL.len() + 1);
    }
}
