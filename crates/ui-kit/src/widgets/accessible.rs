//! Accessible labels (D27): a widget can carry the name a screen reader would read.
//!
//! iced 0.14 has no accessibility tree, so nothing reaches a screen reader yet. The label is
//! still handed to the operation tree as an [`AccessibleLabel`], so `tools/ui-dump` shows it
//! and the names are ready when iced ships accesskit. The label is not drawn: a button that
//! needs a visible meaning gets a tooltip as well (see `icon::icon_button_labelled`).
//!
//! [`labelled`] is a transparent wrapper: it lays out, draws and routes events exactly like
//! its content.

use std::any::Any;

use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector};

/// The payload a labelled widget hands to `Operation::custom`: the accessible name of the
/// widget that follows it in the operation tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessibleLabel(pub String);

/// Marks the start of an overlay layer (a modal) over the screen: the drive's pointer commands
/// reach only the widgets after it. Not drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverlayLayer;

/// Marks an icon-only button (its glyph has no text): the drive tree prints it as `button (icon)`.
/// It is not an accessible name: a labelled icon button is named by [`labelled`] instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IconOnly;

/// `content` with the accessible name `label`. The label is not drawn.
pub fn labelled<'a, M: 'a>(content: impl Into<Element<'a, M>>, label: &str) -> Element<'a, M> {
    tagged(content, AccessibleLabel(label.to_owned()))
}

/// `content` reporting `tag` to `Operation::custom` before it operates (not drawn).
pub fn tagged<'a, M: 'a, T: Any>(content: impl Into<Element<'a, M>>, tag: T) -> Element<'a, M> {
    Element::new(Tagged {
        content: content.into(),
        report: Report::Tag(Box::new(tag)),
    })
}

/// `content` reporting `text` to `Operation::text` before it operates (not drawn). iced's rich
/// text reports nothing, so a rich text that draws `text` is given this to be seen by the UI dump
/// and the drive, as a plain `text` is.
pub fn reporting_text<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    text: String,
) -> Element<'a, M> {
    Element::new(Tagged {
        content: content.into(),
        report: Report::Text(text),
    })
}

/// What a [`Tagged`] reports before its content operates.
enum Report {
    Tag(Box<dyn Any>),
    Text(String),
}

/// Transparent wrapper: it lays out, draws and routes events exactly like `content`, and
/// reports its tag or text before the content operates.
struct Tagged<'a, M> {
    content: Element<'a, M>,
    report: Report,
}

impl<'a, M: 'a> Widget<M, Theme, Renderer> for Tagged<'a, M> {
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content.as_widget_mut().layout(tree, renderer, limits)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content
            .as_widget()
            .draw(tree, renderer, theme, style, layout, cursor, viewport);
    }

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

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        match &mut self.report {
            Report::Tag(tag) => operation.custom(None, layout.bounds(), &mut **tag),
            Report::Text(text) => operation.text(None, layout.bounds(), text),
        }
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
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(
            tree, event, layout, cursor, renderer, clipboard, shell, viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content
            .as_widget()
            .mouse_interaction(tree, layout, cursor, viewport, renderer)
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        self.content
            .as_widget_mut()
            .overlay(tree, layout, renderer, viewport, translation)
    }
}
