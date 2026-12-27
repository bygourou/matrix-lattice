//! A base with a bar that hangs over its top right corner while the pointer is on either
//! (the timeline's hover action bar). Unlike `iced::widget::hover`, the bar is laid out at its own
//! size in an overlay: a one-line row lower than the bar never squeezes it, and the bar may
//! stick out above the row, as Element's message action bar does.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Shell, Widget, mouse, overlay, renderer};
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector, window};

/// Space between the bar and the right edge of the base, in logical pixels.
const RIGHT_INSET: f32 = 8.0;

/// `base`, with `bar` shown over its top right corner while the pointer is on the base or on
/// the bar, or always while `pinned` (a menu of the bar is open).
pub fn overhang<'a, M: 'a>(
    base: impl Into<Element<'a, M>>,
    bar: impl Into<Element<'a, M>>,
    pinned: bool,
) -> Element<'a, M> {
    Element::new(Overhang {
        base: base.into(),
        bar: bar.into(),
        pinned,
    })
}

/// Where the bar goes for a base at `base` (absolute bounds), a bar of `bar` size and the visible
/// area `viewport`: right-aligned with an inset, its middle on the base's top edge, and kept
/// inside the viewport and the window (`window`).
fn place(base: Rectangle, bar: Size, viewport: Rectangle, window: Size) -> iced::Point {
    let x = (base.x + base.width - bar.width - RIGHT_INSET).max(0.0);
    let top = viewport.y.max(0.0);
    let bottom = window.height - bar.height;
    let y = (base.y - bar.height / 2.0).max(top).min(bottom.max(top));
    iced::Point::new(x, y)
}

struct Overhang<'a, M> {
    base: Element<'a, M>,
    bar: Element<'a, M>,
    pinned: bool,
}

/// Where the pointer is: on the base, on the bar.
#[derive(Default)]
struct State {
    over_base: bool,
    over_bar: bool,
    /// The wheel turned over the bar since the last frame: the list below takes it.
    wheel: bool,
}

impl State {
    fn shown(&self, pinned: bool) -> bool {
        pinned || self.over_base || self.over_bar
    }
}

impl<'a, M: 'a> Widget<M, Theme, Renderer> for Overhang<'a, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![
            Tree::new(self.base.as_widget()),
            Tree::new(self.bar.as_widget()),
        ]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[self.base.as_widget(), self.bar.as_widget()]);
    }

    fn size(&self) -> Size<Length> {
        self.base.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.base
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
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
        self.base.as_widget().draw(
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
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.base
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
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
        // The wheel passes through the bar: the pointer is on it still, not on the base.
        if let Event::Mouse(event) = event
            && !matches!(event, mouse::Event::WheelScrolled { .. })
        {
            let state = tree.state.downcast_mut::<State>();
            let before = state.shown(self.pinned);
            // The cursor is unavailable here while it is on the bar (the overlay takes it).
            state.over_base = cursor.is_over(layout.bounds());
            if state.shown(self.pinned) != before {
                shell.invalidate_layout();
                shell.request_redraw();
            }
        }
        self.base.as_widget_mut().update(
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
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.base.as_widget().mouse_interaction(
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
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        let shown = tree.state.downcast_ref::<State>().shown(self.pinned);
        let Tree {
            state, children, ..
        } = tree;
        let (base_tree, bar_tree) = children.split_at_mut(1);
        let base = self.base.as_widget_mut().overlay(
            &mut base_tree[0],
            layout,
            renderer,
            viewport,
            translation,
        );
        if !shown {
            return base;
        }
        let bar = overlay::Element::new(Box::new(BarOverlay {
            bar: &mut self.bar,
            tree: &mut bar_tree[0],
            state: state.downcast_mut::<State>(),
            anchor: layout.bounds() + translation,
            viewport: *viewport,
        }));
        Some(match base {
            Some(base) => overlay::Group::with_children(vec![base, bar]).overlay(),
            None => bar,
        })
    }
}

/// The bar, laid out at its own size next to the base's top right corner.
struct BarOverlay<'a, 'b, M> {
    bar: &'b mut Element<'a, M>,
    tree: &'b mut Tree,
    state: &'b mut State,
    /// The base's absolute bounds.
    anchor: Rectangle,
    /// The visible area of the scrollable the base is in.
    viewport: Rectangle,
}

impl<M> overlay::Overlay<M, Theme, Renderer> for BarOverlay<'_, '_, M> {
    fn layout(&mut self, renderer: &Renderer, bounds: Size) -> layout::Node {
        let limits = layout::Limits::new(Size::ZERO, Size::new(bounds.width, f32::INFINITY));
        let node = self
            .bar
            .as_widget_mut()
            .layout(self.tree, renderer, &limits);
        let position = place(self.anchor, node.size(), self.viewport, bounds);
        node.move_to(position)
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        self.bar.as_widget().draw(
            &*self.tree,
            renderer,
            theme,
            style,
            layout,
            cursor,
            &layout.bounds(),
        );
    }

    fn operate(&mut self, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        self.bar
            .as_widget_mut()
            .operate(self.tree, layout, renderer, operation);
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
    ) {
        if let Event::Mouse(_) = event {
            let over = cursor.is_over(layout.bounds());
            if over != self.state.over_bar {
                self.state.over_bar = over;
                shell.invalidate_layout();
                shell.request_redraw();
            }
        }
        match event {
            Event::Mouse(mouse::Event::WheelScrolled { .. }) => {
                self.state.wheel = cursor.is_over(layout.bounds());
            }
            // A frame comes on its own, after the events before it.
            Event::Window(window::Event::RedrawRequested(_)) => self.state.wheel = false,
            _ => {}
        }
        self.bar.as_widget_mut().update(
            self.tree,
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            &layout.bounds(),
        );
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        // The runtime asks after the overlays saw the events, and gives the widgets below no pointer
        // unless this is `None`: a scrollable ignores the wheel without one.
        if self.state.wheel || !cursor.is_over(layout.bounds()) {
            return mouse::Interaction::None;
        }
        // Not `None` over the bar: the runtime then hides the cursor from the rows below it.
        match self.bar.as_widget().mouse_interaction(
            &*self.tree,
            layout,
            cursor,
            &layout.bounds(),
            renderer,
        ) {
            mouse::Interaction::None => mouse::Interaction::Idle,
            interaction => interaction,
        }
    }

    fn overlay<'c>(
        &'c mut self,
        layout: Layout<'c>,
        renderer: &Renderer,
    ) -> Option<overlay::Element<'c, M, Theme, Renderer>> {
        let viewport = layout.bounds();
        self.bar
            .as_widget_mut()
            .overlay(self.tree, layout, renderer, &viewport, Vector::ZERO)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Size = Size::new(1000.0, 800.0);

    fn viewport() -> Rectangle {
        Rectangle::new(iced::Point::new(0.0, 100.0), Size::new(1000.0, 600.0))
    }

    #[test]
    fn place_centres_the_bar_on_the_top_edge_at_the_right() {
        let base = Rectangle::new(iced::Point::new(200.0, 300.0), Size::new(600.0, 26.0));
        let at = place(base, Size::new(300.0, 40.0), viewport(), WINDOW);
        assert_eq!(at, iced::Point::new(800.0 - 300.0 - RIGHT_INSET, 280.0));
    }

    #[test]
    fn place_keeps_the_bar_below_the_viewport_top() {
        let base = Rectangle::new(iced::Point::new(0.0, 105.0), Size::new(600.0, 26.0));
        let at = place(base, Size::new(300.0, 40.0), viewport(), WINDOW);
        assert_eq!(at.y, 100.0);
    }

    #[test]
    fn place_never_goes_left_of_the_window() {
        let base = Rectangle::new(iced::Point::new(0.0, 300.0), Size::new(100.0, 26.0));
        let at = place(base, Size::new(300.0, 40.0), viewport(), WINDOW);
        assert_eq!(at.x, 0.0);
    }

    #[test]
    fn the_wheel_over_the_bar_scrolls_the_list_below() {
        use iced::widget::{button, column, scrollable, space};

        // A row at 100..126 px, its bar over it at 80..120 px.
        let bar = button(space().width(100.0).height(40.0))
            .padding(0)
            .on_press(None);
        let row = overhang(space().width(Length::Fill).height(26.0), bar, false);
        let list = scrollable(column![space().height(100.0), row, space().height(3000.0)])
            .height(400.0)
            .on_scroll(|viewport| Some(viewport.absolute_offset().y));
        let mut sim: iced_test::Simulator<'_, Option<f32>> = iced_test::simulator(list);
        for position in [
            iced::Point::new(950.0, 122.0),
            iced::Point::new(950.0, 90.0),
        ] {
            sim.point_at(position);
            let _ = sim.simulate([Event::Mouse(mouse::Event::CursorMoved { position })]);
        }
        // A click there is the bar's.
        let _ = sim.simulate(iced_test::simulator::click());
        let _ = sim.simulate([Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x: 0.0, y: -10.0 },
        })]);
        let messages: Vec<_> = sim.into_messages().collect();
        assert_eq!(messages, [None, Some(10.0)]);
    }

    #[test]
    fn shown_while_pinned_or_pointed_at() {
        let mut state = State::default();
        assert!(!state.shown(false));
        assert!(state.shown(true));
        state.over_bar = true;
        assert!(state.shown(false));
    }
}
