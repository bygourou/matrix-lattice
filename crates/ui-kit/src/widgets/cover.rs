//! The root of the window for the app lock (17.12): the app, and what may cover it.
//!
//! While covered, the content is kept but nothing of it gets out: it is not laid out, not drawn,
//! and it gets no event, no operation (focus, the UI dump) and no overlay (menus, tooltips). Its
//! widget tree is still kept up to date, so its scroll positions, texts and cursors are there when
//! the cover goes.
//!
//! It also watches the input for the idle time. The app cannot do it with a subscription: each
//! mouse move would be a message, and rebuild the view.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::Operation;
use iced::advanced::widget::tree::Tree;
use iced::advanced::{Clipboard, Shell, Widget, mouse, overlay, renderer};
use iced::{Element, Event, Length, Rectangle, Size, Theme, Vector, keyboard, window};

/// How far back the wall clock may go when it is only being adjusted.
const CLOCK_DRIFT: Duration = Duration::from_secs(60);
/// Longer than every idle limit, and shorter than "never" (`Duration::MAX`).
const FAR: Duration = Duration::from_secs(u32::MAX as u64);

/// When the user last gave input. Shared by the app and its view.
#[derive(Clone, Debug)]
pub struct Activity(Arc<Mutex<(Instant, SystemTime)>>);

impl Default for Activity {
    fn default() -> Self {
        Self(Arc::new(Mutex::new((Instant::now(), SystemTime::now()))))
    }
}

impl Activity {
    /// Records input now.
    pub fn touch(&self) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) =
            (Instant::now(), SystemTime::now());
    }

    /// How long ago the last input was. The monotonic clock stops while the machine sleeps on
    /// Linux and macOS, so the wall clock is read too; the longer of the two counts, so setting
    /// the wall clock back does not make the idle time shorter than what the other one saw. A wall
    /// clock that went far back may hide a sleep: it counts as a very long time.
    pub fn idle(&self) -> Duration {
        let (at, wall) = *self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let wall = match wall.elapsed() {
            Ok(elapsed) => elapsed,
            Err(back) if back.duration() > CLOCK_DRIFT => FAR,
            Err(_) => Duration::ZERO,
        };
        at.elapsed().max(wall)
    }

    /// Moves the last input back by `by`.
    #[cfg(any(test, feature = "test-util"))]
    pub fn age(&self, by: Duration) {
        let mut last = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        last.1 -= by;
    }
}

/// The idle watch of a [`cover`].
pub struct Watch<M> {
    /// Where the input is recorded.
    pub activity: Activity,
    /// The idle time that is too long.
    pub limit: Duration,
    /// Sent when input comes after too long an idle time (the machine slept): the input is then
    /// not recorded, so that it does not hide the idle time.
    pub expired: M,
}

/// `content`, covered by `over` when there is one, with the input watched by `watch`.
pub fn cover<'a, M: Clone + 'a>(
    content: impl Into<Element<'a, M>>,
    over: Option<Element<'a, M>>,
    watch: Option<Watch<M>>,
) -> Element<'a, M> {
    Element::new(Cover {
        covered: over.is_some(),
        children: [
            content.into(),
            over.unwrap_or_else(|| iced::widget::Space::new().into()),
        ],
        watch,
    })
}

struct Cover<'a, M> {
    /// The content, then the cover (a void element when there is none).
    children: [Element<'a, M>; 2],
    covered: bool,
    watch: Option<Watch<M>>,
}

impl<M> Cover<'_, M> {
    /// The index of the child in use.
    fn shown(&self) -> usize {
        usize::from(self.covered)
    }
}

/// Whether `event` is input of the user.
fn is_input(event: &Event) -> bool {
    match event {
        Event::Keyboard(event) => matches!(event, keyboard::Event::KeyPressed { .. }),
        Event::Mouse(event) => !matches!(event, mouse::Event::CursorLeft),
        Event::Touch(_) => true,
        Event::Window(event) => matches!(event, window::Event::Focused),
        _ => false,
    }
}

impl<M: Clone> Widget<M, Theme, iced::Renderer> for Cover<'_, M> {
    fn children(&self) -> Vec<Tree> {
        self.children.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.children);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let shown = self.shown();
        let node = self.children[shown].as_widget_mut().layout(
            &mut tree.children[shown],
            renderer,
            limits,
        );
        layout::Node::with_children(limits.max(), vec![node])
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
        let shown = self.shown();
        if let Some(layout) = layout.children().next() {
            self.children[shown].as_widget().draw(
                &tree.children[shown],
                renderer,
                theme,
                style,
                layout,
                cursor,
                viewport,
            );
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        let shown = self.shown();
        if let Some(layout) = layout.children().next() {
            self.children[shown].as_widget_mut().operate(
                &mut tree.children[shown],
                layout,
                renderer,
                operation,
            );
        }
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
        if let Some(watch) = &self.watch
            && is_input(event)
        {
            if watch.activity.idle() >= watch.limit {
                // The content does not get this input: it is about to be covered.
                shell.publish(watch.expired.clone());
                shell.capture_event();
                return;
            }
            watch.activity.touch();
        }
        let shown = self.shown();
        if let Some(layout) = layout.children().next() {
            self.children[shown].as_widget_mut().update(
                &mut tree.children[shown],
                event,
                layout,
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
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let shown = self.shown();
        layout
            .children()
            .next()
            .map_or_else(Default::default, |layout| {
                self.children[shown].as_widget().mouse_interaction(
                    &tree.children[shown],
                    layout,
                    cursor,
                    viewport,
                    renderer,
                )
            })
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, iced::Renderer>> {
        let shown = self.shown();
        self.children[shown].as_widget_mut().overlay(
            &mut tree.children[shown],
            layout.children().next()?,
            renderer,
            viewport,
            translation,
        )
    }
}

#[cfg(test)]
mod tests {
    use iced::widget::{column, text, text_input};
    use iced_test::simulator;

    use super::*;

    fn page<'a>(covered: bool) -> Element<'a, String> {
        cover(
            column![
                text("Secret room"),
                text_input("", "draft").on_input(|text| text)
            ],
            covered.then(|| text("Locked").into()),
            None,
        )
    }

    #[test]
    fn the_covered_content_is_not_there_for_operations() {
        let mut open = simulator(page(false));
        assert!(open.find("Secret room").is_ok());
        assert!(open.find("Locked").is_err());
        let mut locked = simulator(page(true));
        assert!(locked.find("Secret room").is_err());
        assert!(locked.find("Locked").is_ok());
    }

    #[test]
    fn the_covered_content_gets_no_input() {
        let mut open = simulator(page(false));
        let _ = open.click(iced::Point::new(20.0, 30.0));
        let _ = open.typewrite("x");
        assert!(open.into_messages().next().is_some());
        let mut locked = simulator(page(true));
        let _ = locked.click(iced::Point::new(20.0, 30.0));
        let _ = locked.typewrite("x");
        assert!(locked.into_messages().next().is_none());
    }

    #[test]
    fn the_tree_of_the_content_outlives_the_cover() {
        let first = page(false);
        let mut tree = Tree::new(&first);
        let tag = tree.children[0].children[1].tag;
        tree.children[0].children[1]
            .state
            .downcast_mut::<text_input::State<<iced::Renderer as iced::advanced::text::Renderer>::Paragraph>>()
            .focus();
        for covered in [true, false] {
            tree.diff(page(covered));
        }
        let field = &tree.children[0].children[1];
        assert_eq!(field.tag, tag);
        assert!(
            field
                .state
                .downcast_ref::<text_input::State<<iced::Renderer as iced::advanced::text::Renderer>::Paragraph>>()
                .is_focused()
        );
    }

    #[test]
    fn a_wall_clock_set_far_back_does_not_hide_a_sleep() {
        let activity = Activity::default();
        activity.0.lock().unwrap().1 += Duration::from_secs(10);
        assert!(activity.idle() < Duration::from_secs(5), "a small drift");
        activity.0.lock().unwrap().1 += Duration::from_secs(3600);
        assert!(activity.idle() > Duration::from_secs(3600));
        assert!(activity.idle() < Duration::MAX, "never stays never");
    }

    #[test]
    fn input_after_a_sleep_reports_the_idle_time_instead_of_hiding_it() {
        let limit = Duration::from_secs(60);
        let page = |activity: &Activity| -> Element<'_, String> {
            cover(
                text_input("", "draft").on_input(|text| text),
                None,
                Some(Watch {
                    activity: activity.clone(),
                    limit,
                    expired: "expired".to_owned(),
                }),
            )
        };
        let activity = Activity::default();
        activity.age(Duration::from_secs(30));
        let mut ui = simulator(page(&activity));
        let _ = ui.click(iced::Point::new(5.0, 5.0));
        assert!(ui.into_messages().all(|message| message != "expired"));
        assert!(
            activity.idle() < Duration::from_secs(5),
            "input is recorded"
        );

        activity.age(Duration::from_secs(90));
        let mut ui = simulator(page(&activity));
        let _ = ui.click(iced::Point::new(5.0, 5.0));
        assert!(ui.into_messages().any(|message| message == "expired"));
        assert!(activity.idle() >= limit, "the idle time is still there");
    }
}
