//! A drop shadow for a surface, drawn only where the renderer can draw it correctly.
//!
//! `iced_tiny_skia` (the software renderer) paints a quad's shadow into a pixmap larger than the
//! quad, with no clip mask (`engine.rs`, `draw_quad`), while its damage tracking only repaints the
//! quad's own bounds (`layer.rs`, `Layer::damage`). Any redraw inside a shadowed surface (a hover
//! on a button of the auth card) therefore blends the shadow again over pixels that are not
//! cleared, and the surface turns grey with a white glow around it. The GPU renderer has no such
//! problem. So the shadow is drawn as its own quad under the content on the GPU renderer, and
//! left out on the software one, where a surface keeps its border and fill.

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::Quad;
use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{Clipboard, Shell, Widget, mouse, overlay, renderer};
use iced::border::Radius;
use iced::{
    Border, Color, Element, Event, Length, Rectangle, Renderer, Shadow, Size, Theme, Vector,
};

/// `content` with `shadow` under it, the corners of the shadow rounded by `radius`.
pub fn shadowed<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    shadow: Shadow,
    radius: impl Into<Radius>,
) -> Element<'a, M> {
    Element::new(Shadowed {
        content: content.into(),
        shadow,
        radius: radius.into(),
    })
}

/// Whether `renderer` is the software one (tiny-skia), whether chosen or fallen back to.
fn is_software(renderer: &Renderer) -> bool {
    matches!(renderer, Renderer::Secondary(_))
}

struct Shadowed<'a, M> {
    content: Element<'a, M>,
    shadow: Shadow,
    radius: Radius,
}

impl<'a, M: 'a> Widget<M, Theme, Renderer> for Shadowed<'a, M> {
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(self.content.as_widget())]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[self.content.as_widget()]);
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
        let child = self
            .content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);
        layout::Node::with_children(child.size(), vec![child])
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
        if !is_software(renderer) {
            renderer::Renderer::fill_quad(
                renderer,
                Quad {
                    bounds: layout.bounds(),
                    border: Border {
                        radius: self.radius,
                        ..Border::default()
                    },
                    shadow: self.shadow,
                    snap: false,
                },
                Color::TRANSPARENT,
            );
        }
        if let Some(child) = layout.children().next() {
            self.content.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                child,
                cursor,
                viewport,
            );
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        if let Some(child) = layout.children().next() {
            self.content
                .as_widget_mut()
                .operate(&mut tree.children[0], child, renderer, operation);
        }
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
        if let Some(child) = layout.children().next() {
            self.content.as_widget_mut().update(
                &mut tree.children[0],
                event,
                child,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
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
        match layout.children().next() {
            Some(child) => self.content.as_widget().mouse_interaction(
                &tree.children[0],
                child,
                cursor,
                viewport,
                renderer,
            ),
            None => mouse::Interaction::None,
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        let child = layout.children().next()?;
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            child,
            renderer,
            viewport,
            translation,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::advanced::renderer::Headless;

    #[test]
    fn the_software_renderer_is_detected() {
        let renderer = iced::futures::executor::block_on(Renderer::new(
            iced::Font::DEFAULT,
            iced::Pixels(16.0),
            Some("tiny-skia"),
        ));
        assert!(renderer.is_some_and(|r| is_software(&r)));
    }
}
