//! Keeps one part of a horizontal scroll area in view: when that part changes, moves, or the area is
//! resized, the area scrolls just enough to show it. Between two changes the user scrolls freely.

use std::ops::Range;

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::operation::{Operation, Scrollable};
use iced::advanced::widget::tree::{self, Tree};
use iced::advanced::{Clipboard, Shell, Widget, mouse, overlay, renderer};
use iced::widget::Id;
use iced::widget::scrollable::AbsoluteOffset;
use iced::{Element, Event, Length, Rectangle, Size, Theme, Vector};

/// `content`, a horizontal scroll area, showing the part `span` (in the coordinates of what it
/// scrolls) each time `key`, `span` or the width changes. `None`: nothing to show, it stays.
pub fn reveal<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    part: Option<(String, Range<f32>)>,
) -> Element<'a, M> {
    Element::new(Reveal {
        content: content.into(),
        part,
    })
}

struct Reveal<'a, M> {
    content: Element<'a, M>,
    part: Option<(String, Range<f32>)>,
}

/// What was last brought into view: its key, its span and the width of the area.
#[derive(Default)]
struct Shown(Option<(String, Range<f32>, f32)>);

/// Scrolls the first scroll area it meets, not the ones inside.
struct Show(Range<f32>);

impl Operation for Show {
    fn traverse(&mut self, _operate: &mut dyn FnMut(&mut dyn Operation)) {}

    fn scrollable(
        &mut self,
        _id: Option<&Id>,
        bounds: Rectangle,
        _content_bounds: Rectangle,
        translation: Vector,
        state: &mut dyn Scrollable,
    ) {
        if let Some(x) = offset(&self.0, bounds.width, translation.x) {
            state.scroll_to(AbsoluteOffset {
                x: Some(x),
                y: None,
            });
        }
    }
}

/// The offset that shows `span` in an area `width` wide now at `current`, `None` when it is in view.
/// The start wins when it does not fit.
fn offset(span: &Range<f32>, width: f32, current: f32) -> Option<f32> {
    if span.start < current {
        Some(span.start)
    } else if span.end > current + width {
        Some((span.end - width).min(span.start))
    } else {
        None
    }
}

impl<M> Widget<M, Theme, iced::Renderer> for Reveal<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Shown>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Shown::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let child = &mut tree.children[0];
        let node = self.content.as_widget_mut().layout(child, renderer, limits);
        let width = node.size().width;
        let now = self.part.clone().map(|(key, span)| (key, span, width));
        let shown = tree.state.downcast_mut::<Shown>();
        if shown.0 == now {
            return node;
        }
        shown.0 = now;
        if let Some((_, span)) = &self.part {
            self.content.as_widget_mut().operate(
                child,
                Layout::new(&node),
                renderer,
                &mut Show(span.clone()),
            );
        }
        node
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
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
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_scrolls_just_enough() {
        assert_eq!(offset(&(100.0..200.0), 300.0, 0.0), None);
        assert_eq!(offset(&(250.0..350.0), 300.0, 0.0), Some(50.0));
        assert_eq!(offset(&(100.0..200.0), 300.0, 150.0), Some(100.0));
        assert_eq!(offset(&(100.0..500.0), 300.0, 0.0), Some(100.0));
    }
}
