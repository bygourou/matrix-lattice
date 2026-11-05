//! Spinner (W5.3a): a 270-degree arc turning once per second, drawn on a canvas in
//! `icon_accent_primary`.
//!
//! Use: the screen keeps the instant it started loading, subscribes to [`ticks`] only while
//! it loads (the subscription ends with the loading), and passes [`phase_at`] of its start
//! and of the current instant to [`spinner`]. A place without animation uses
//! [`spinner_static`].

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
    Canvas::new(Ring { phase, color })
        .width(size)
        .height(size)
        .into()
}

/// A spinner frozen at phase 0, for places without animation.
pub fn spinner_static<'a, M: 'a>(size: f32) -> Element<'a, M> {
    spinner(size, 0.0)
}

/// The arc, drawn with a round cap. The stroke is an eighth of the size, at least 1.5 px.
struct Ring {
    phase: f32,
    color: Color,
}

impl<M> canvas::Program<M> for Ring {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let stroke = (bounds.width / 8.0).max(1.5);
        let centre = frame.center();
        let radius = ((bounds.width.min(bounds.height) - stroke) / 2.0).max(0.0);
        let (start, end) = (self.phase, self.phase + ARC);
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

    #[test]
    fn instant_before_start_is_phase_zero() {
        let start = Instant::now();
        assert!(close(
            phase_at(start + Duration::from_millis(300), start),
            0.0
        ));
    }
}
