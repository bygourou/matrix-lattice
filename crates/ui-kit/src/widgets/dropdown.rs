//! Dropdown (W5.3b): a field that opens a list of options. Colours come from the tokens
//! active when the dropdown is built.
//!
//! iced 0.14 has no disabled pick list: the dropdown always opens.
//!
//! Not keyboard reachable in iced 0.14: known gap, tracked in plan W5 5.13.

use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::keyboard::{self, Key, key::Named};
use iced::overlay::menu;
use iced::widget::pick_list::{PickList, Status, Style};
use iced::{
    Background, Border, Element, Event, Length, Rectangle, Renderer, Shadow, Size, Theme, Vector,
};

#[cfg(test)]
use std::cell::RefCell;
#[cfg(test)]
use std::rc::Rc;

use crate::theme::{self, Tokens};

/// Width of the field's and the menu's border, in px.
const BORDER_WIDTH: f32 = 1.0;

/// A dropdown over `options`, showing `selected` or `placeholder` when nothing is selected.
/// Choosing an option sends `on_select` with it.
pub fn dropdown<'a, M, T>(
    options: Vec<T>,
    selected: Option<T>,
    placeholder: &str,
    on_select: impl Fn(T) -> M + 'a,
) -> Element<'a, M>
where
    M: Clone + 'a,
    T: ToString + PartialEq + Clone + 'a,
{
    let tokens = theme::active();
    let size = tokens.font.size_root;
    let padding = [tokens.space.x2, tokens.space.x3];
    let style_tokens = tokens.clone();
    let menu_tokens = tokens.clone();
    let pick = PickList::new(options, selected, on_select)
        .placeholder(placeholder.to_owned())
        .text_size(size)
        .font(theme::fonts::text_font())
        .padding(padding)
        .style(move |_, status| style_colours(&style_tokens, status))
        .menu_style(move |_| menu_colours(&menu_tokens));
    capture_escape(pick.into(), false)
}

/// Wraps `content` so that an Escape nothing else used is captured. iced's pick list and the
/// emoji picker ignore Escape, so the app's Escape shortcut (which only sees events nobody
/// captured) would close the dialog that holds them. With `on_base`, the content captures
/// on its own; otherwise only the overlays it opens do, so a closed dropdown leaves Escape
/// to the dialog.
pub(crate) fn capture_escape<'a, M: 'a>(content: Element<'a, M>, on_base: bool) -> Element<'a, M> {
    Element::new(EscapeCapture { content, on_base })
}

/// Transparent wrapper: it lays out, draws and routes events exactly like `content`.
struct EscapeCapture<'a, M> {
    content: Element<'a, M>,
    on_base: bool,
}

impl<'a, M: 'a> Widget<M, Theme, Renderer> for EscapeCapture<'a, M> {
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
        if self.on_base {
            capture_unused_escape(event, shell);
        }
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
        let inner =
            self.content
                .as_widget_mut()
                .overlay(tree, layout, renderer, viewport, translation)?;
        Some(overlay::Element::new(Box::new(EscapeOverlay {
            content: inner,
        })))
    }
}

/// The overlay of `EscapeCapture`: the content's overlay, with the unused Escape captured.
struct EscapeOverlay<'a, M> {
    content: overlay::Element<'a, M, Theme, Renderer>,
}

impl<M> overlay::Overlay<M, Theme, Renderer> for EscapeOverlay<'_, M> {
    fn layout(&mut self, renderer: &Renderer, bounds: Size) -> layout::Node {
        self.content.as_overlay_mut().layout(renderer, bounds)
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        self.content
            .as_overlay()
            .draw(renderer, theme, style, layout, cursor);
    }

    fn operate(&mut self, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        self.content
            .as_overlay_mut()
            .operate(layout, renderer, operation);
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
        self.content
            .as_overlay_mut()
            .update(event, layout, cursor, renderer, clipboard, shell);
        capture_unused_escape(event, shell);
        // A menu's own gaps take the pointer too, as the panel of a popover does.
        let pointer = match event {
            Event::Mouse(_) => cursor.is_over(layout.bounds()),
            Event::Touch(_) => true,
            _ => false,
        };
        if pointer && !shell.is_event_captured() {
            shell.capture_event();
        }
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let interaction = self
            .content
            .as_overlay()
            .mouse_interaction(layout, cursor, renderer);
        if interaction == mouse::Interaction::None && cursor.is_over(layout.bounds()) {
            mouse::Interaction::Idle
        } else {
            interaction
        }
    }

    fn overlay<'b>(
        &'b mut self,
        layout: Layout<'b>,
        renderer: &Renderer,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        self.content.as_overlay_mut().overlay(layout, renderer)
    }

    fn index(&self) -> f32 {
        self.content.as_overlay().index()
    }
}

/// Captures an Escape press that no widget has used yet.
fn capture_unused_escape<M>(event: &Event, shell: &mut Shell<'_, M>) {
    if is_escape_press(event) && !shell.is_event_captured() {
        shell.capture_event();
    }
}

fn is_escape_press(event: &Event) -> bool {
    matches!(
        event,
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Named(Named::Escape),
            ..
        })
    )
}

/// Test probe: forwards everything to `content` and records, for each Escape that reaches
/// its base, whether it was captured once `content` has handled it. An Escape captured by an
/// overlay never reaches the base, so it records nothing.
#[cfg(test)]
pub(crate) struct EscapeSpy<'a, M> {
    content: Element<'a, M>,
    seen: Rc<RefCell<Vec<bool>>>,
}

#[cfg(test)]
impl<'a, M: 'a> EscapeSpy<'a, M> {
    pub(crate) fn wrap(content: Element<'a, M>) -> (Element<'a, M>, Rc<RefCell<Vec<bool>>>) {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let spy = Element::new(EscapeSpy {
            content,
            seen: Rc::clone(&seen),
        });
        (spy, seen)
    }
}

#[cfg(test)]
impl<'a, M: 'a> Widget<M, Theme, Renderer> for EscapeSpy<'a, M> {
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
        if is_escape_press(event) {
            self.seen.borrow_mut().push(shell.is_event_captured());
        }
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

/// The iced style of the field in `status`: the border changes with the pointer and while
/// the list is open.
pub fn style_colours(tokens: &Tokens, status: Status) -> Style {
    let colours = &tokens.colors;
    let border = match status {
        Status::Active => colours.border_interactive_secondary,
        Status::Hovered => colours.border_interactive_hovered,
        Status::Opened { .. } => colours.border_interactive_primary,
    };
    Style {
        text_color: colours.text_primary,
        placeholder_color: colours.text_secondary,
        handle_color: colours.text_secondary,
        background: Background::Color(colours.bg_canvas_default),
        border: Border {
            color: border,
            width: BORDER_WIDTH,
            radius: tokens.radius.sm.into(),
        },
    }
}

/// The iced style of the open list: opaque canvas fill, the option under the pointer is shaded.
fn menu_colours(tokens: &Tokens) -> menu::Style {
    let colours = &tokens.colors;
    menu::Style {
        background: Background::Color(tokens.opaque_canvas()),
        border: Border {
            color: colours.border_interactive_secondary,
            width: BORDER_WIDTH,
            radius: tokens.radius.sm.into(),
        },
        text_color: colours.text_primary,
        selected_text_color: colours.text_primary,
        selected_background: Background::Color(colours.bg_subtle_secondary),
        shadow: Shadow::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::widget::container;

    #[test]
    fn dropdown_opened_differs_from_closed() {
        let tokens = Tokens::light();
        let closed = style_colours(&tokens, Status::Active);
        let opened = style_colours(&tokens, Status::Opened { is_hovered: false });
        assert_eq!(
            closed.border.color,
            tokens.colors.border_interactive_secondary
        );
        assert_eq!(
            opened.border.color,
            tokens.colors.border_interactive_primary
        );
        assert_ne!(closed.border.color, opened.border.color);
    }

    #[test]
    fn dropdown_hovered_uses_hovered_border() {
        let tokens = Tokens::light();
        let hovered = style_colours(&tokens, Status::Hovered);
        assert_eq!(
            hovered.border.color,
            tokens.colors.border_interactive_hovered
        );
        assert_eq!(hovered.text_color, tokens.colors.text_primary);
    }

    #[derive(Debug, Clone, PartialEq)]
    enum Msg {
        Pick(&'static str),
    }

    /// A dropdown of two options inside a container with an id (the click target), under a spy.
    fn spied_dropdown() -> (Element<'static, Msg>, Rc<RefCell<Vec<bool>>>) {
        let field: Element<'static, Msg> =
            container(dropdown(vec!["one", "two"], None, "pick", Msg::Pick))
                .id("dropdown-test")
                .into();
        EscapeSpy::wrap(field)
    }

    #[test]
    fn escape_with_a_closed_dropdown_reaches_the_dialog() {
        let (element, seen) = spied_dropdown();
        let mut sim = iced_test::simulator(element);
        let _ = sim.tap_key(Key::Named(Named::Escape));
        assert_eq!(*seen.borrow(), vec![false]);
    }

    #[test]
    fn escape_with_an_open_dropdown_is_captured_by_its_menu() {
        let (element, seen) = spied_dropdown();
        let mut sim = iced_test::simulator(element);
        sim.click(iced_test::selector::id("dropdown-test"))
            .expect("the dropdown is found");
        // The menu has no operate, so the simulator cannot find its options. If the click had
        // not opened it, the Escape would reach the base and be recorded: nothing recorded
        // means the open menu took it.
        let _ = sim.tap_key(Key::Named(Named::Escape));
        assert!(
            seen.borrow().is_empty(),
            "the base saw the Escape: {:?}",
            seen.borrow()
        );
    }
}
