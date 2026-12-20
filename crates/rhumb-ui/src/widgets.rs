use crate::Tokens;
use crate::icon::Icon;
use iced::widget::{button, container, text, tooltip};
use iced::{Background, Border, Center, Color, Element};
use std::time::Duration;

fn plain(tokens: Tokens, radius: f32) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    move |_, status| button::Style {
        background: match status {
            button::Status::Hovered => Some(Background::Color(tokens.hover)),
            button::Status::Pressed => Some(Background::Color(tokens.pressed)),
            button::Status::Active | button::Status::Disabled => None,
        },
        text_color: tokens.text,
        border: Border::default().rounded(radius),
        ..button::Style::default()
    }
}

/// A square button that shows an icon.
pub fn icon_button<'a, Message: Clone + 'a>(
    icon: Icon,
    size: f32,
    tokens: Tokens,
    on_press: Message,
) -> Element<'a, Message> {
    button(container(icon.view(size * 0.5, tokens.text)).center(size))
        .padding(0)
        .style(plain(tokens, size * 0.28))
        .on_press(on_press)
        .into()
}

/// A row in a list of choices.
pub fn list_button<'a, Message: Clone + 'a>(
    content: impl Into<Element<'a, Message>>,
    tokens: Tokens,
    on_press: Message,
) -> Element<'a, Message> {
    button(content)
        .padding([7, 9])
        .width(iced::Fill)
        .style(plain(tokens, 10.0))
        .on_press(on_press)
        .into()
}

/// A small button that only consists of text.
pub fn text_button<'a, Message: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    size: f32,
    color: Color,
    tokens: Tokens,
    on_press: Message,
) -> Element<'a, Message> {
    button(text(label).size(size).color(color).align_y(Center))
        .padding([3, 7])
        .style(plain(tokens, 8.0))
        .on_press(on_press)
        .into()
}

/// Explains a control after the pointer has rested on it for a moment.
pub fn tip<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    label: &'a str,
    position: tooltip::Position,
) -> Element<'a, Message> {
    let bubble = container(text(label).size(12).color(Color::WHITE))
        .padding([5, 9])
        .style(|_| {
            container::Style::default()
                .background(Color::from_rgba8(0x1b, 0x1e, 0x29, 0.94))
                .border(Border::default().rounded(8))
        });
    tooltip(content, bubble, position)
        .gap(8)
        .delay(Duration::from_millis(500))
        .into()
}
