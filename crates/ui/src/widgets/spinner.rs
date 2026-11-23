//! Spinner (W5.3a): a 270-degree arc turning once per second, drawn on a canvas in
//! `icon_accent_primary`.
//!
//! Use: the screen keeps the instant it started loading, subscribes to [`ticks`] only while
//! it loads (the subscription ends with the loading), and passes [`phase_at`] of its start
//! and of the current instant to [`spinner`]. A place that does not tick uses
//! [`spinner_static`], which turns on its own: the canvas asks for a redraw every [`TICK`]
//! and keeps its own start instant, so no subscription is needed. A spinner that is no longer
//! in the view tree gets no events and stops asking. Caveat: iced gives a canvas no viewport,
//! so a self-turning spinner that stays built while scrolled out of view or under a modal
//! keeps the window redrawing (about 60 per second). Show it only while something loads.

use std::f32::consts::{PI, TAU};
use std::time::{Duration, Instant};

use iced::widget::canvas::{self, Canvas};
use iced::{Color, Element, Radians, Rectangle, Renderer, Subscription, Theme, mouse};

use crate::theme;

/// Time of one turn.
const TURN: Duration = Duration::from_secs(1);

/// Interval of [`ticks`]: about 60 frames per second.
const TICK: Duration = Duration::from_millis(16);

/// Length of the arc, in radians: 270 degrees.
const ARC: f32 = 3.0 * PI / 2.0;

/// The turning phase, in radians, `now` after `start`: one turn per second, wrapped to
/// `0..TAU`. An instant before `start` is phase 0.
pub fn phase_at(start: Instant, now: Instant) -> f32 {
    let turn = TURN.as_nanos();
    let into_turn = now.saturating_duration_since(start).as_nanos() % turn;
    (into_turn as f32 / turn as f32) * TAU
}

/// The frame clock of a spinner: one message per [`TICK`]. Subscribe to it only while
/// something loads.
pub fn ticks() -> Subscription<Instant> {
    iced::time::every(TICK)
}

/// The spinner at `size` logical pixels square, its arc starting at `phase` radians.
pub fn spinner<'a, M: 'a>(size: f32, phase: f32) -> Element<'a, M> {
    let color = theme::active().colors.icon_accent_primary;
    Canvas::new(Ring {
        phase,
        color,
        turning: false,
    })
    .width(size)
    .height(size)
    .into()
}

/// A spinner that turns on its own, for places that do not tick (despite the name, which is
/// kept for the callers). It starts turning on its first frame.
pub fn spinner_static<'a, M: 'a>(size: f32) -> Element<'a, M> {
    let color = theme::active().colors.icon_accent_primary;
    Canvas::new(Ring {
        phase: 0.0,
        color,
        turning: true,
    })
    .width(size)
    .height(size)
    .into()
}

/// The arc, drawn with a round cap. The stroke is an eighth of the size, at least 1.5 px.
struct Ring {
    phase: f32,
    color: Color,
    /// The ring turns by itself, from the instant of its first frame (see [`SelfClock`]).
    turning: bool,
}

/// The start instant of a self-turning ring, set on its first redraw.
#[derive(Default)]
struct SelfClock {
    start: Option<Instant>,
}

impl SelfClock {
    /// The phase to draw: the clock's own while turning, else the one given. Phase 0 until the
    /// first redraw has set the start.
    fn phase(&self, turning: bool, given: f32, now: Instant) -> f32 {
        match (turning, self.start) {
            (true, Some(start)) => phase_at(start, now),
            (true, None) => 0.0,
            (false, _) => given,
        }
    }
}

impl<M> canvas::Program<M> for Ring {
    type State = SelfClock;

    fn update(
        &self,
        state: &mut SelfClock,
        event: &iced::Event,
        _bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Option<canvas::Action<M>> {
        if !self.turning {
            return None;
        }
        if let iced::Event::Window(iced::window::Event::RedrawRequested(now)) = event {
            state.start.get_or_insert(*now);
            return Some(canvas::Action::request_redraw_at(*now + TICK));
        }
        None
    }

    fn draw(
        &self,
        state: &SelfClock,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let stroke = (bounds.width / 8.0).max(1.5);
        let centre = frame.center();
        let radius = ((bounds.width.min(bounds.height) - stroke) / 2.0).max(0.0);
        let phase = state.phase(self.turning, self.phase, Instant::now());
        let (start, end) = (phase, phase + ARC);
        let path = canvas::Path::new(|builder| {
            builder.arc(canvas::path::Arc {
                center: centre,
                radius,
                start_angle: Radians(start),
                end_angle: Radians(end),
            });
        });
        frame.stroke(
            &path,
            canvas::Stroke::default()
                .with_color(self.color)
                .with_width(stroke)
                .with_line_cap(canvas::LineCap::Round),
        );
        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn phase_wraps_after_one_second() {
        let start = Instant::now();
        assert!(close(phase_at(start, start), 0.0));
        assert!(close(
            phase_at(start, start + Duration::from_millis(500)),
            PI
        ));
        assert!(close(phase_at(start, start + Duration::from_secs(1)), 0.0));
        assert!(close(
            phase_at(start, start + Duration::from_millis(2250)),
            TAU / 4.0
        ));
    }

    fn ring(turning: bool) -> Ring {
        Ring {
            phase: 0.0,
            color: Color::BLACK,
            turning,
        }
    }

    fn redraw(now: Instant) -> iced::Event {
        iced::Event::Window(iced::window::Event::RedrawRequested(now))
    }

    #[test]
    fn redraw_event_starts_the_clock_once_and_asks_for_another_frame() {
        let program = ring(true);
        let mut clock = SelfClock::default();
        let first = Instant::now();
        let action = <Ring as canvas::Program<()>>::update(
            &program,
            &mut clock,
            &redraw(first),
            Rectangle::default(),
            mouse::Cursor::Unavailable,
        );
        assert!(action.is_some());
        assert_eq!(clock.start, Some(first));
        let _ = <Ring as canvas::Program<()>>::update(
            &program,
            &mut clock,
            &redraw(first + TICK),
            Rectangle::default(),
            mouse::Cursor::Unavailable,
        );
        assert_eq!(clock.start, Some(first), "the start is set only once");
    }

    #[test]
    fn a_spinner_that_does_not_turn_never_asks_for_frames() {
        let program = ring(false);
        let mut clock = SelfClock::default();
        let action = <Ring as canvas::Program<()>>::update(
            &program,
            &mut clock,
            &redraw(Instant::now()),
            Rectangle::default(),
            mouse::Cursor::Unavailable,
        );
        assert!(action.is_none());
        assert_eq!(clock.start, None);
    }

    #[test]
    fn self_clock_turns_only_when_asked_and_started() {
        let start = Instant::now();
        let later = start + Duration::from_millis(500);
        let clock = SelfClock { start: Some(start) };
        assert!(close(clock.phase(true, 1.0, later), PI));
        assert!(close(clock.phase(false, 1.0, later), 1.0));
        assert!(close(SelfClock::default().phase(true, 1.0, later), 0.0));
    }

    #[test]
    fn instant_before_start_is_phase_zero() {
        let start = Instant::now();
        assert!(close(
            phase_at(start + Duration::from_millis(300), start),
            0.0
        ));
    }
}
