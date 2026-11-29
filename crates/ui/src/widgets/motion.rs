//! Motion (W11 checklist, section 4): state changes animate briefly, in 120-200 ms, and never
//! block input.
//!
//! - [`appear`] slides its content up into place the first time it is drawn. [`backdrop`] paints
//!   a colour behind its content that fades in with the same timing: the scrim of a modal.
//! - [`hover_bg`] paints a rounded background behind its content that fades from the rest
//!   colour to the hovered one when the pointer comes in or goes out.
//!
//! An animation only changes what is drawn. Layout, events and hit testing belong to the content,
//! unchanged. The start of an animation lives in the widget tree, so it plays once per mount, not
//! on every rebuild, and each animation asks for its next frames while it runs.
//!
//! Reduced motion ([`set_reduced_motion`]): every animation jumps to its end state.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad, Renderer as _};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Shell, Widget, mouse, overlay};
use iced::{Border, Color, Element, Event, Length, Rectangle, Size, Theme, Vector, window};

type Renderer = iced::Renderer;

/// How far an [`appear`] starts below its place, in logical pixels.
pub const APPEAR_OFFSET: f32 = 8.0;

/// How long an [`appear`] and a [`backdrop`] take.
pub const APPEAR_DURATION: Duration = Duration::from_millis(160);

/// How long a [`hover_bg`] takes to change colour.
pub const HOVER_DURATION: Duration = Duration::from_millis(120);

/// Whether reduced motion is on. Nothing sets it yet: the settings carry no such choice.
static REDUCED: AtomicBool = AtomicBool::new(false);

/// Turns reduced motion on or off. While it is on, every animation jumps to its end state.
pub fn set_reduced_motion(on: bool) {
    REDUCED.store(on, Ordering::Relaxed);
}

/// Whether reduced motion is on.
pub fn reduced_motion() -> bool {
    REDUCED.load(Ordering::Relaxed)
}

/// How far an animation of `duration` is `elapsed` after it started, from 0 to 1, on an ease-out
/// curve. With reduced motion, or without a duration, it is at its end at once.
pub fn progress(elapsed: Duration, duration: Duration, reduced: bool) -> f32 {
    if reduced || duration.is_zero() {
        return 1.0;
    }
    let t = (elapsed.as_secs_f32() / duration.as_secs_f32()).clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// The progress at `now` of an animation that started at `started`. Before it starts (`None`) it
/// is at its beginning, or at its end with reduced motion.
pub fn progress_since(
    started: Option<Instant>,
    now: Instant,
    duration: Duration,
    reduced: bool,
) -> f32 {
    match started {
        Some(at) => progress(now.saturating_duration_since(at), duration, reduced),
        None if reduced => 1.0,
        None => 0.0,
    }
}

/// Whether an animation that started at `started` is still moving at `now`.
pub fn is_running(
    started: Option<Instant>,
    now: Instant,
    duration: Duration,
    reduced: bool,
) -> bool {
    !reduced && started.is_some_and(|at| now.saturating_duration_since(at) < duration)
}

/// `from` moved `t` of the way to `to`. A colour that is transparent at one end takes the hue of
/// the other, so the fade does not pass through black.
pub fn mix(from: Color, to: Color, t: f32) -> Color {
    if from.a <= 0.0 {
        return Color { a: to.a * t, ..to };
    }
    if to.a <= 0.0 {
        return Color {
            a: from.a * (1.0 - t),
            ..from
        };
    }
    Color {
        r: from.r + (to.r - from.r) * t,
        g: from.g + (to.g - from.g) * t,
        b: from.b + (to.b - from.b) * t,
        a: from.a + (to.a - from.a) * t,
    }
}

/// `content`, which slides up into place from [`APPEAR_OFFSET`] below over [`APPEAR_DURATION`]
/// the first time it is drawn.
pub fn appear<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    appear_from(content, APPEAR_OFFSET, APPEAR_DURATION)
}

/// [`appear`] with its own offset (px, below its place) and duration.
pub fn appear_from<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    offset: f32,
    duration: Duration,
) -> Element<'a, M> {
    Element::new(Appear {
        content: content.into(),
        offset,
        duration,
        backdrop: None,
    })
}

/// `content` on a backdrop of `colour`, which fades in over [`APPEAR_DURATION`] the first time it
/// is drawn. The alpha of `colour` follows the progress; the content is drawn over it, unmoved.
pub fn backdrop<'a, M: 'a>(content: impl Into<Element<'a, M>>, colour: Color) -> Element<'a, M> {
    Element::new(Appear {
        content: content.into(),
        offset: 0.0,
        duration: APPEAR_DURATION,
        backdrop: Some(colour),
    })
}

struct Appear<'a, M> {
    content: Element<'a, M>,
    offset: f32,
    duration: Duration,
    backdrop: Option<Color>,
}

/// When the animation started: the first frame the widget was redrawn in.
#[derive(Debug, Default)]
struct AppearState {
    started: Option<Instant>,
    /// The time of the last frame, which the next draw paints.
    frame: Option<Instant>,
}

impl<M> Appear<'_, M> {
    /// The progress to draw now, from the start kept in `tree`.
    fn progress(&self, tree: &Tree) -> f32 {
        let state = tree.state.downcast_ref::<AppearState>();
        progress_since(
            state.started,
            state.frame.unwrap_or_else(Instant::now),
            self.duration,
            reduced_motion(),
        )
    }
}

impl<'a, M: 'a> Widget<M, Theme, Renderer> for Appear<'a, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<AppearState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(AppearState::default())
    }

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
        self.content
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
        let progress = self.progress(tree);
        if let Some(colour) = self.backdrop {
            renderer.fill_quad(
                Quad {
                    bounds: layout.bounds(),
                    ..Quad::default()
                },
                Color {
                    a: colour.a * progress,
                    ..colour
                },
            );
        }
        let content = self.content.as_widget();
        let child = &tree.children[0];
        let gap = self.offset * (1.0 - progress);
        if gap <= 0.0 {
            content.draw(child, renderer, theme, style, layout, cursor, viewport);
        } else {
            renderer.with_translation(Vector::new(0.0, gap), |renderer| {
                content.draw(child, renderer, theme, style, layout, cursor, viewport);
            });
        }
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
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            let state = tree.state.downcast_mut::<AppearState>();
            state.frame = Some(*now);
            let started = *state.started.get_or_insert(*now);
            if is_running(Some(started), *now, self.duration, reduced_motion()) {
                shell.request_redraw();
            }
        }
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
        renderer: &Renderer,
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
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        // The overlays of the content follow it while it slides in.
        let gap = self.offset * (1.0 - self.progress(tree));
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation + Vector::new(0.0, gap),
        )
    }
}

/// `content` on a rounded background that is `rest` at rest and fades to `hovered` while the
/// pointer is on it ([`HOVER_DURATION`]). The content gets every event as it is.
pub fn hover_bg<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    rest: Color,
    hovered: Color,
    radius: f32,
) -> Element<'a, M> {
    Element::new(HoverBg {
        content: content.into(),
        rest,
        hovered,
        radius,
    })
}

struct HoverBg<'a, M> {
    content: Element<'a, M>,
    rest: Color,
    hovered: Color,
    radius: f32,
}

/// Where the pointer is, and when it last came in or went out.
#[derive(Debug, Default)]
struct HoverState {
    hovered: bool,
    /// The blend when the pointer last came in or went out (0 at rest, 1 hovered).
    from: f32,
    /// When the pointer last came in or went out; `None` before any change.
    changed: Option<Instant>,
    /// The time of the last frame (`RedrawRequested`), which the next draw paints; `None`
    /// before the first frame.
    frame: Option<Instant>,
}

impl HoverState {
    /// The blend at `now`: 0 is the rest colour, 1 the hovered one.
    fn blend(&self, now: Instant) -> f32 {
        blend_at(self.from, self.hovered, self.changed, now, reduced_motion())
    }

    /// Records whether the pointer is on the widget at `now`. Returns whether that changed.
    fn set_hovered(&mut self, hovered: bool, now: Instant) -> bool {
        if hovered == self.hovered {
            return false;
        }
        self.from = self.blend(now);
        self.hovered = hovered;
        self.changed = Some(now);
        true
    }

    /// Whether the colour is still moving at `now`.
    fn is_running(&self, now: Instant) -> bool {
        is_running(self.changed, now, HOVER_DURATION, reduced_motion())
    }
}

/// The blend at `now` of a hover that was at `from` when it changed at `changed` to `hovered`.
fn blend_at(
    from: f32,
    hovered: bool,
    changed: Option<Instant>,
    now: Instant,
    reduced: bool,
) -> f32 {
    let to = if hovered { 1.0 } else { 0.0 };
    let t = progress_since(changed, now, HOVER_DURATION, reduced);
    from + (to - from) * t
}

impl<'a, M: 'a> Widget<M, Theme, Renderer> for HoverBg<'a, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<HoverState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(HoverState::default())
    }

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
        self.content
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
        let state = tree.state.downcast_ref::<HoverState>();
        let blend = state.blend(state.frame.unwrap_or_else(Instant::now));
        let colour = mix(self.rest, self.hovered, blend);
        if colour.a > 0.0 {
            renderer.fill_quad(
                Quad {
                    bounds: layout.bounds(),
                    border: Border {
                        radius: self.radius.into(),
                        ..Border::default()
                    },
                    ..Quad::default()
                },
                colour,
            );
        }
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
        renderer: &Renderer,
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
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        if let Event::Mouse(_) | Event::Window(window::Event::RedrawRequested(_)) = event {
            let state = tree.state.downcast_mut::<HoverState>();
            // A frame carries its own time, which the draw that follows paints; a pointer event
            // happens now, and never moves the clock back.
            let now = match event {
                Event::Window(window::Event::RedrawRequested(at)) => {
                    state.frame = Some(*at);
                    *at
                }
                _ => state
                    .frame
                    .map_or_else(Instant::now, |frame| frame.max(Instant::now())),
            };
            if state.set_hovered(cursor.is_over(layout.bounds()), now) || state.is_running(now) {
                shell.request_redraw();
            }
        }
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
        renderer: &Renderer,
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
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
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
    use crate::theme::fonts::text;

    use super::*;
    use crate::theme::Tokens;

    fn ms(millis: u64) -> Duration {
        Duration::from_millis(millis)
    }

    fn assert_close(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 1e-5,
            "{actual} is not {expected}"
        );
    }

    #[test]
    fn progress_starts_at_zero_and_ends_at_one() {
        assert_eq!(progress(Duration::ZERO, APPEAR_DURATION, false), 0.0);
        assert_eq!(progress(APPEAR_DURATION, APPEAR_DURATION, false), 1.0);
        assert_eq!(progress(ms(999), APPEAR_DURATION, false), 1.0);
    }

    #[test]
    fn progress_is_ease_out_halfway_through() {
        // Half the time gives 7/8 of the way: the curve leaves its start fast.
        assert_close(progress(ms(80), APPEAR_DURATION, false), 0.875);
    }

    #[test]
    fn reduced_motion_is_at_its_end_at_once() {
        let now = Instant::now();
        assert_eq!(progress(Duration::ZERO, APPEAR_DURATION, true), 1.0);
        assert_eq!(progress_since(None, now, APPEAR_DURATION, true), 1.0);
        assert_eq!(progress_since(Some(now), now, APPEAR_DURATION, true), 1.0);
        assert!(!is_running(Some(now), now, APPEAR_DURATION, true));
        assert_eq!(blend_at(0.0, true, Some(now), now, true), 1.0);
        assert_eq!(blend_at(1.0, false, Some(now), now, true), 0.0);
    }

    #[test]
    fn appear_waits_for_its_start_then_runs_for_its_duration() {
        let t0 = Instant::now();
        assert_eq!(progress_since(None, t0, APPEAR_DURATION, false), 0.0);
        assert_eq!(
            progress_since(Some(t0), t0, APPEAR_DURATION, false),
            0.0,
            "at its beginning on the frame it starts"
        );
        assert!(is_running(Some(t0), t0 + ms(10), APPEAR_DURATION, false));
        assert!(!is_running(
            Some(t0),
            t0 + APPEAR_DURATION,
            APPEAR_DURATION,
            false
        ));
        assert!(!is_running(None, t0, APPEAR_DURATION, false));
        assert_eq!(
            progress_since(Some(t0), t0 + APPEAR_DURATION, APPEAR_DURATION, false),
            1.0
        );
    }

    #[test]
    fn hover_fades_in_then_back_out_from_where_it_was() {
        let t0 = Instant::now();
        assert_eq!(blend_at(0.0, false, None, t0, false), 0.0);
        assert_close(blend_at(0.0, true, Some(t0), t0 + ms(60), false), 0.875);
        assert_eq!(
            blend_at(0.0, true, Some(t0), t0 + HOVER_DURATION, false),
            1.0
        );

        // The pointer leaves at t1, half-way through the fade-out: the colour goes on from 1.
        let t1 = t0 + HOVER_DURATION;
        assert_eq!(blend_at(1.0, false, Some(t1), t1, false), 1.0);
        assert_close(blend_at(1.0, false, Some(t1), t1 + ms(60), false), 0.125);
        assert_eq!(
            blend_at(1.0, false, Some(t1), t1 + HOVER_DURATION, false),
            0.0
        );
    }

    #[test]
    fn hover_state_records_changes_only() {
        let t0 = Instant::now();
        let mut state = HoverState::default();
        assert!(!state.set_hovered(false, t0), "resting, nothing changes");
        assert!(state.set_hovered(true, t0), "the pointer comes in");
        assert!(!state.set_hovered(true, t0 + ms(10)), "still in");
        assert!(state.is_running(t0 + ms(10)));
        assert!(
            state.set_hovered(false, t0 + ms(60)),
            "the pointer goes out"
        );
        assert_close(state.blend(t0 + ms(60)), 0.875);
    }

    #[test]
    fn mix_keeps_the_hue_of_a_transparent_end() {
        let tokens = Tokens::default();
        let hovered = tokens.colors.bg_action_tertiary_hovered;
        let transparent = tokens.colors.transparent;

        let half = mix(transparent, hovered, 0.5);
        assert_eq!((half.r, half.g, half.b), (hovered.r, hovered.g, hovered.b));
        assert_close(half.a, hovered.a * 0.5);

        let fading_out = mix(hovered, transparent, 0.5);
        assert_eq!(
            (fading_out.r, fading_out.g, fading_out.b),
            (hovered.r, hovered.g, hovered.b)
        );
        assert_close(fading_out.a, hovered.a * 0.5);
    }

    #[test]
    fn mix_is_linear_between_two_solid_colours() {
        let tokens = Tokens::default();
        let rest = tokens.colors.bg_canvas_default;
        let hovered = tokens.colors.bg_action_tertiary_hovered;
        let start = mix(rest, hovered, 0.0);
        assert_close(start.r, rest.r);
        assert_close(start.a, rest.a);
        let end = mix(rest, hovered, 1.0);
        assert_close(end.r, hovered.r);
        assert_close(end.g, hovered.g);
        assert_close(end.b, hovered.b);
        assert_close(end.a, hovered.a);
    }

    #[test]
    fn appear_keeps_the_content_findable() {
        let element: Element<'_, ()> = appear(text("Saved"));
        let mut sim = iced_test::simulator(element);
        assert!(sim.find("Saved").is_ok(), "the content is in the tree");
    }

    #[test]
    fn hover_bg_keeps_the_content_findable() {
        let tokens = Tokens::default();
        let element: Element<'_, ()> = hover_bg(
            text("Alice"),
            tokens.colors.transparent,
            tokens.colors.bg_action_tertiary_hovered,
            tokens.radius.md,
        );
        let mut sim = iced_test::simulator(element);
        assert!(sim.find("Alice").is_ok(), "the content is in the tree");
    }
}
