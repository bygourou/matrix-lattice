//! Voice message tile (M1d): a voice message of the timeline, as Element's voice playback. A
//! round play or pause button, the waveform as bars (the part already played in the accent
//! colour), and the time: the remaining time while the message plays, the total otherwise.
//!
//! The tile plays nothing. The screen gives the waveform and the progress; `on_toggle` and
//! `on_seek` lead to the app, which plays, pauses and seeks the recording.

use crate::theme::fonts::text;
use iced::alignment::Vertical;
use iced::mouse;
use iced::widget::{Space, container, mouse_area, row};
use iced::{Background, Border, Element, Length, Theme};

use crate::t;
use crate::theme;
use crate::widgets::accessible;
use crate::widgets::button;
use crate::widgets::icon::{Icon, IconButtonSize, round_icon_button_labelled};
use crate::widgets::tooltip::Position;

/// The number of bars of the waveform.
const BARS: usize = 40;

/// The height of a bar without a value (logical px), also the bar of an empty waveform's value.
const FLAT: f32 = 0.15;

/// The width of a bar (logical px).
const BAR_WIDTH: f32 = 3.0;

/// The space between two bars (logical px).
const BAR_GAP: f32 = 2.0;

/// The height of the shortest bar (logical px).
const BAR_MIN: f32 = 4.0;

/// The height a bar adds to the shortest one at the value 1 (logical px).
const BAR_RANGE: f32 = 24.0;

/// The height of the waveform: the tallest bar (logical px).
const WAVE_HEIGHT: f32 = BAR_MIN + BAR_RANGE;

/// Where the playback of a voice message or an audio file is: whether it plays, the position
/// in milliseconds, and the length the player found (`None` while it is not known).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct VoiceProgress {
    /// Whether the message plays (`false` when it is paused or stopped).
    pub playing: bool,
    /// The position in the recording, in milliseconds.
    pub position_ms: u64,
    /// The length of the recording as the player reads it, in milliseconds. A voice tile uses
    /// the length of its event first and this one only when the event has none.
    pub duration_ms: Option<u64>,
}

/// The label of a playback speed: `1×`, `1.5×`, `2×` or `0.5×`.
pub fn speed_label(speed: f32) -> String {
    t!(
        "w10-playback-speed-value",
        speed = format!("{speed}")
    )
}

/// The voice message tile. `waveform` holds the values in 0 to 1 (see [`bars`]); `duration_ms`
/// is the length of the recording, when the event gives it. `progress` is the playback of this
/// message when it is the one that plays, `None` otherwise.
///
/// The play button sends `on_toggle`; without it the button is disabled. A click on a bar sends
/// `on_seek` with the fraction of the recording at that bar (its index over [`BARS`]). The
/// Download button sends `on_download`; without it the button is disabled. `speed` shows the
/// playback speed chip when set; clicking it sends `on_speed`.
pub fn voice_tile<'a, M: Clone + 'a>(
    waveform: &[f32],
    duration_ms: Option<u64>,
    progress: Option<VoiceProgress>,
    speed: Option<f32>,
    on_speed: Option<M>,
    on_toggle: Option<M>,
    on_seek: impl Fn(f32) -> M + 'a,
    on_download: Option<M>,
) -> Element<'a, M> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let surface = colors.bg_subtle_primary;
    let radius = tokens.radius.md;
    let space = tokens.space.x2;
    let played_colour = colors.icon_accent_primary;
    let unplayed_colour = colors.icon_tertiary;
    let time_colour = colors.text_secondary;

    let playing = progress.is_some_and(|p| p.playing);
    let duration_ms = duration_ms.or(progress.and_then(|p| p.duration_ms));
    let fraction = match (progress, duration_ms) {
        (Some(p), Some(total)) if total > 0 => {
            (p.position_ms as f32 / total as f32).clamp(0.0, 1.0)
        }
        _ => 0.0,
    };
    let (icon, label) = if playing {
        (Icon::Pause, t!("w10-voice-pause"))
    } else {
        (Icon::Play, t!("w10-voice-play"))
    };
    let play = round_icon_button_labelled(
        icon,
        IconButtonSize::Medium,
        on_toggle,
        &label,
        Position::Bottom,
    );

    let played_bars = fraction * BARS as f32;
    let cells: Vec<Element<'a, M>> = bars(waveform)
        .into_iter()
        .enumerate()
        .map(|(index, value)| {
            let colour = if (index as f32) < played_bars {
                played_colour
            } else {
                unplayed_colour
            };
            let bar = container(Space::new())
                .width(Length::Fixed(BAR_WIDTH))
                .height(Length::Fixed(BAR_MIN + BAR_RANGE * value))
                .style(move |_: &Theme| container::Style {
                    background: Some(Background::Color(colour)),
                    border: Border {
                        radius: (BAR_WIDTH / 2.0).into(),
                        ..Border::default()
                    },
                    ..container::Style::default()
                });
            let cell = container(bar)
                .width(Length::Fixed(BAR_WIDTH))
                .height(Length::Fixed(WAVE_HEIGHT))
                .align_y(Vertical::Center);
            let fraction = index as f32 / BARS as f32;
            mouse_area(cell)
                .interaction(mouse::Interaction::Pointer)
                .on_press(on_seek(fraction))
                .into()
        })
        .collect();
    let waves = row(cells).spacing(BAR_GAP).align_y(Vertical::Center);

    // The remaining time while the message plays, the total otherwise.
    let total = duration_ms.unwrap_or(0);
    let shown = match progress {
        Some(p) if p.playing => total.saturating_sub(p.position_ms),
        _ => total,
    };
    let clock_text = text(clock(shown))
        .size(tokens.font.size_body_sm)
        .color(time_colour);

    let download = button::secondary(&t!("w5-media-file-download"), on_download);
    let mut row_items: Vec<Element<'a, M>> = vec![play.into(), waves.into(), clock_text.into()];
    if let Some(speed) = speed {
        let chip = speed_label(speed);
        let accessible_label = t!("w10-playback-speed-chip", speed = chip.as_str());
        row_items.push(accessible::labelled(
            button::tertiary(&chip, on_speed),
            &accessible_label,
        ));
    }
    row_items.push(download.into());
    let content = row(row_items)
        .spacing(space)
        .align_y(Vertical::Center);
    container(content)
        .padding(space)
        .style(move |_: &Theme| container::Style {
            background: Some(Background::Color(surface)),
            border: Border {
                radius: radius.into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
        .into()
}

/// The waveform as [`BARS`] bar values in 0 to 1. Each bar is the highest value of its bucket
/// of the waveform. A missing value (NaN) counts as 0. An empty waveform gives flat bars.
pub fn bars(waveform: &[f32]) -> Vec<f32> {
    if waveform.is_empty() {
        return vec![FLAT; BARS];
    }
    let len = waveform.len();
    (0..BARS)
        .map(|index| {
            let start = index * len / BARS;
            let end = ((index + 1) * len / BARS).max(start + 1).min(len);
            waveform[start..end]
                .iter()
                .map(|value| clamp_value(*value))
                .fold(0.0_f32, f32::max)
        })
        .collect()
}

/// A waveform value clamped to 0 to 1. Not a number (NaN) counts as 0.
fn clamp_value(value: f32) -> f32 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(0.0, 1.0)
    }
}

/// A duration as a clock: `m:ss` (the minutes are not capped at 59).
pub fn clock(ms: u64) -> String {
    let seconds = ms / 1000;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_resample_to_40() {
        let long: Vec<f32> = (0..1000).map(|i| (i % 100) as f32 / 100.0).collect();
        for waveform in [vec![0.5; 100], vec![0.1, 0.9, 0.3], long, vec![0.7]] {
            assert_eq!(bars(&waveform).len(), BARS, "{} values", waveform.len());
        }
        // The highest value of a bucket is its bar: the peak of the last value is the last bar.
        let mut peak = vec![0.1; 100];
        peak[99] = 0.8;
        assert_eq!(bars(&peak)[BARS - 1], 0.8);
        // A single value fills every bar.
        assert!(bars(&[0.4]).iter().all(|value| *value == 0.4));
    }

    #[test]
    fn bars_empty_waveform_flat() {
        assert_eq!(bars(&[]), vec![FLAT; BARS]);
    }

    #[test]
    fn bars_clamp_out_of_range_values() {
        let values = bars(&[f32::NAN, 2.0, -1.0]);
        assert!(values.iter().all(|value| (0.0..=1.0).contains(value)));
        assert!(values.contains(&1.0));
    }

    #[test]
    fn clock_formats_minutes_seconds() {
        assert_eq!(clock(0), "0:00");
        assert_eq!(clock(59_999), "0:59");
        assert_eq!(clock(42_000), "0:42");
        assert_eq!(clock(65_000), "1:05");
        assert_eq!(clock(600_000), "10:00");
    }

    #[test]
    fn the_tile_builds_playing_idle_and_without_a_waveform() {
        let playing = VoiceProgress {
            playing: true,
            position_ms: 15_000,
            duration_ms: None,
        };
        let _ = voice_tile::<()>(
            &[0.5; 100],
            Some(42_000),
            Some(playing),
            Some(1.5),
            Some(()),
            Some(()),
            |_| (),
            Some(()),
        );
        let _ = voice_tile::<()>(
            &[0.5; 100],
            Some(42_000),
            None,
            None,
            None,
            None,
            |_| (),
            None,
        );
        let _ = voice_tile::<()>(
            &[],
            None,
            None,
            Some(0.5),
            Some(()),
            Some(()),
            |_| (),
            None,
        );
    }

    #[test]
    fn speed_label_formats_each_speed() {
        assert_eq!(speed_label(1.0), "1×");
        assert_eq!(speed_label(1.5), "1.5×");
        assert_eq!(speed_label(2.0), "2×");
        assert_eq!(speed_label(0.5), "0.5×");
    }
}
