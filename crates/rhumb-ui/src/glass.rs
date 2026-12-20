use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, mouse, overlay, renderer};
use iced::widget::opaque;
use iced::{Element, Event, Length, Rectangle, Size, Vector};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Bounds of a floating panel in window coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pane {
    pub bounds: Rectangle,
    pub radius: f32,
}

/// Collects the floating panels of a window while it is drawn.
///
/// The map lies below the panels and is the only one that can blur itself, so panels report
/// where they are and the map draws the glass.
#[derive(Debug, Clone, Default)]
pub struct GlassLayer(Arc<Mutex<Vec<Pane>>>);

impl GlassLayer {
    /// Forgets all panels. The map calls this first, as it is drawn before the panels.
    pub fn clear(&self) {
        self.lock().clear();
    }

    pub fn panes(&self) -> Vec<Pane> {
        self.lock().clone()
    }

    fn lock(&self) -> MutexGuard<'_, Vec<Pane>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Places content on a frosted panel that keeps the pointer from reaching the map.
pub fn glass<'a, Message: 'a>(
    layer: &GlassLayer,
    radius: f32,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    Element::new(Glass {
        layer: layer.clone(),
        radius,
        content: opaque(content),
    })
}

struct Glass<'a, Message> {
    layer: GlassLayer,
    radius: f32,
    content: Element<'a, Message>,
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for Glass<'_, Message> {
    fn tag(&self) -> tree::Tag {
        self.content.as_widget().tag()
    }

    fn state(&self) -> tree::State {
        self.content.as_widget().state()
    }

    fn children(&self) -> Vec<Tree> {
        self.content.as_widget().children()
    }

    fn diff(&self, tree: &mut Tree) {
        self.content.as_widget().diff(tree);
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content.as_widget_mut().layout(tree, renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(tree, layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(
            tree, event, layout, cursor, renderer, clipboard, shell, viewport,
        );
        // Scrolling over a panel must not zoom the map below it.
        if matches!(event, Event::Mouse(mouse::Event::WheelScrolled { .. }))
            && cursor.is_over(layout.bounds())
        {
            shell.capture_event();
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content
            .as_widget()
            .mouse_interaction(tree, layout, cursor, viewport, renderer)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.layer.lock().push(Pane {
            bounds: layout.bounds(),
            radius: self.radius,
        });
        self.content
            .as_widget()
            .draw(tree, renderer, theme, style, layout, cursor, viewport);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        self.content
            .as_widget_mut()
            .overlay(tree, layout, renderer, viewport, translation)
    }
}
