//! Drag reorder of the top-level spaces of the bar. A press on a top-level row is still a click:
//! it becomes a drag only once the pointer moves past [`THRESHOLD`]. The rows then send the slot
//! the pointer is over (an insertion index among the top-level rows, see [`slot`]). The release
//! is decided by the bar as a whole ([`Bar`]): inside it the dragged space drops at the slot,
//! outside it the drag is cancelled. The dragged row gets the release without a pointer, so its
//! button does not also click. The order itself is kept by the screen state, which shows it until
//! the core sends its own (see `State::move_root`).

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Shell, Widget, mouse, overlay, renderer};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector};
use lattice_core::api::RoomId;

use super::Message;

/// How far, in logical pixels, the pointer must move from a press before the press is a drag.
pub(super) const THRESHOLD: f32 = 6.0;

/// A drag of a top-level space in the bar: the space, and the slot the pointer hovers, an
/// insertion index among the top-level rows (`0` before the first one, the count after the last).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Drag {
    /// The space dragged.
    pub(super) space: RoomId,
    /// The slot the pointer is over.
    pub(super) slot: usize,
}

/// Whether the pointer at `at` has moved past [`THRESHOLD`] from the press at `origin`.
pub(super) fn past_threshold(origin: Point, at: Point) -> bool {
    let (dx, dy) = (at.x - origin.x, at.y - origin.y);
    dx * dx + dy * dy > THRESHOLD * THRESHOLD
}

/// The slot the pointer at height `y` is over, on the top-level row `index` whose bounds are
/// `bounds`: the upper half of the row is the slot before it, the lower half the slot after it.
pub(super) fn slot(index: usize, bounds: Rectangle, y: f32) -> usize {
    if y < bounds.y + bounds.height / 2.0 {
        index
    } else {
        index + 1
    }
}

/// The slot of a child row of the top-level row `index`: the drop goes after that root.
pub(super) fn after_root(index: usize) -> usize {
    index + 1
}

/// The index a space at `from` takes when it is dropped in `slot`: the rows after the slot shift
/// down by one once the space has left its own place. A drop on its own place or just under it
/// keeps the index.
pub(super) fn target(from: usize, slot: usize) -> usize {
    if slot > from { slot - 1 } else { slot }
}

/// The message of a release while a drag runs: the drop when the release is inside the bar, the
/// cancel otherwise.
pub(super) fn release(inside: bool) -> Message {
    if inside {
        Message::DragDrop
    } else {
        Message::DragCancel
    }
}

/// How a row of the bar takes part in a drag.
pub(super) enum Part {
    /// A top-level row: it can be dragged, and the slot it hovers is before or after it by half.
    /// `dragging` says that this row is the dragged space (see [`super::State::drag`]).
    Root { space: RoomId, dragging: bool },
    /// A child row: hovering it drops the space after its top-level row.
    Child,
}

/// What the row keeps between events: where the left button went down over it, while it is down.
#[derive(Debug, Default)]
struct AreaState {
    press: Option<Point>,
}

/// A row of the bar as a drag source and a drop target. `index` is the place of its top-level row
/// among the top-level rows. `drag_slot` is the slot of the drag that runs, `None` without one.
pub(super) struct Area<'a> {
    content: Element<'a, Message>,
    part: Part,
    index: usize,
    drag_slot: Option<usize>,
}

/// The row `content`, taking part in a drag as `part`, at `index` (see [`Area`]).
pub(super) fn area<'a>(
    content: Element<'a, Message>,
    part: Part,
    index: usize,
    drag_slot: Option<usize>,
) -> Element<'a, Message> {
    Element::new(Area {
        content,
        part,
        index,
        drag_slot,
    })
}

impl Area<'_> {
    /// Whether this row is the dragged one.
    fn dragging(&self) -> bool {
        matches!(self.part, Part::Root { dragging: true, .. })
    }

    /// Starts the drag once the pointer is past the threshold, then sends the slot the pointer is
    /// over, when it is not the slot the drag holds already.
    fn moved(
        &self,
        state: &mut AreaState,
        cursor: mouse::Cursor,
        bounds: Rectangle,
        shell: &mut Shell<'_, Message>,
    ) {
        let Some(at) = cursor.position() else {
            return;
        };
        if let Part::Root { space, dragging } = &self.part
            && !dragging
            && self.drag_slot.is_none()
            && state.press.is_some_and(|origin| past_threshold(origin, at))
        {
            shell.publish(Message::DragStart(space.clone()));
        }
        if self.drag_slot.is_none() || !bounds.contains(at) {
            return;
        }
        let slot = match self.part {
            Part::Root { .. } => slot(self.index, bounds, at.y),
            Part::Child => after_root(self.index),
        };
        if self.drag_slot != Some(slot) {
            shell.publish(Message::DragOver(slot));
        }
    }
}

impl Widget<Message, Theme, Renderer> for Area<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<AreaState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(AreaState::default())
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let content = self
            .content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);
        layout::Node::with_children(content.size(), vec![content])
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
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout.child(0),
            cursor,
            viewport,
        );
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(self.content.as_widget())]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[self.content.as_widget()]);
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content.as_widget_mut().operate(
            &mut tree.children[0],
            layout.child(0),
            renderer,
            operation,
        );
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<AreaState>();
        let bounds = layout.bounds();
        if let Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) = event
            && self.dragging()
        {
            // The release ends the press. The content gets it without a pointer, so that its
            // button does not click; the bar publishes the drop or the cancel.
            state.press = None;
            self.content.as_widget_mut().update(
                &mut tree.children[0],
                event,
                layout.child(0),
                mouse::Cursor::Unavailable,
                renderer,
                clipboard,
                shell,
                viewport,
            );
            return;
        }
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                state.press = cursor.position_over(bounds);
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                state.press = None;
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                self.moved(state, cursor, bounds, shell);
            }
            _ => {}
        }
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout.child(0),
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
        renderer: &Renderer,
    ) -> mouse::Interaction {
        if self.dragging() {
            return mouse::Interaction::Grabbing;
        }
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout.child(0),
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout.child(0),
            renderer,
            viewport,
            translation,
        )
    }
}

/// The whole bar. While a drag runs, its release decides the drop (inside the bar) or the cancel
/// (outside), and leaving the window cancels it. The bar is updated before its content, so the
/// decision comes before the rows' messages.
pub(super) struct Bar<'a> {
    content: Element<'a, Message>,
    drag_active: bool,
}

/// The bar `content`, deciding the end of a drag when `drag_active`.
pub(super) fn bar<'a>(content: Element<'a, Message>, drag_active: bool) -> Element<'a, Message> {
    Element::new(Bar {
        content,
        drag_active,
    })
}

impl Widget<Message, Theme, Renderer> for Bar<'_> {
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let content = self
            .content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);
        layout::Node::with_children(content.size(), vec![content])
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
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout.child(0),
            cursor,
            viewport,
        );
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(self.content.as_widget())]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[self.content.as_widget()]);
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content.as_widget_mut().operate(
            &mut tree.children[0],
            layout.child(0),
            renderer,
            operation,
        );
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        if self.drag_active {
            match event {
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                    shell.publish(release(cursor.is_over(layout.bounds())));
                }
                Event::Mouse(mouse::Event::CursorLeft) => shell.publish(Message::DragCancel),
                _ => {}
            }
        }
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout.child(0),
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
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout.child(0),
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout.child(0),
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
    fn small_move_is_a_click_not_a_drag() {
        let origin = Point::new(10.0, 10.0);
        assert!(!past_threshold(origin, Point::new(13.0, 12.0)));
        // Exactly the threshold is still a click.
        assert!(!past_threshold(origin, Point::new(16.0, 10.0)));
        assert!(past_threshold(origin, Point::new(20.0, 10.0)));
        assert!(past_threshold(origin, Point::new(10.0, 3.0)));
    }

    #[test]
    fn slot_is_before_or_after_the_row_by_half() {
        let bounds = Rectangle {
            x: 0.0,
            y: 10.0,
            width: 100.0,
            height: 20.0,
        };
        assert_eq!(slot(3, bounds, 15.0), 3);
        assert_eq!(slot(3, bounds, 25.0), 4);
    }

    #[test]
    fn a_child_row_drops_after_its_root() {
        assert_eq!(after_root(0), 1);
        assert_eq!(after_root(2), 3);
    }

    #[test]
    fn target_skips_the_place_the_space_leaves() {
        // Dropped above or on its own place: the same index.
        assert_eq!(target(2, 0), 0);
        assert_eq!(target(2, 2), 2);
        assert_eq!(target(2, 3), 2);
        // Dropped further down: the space lands one place before the slot.
        assert_eq!(target(0, 2), 1);
        assert_eq!(target(0, 3), 2);
    }

    #[test]
    fn a_release_inside_the_bar_drops_and_outside_cancels() {
        assert!(matches!(release(true), Message::DragDrop));
        assert!(matches!(release(false), Message::DragCancel));
    }
}
