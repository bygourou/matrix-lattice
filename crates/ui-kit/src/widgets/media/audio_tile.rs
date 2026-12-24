//! Audio file tile (M2c): an audio file of a message (an `m.audio` that is not a voice message),
//! as Element's audio player: a round play or pause button, the file name and its size, the
//! Download button, and below them a seek bar with the position and the duration.
//!
//! The tile plays nothing. The screen gives the playback progress; `on_toggle` and `on_seek`
//! lead to the app, which plays, pauses and seeks the file as it does for a voice message.

use crate::theme::fonts::text;
use iced::alignment::Vertical;
use iced::mouse;
use iced::widget::{Space, column, container, mouse_area, row};
use iced::{Background, Border, Element, Length, Theme};

use crate::t;
use crate::theme;
use crate::widgets::accessible;
use crate::widgets::button;
use crate::widgets::icon::{Icon, IconButtonSize, round_icon_button_labelled};
use crate::widgets::media::file_tile::{NAME_MAX_CHARS, shorten, size_label};
use crate::widgets::media::voice_tile::{VoiceProgress, clock, speed_label};
use crate::widgets::tooltip::Position;

/// The width of the tile (logical px), as the file tile.
const WIDTH: f32 = 320.0;

/// The number of segments of the seek bar. A click on a segment seeks to its start.
const SEGMENTS: usize = 50;

/// The height of the seek bar's track (logical px).
const TRACK_HEIGHT: f32 = 4.0;

/// The height of a segment, which is also the area that takes a click (logical px).
const SEGMENT_HEIGHT: f32 = 12.0;

/// The clock shown while the length of the file is not known.
const UNKNOWN_CLOCK: &str = "--:--";

/// The audio file tile. `name` and `size` are the file's, as the file tile shows them.
/// `progress` is the playback of this file when it is the one that plays, `None` otherwise.
///
/// The play button sends `on_toggle`; without it the button is disabled. A click on a segment
/// of the seek bar sends `on_seek` with the fraction of the file at that segment (see
/// [`seek_fraction_from_segment`]). The Download button sends `on_download`; without it the
/// button is disabled. `speed` shows the playback speed chip when set; clicking it sends
/// `on_speed`.
pub fn audio_tile<'a, M: Clone + 'a>(
    name: &str,
    size: Option<u64>,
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
    let name_colour = colors.text_primary;
    let secondary = colors.text_secondary;
    let played_colour = colors.icon_accent_primary;
    let unplayed_colour = colors.icon_tertiary;

    let playing = progress.is_some_and(|p| p.playing);
    let (icon, label) = if playing {
        (Icon::Pause, t!("w10-audio-pause"))
    } else {
        (Icon::Play, t!("w10-audio-play"))
    };
    let play = round_icon_button_labelled(
        icon,
        IconButtonSize::Medium,
        on_toggle,
        &label,
        Position::Bottom,
    );

    let size_text = match size {
        Some(bytes) => size_label(bytes),
        None => t!("w5-media-file-unknown-size"),
    };
    let details = column![
        text(shorten(name, NAME_MAX_CHARS))
            .size(tokens.font.size_body_md)
            .color(name_colour),
        text(size_text)
            .size(tokens.font.size_body_sm)
            .color(secondary),
    ]
    .spacing(space / 2.0);
    let mut head_items: Vec<Element<'a, M>> = vec![play.into(), details.width(Length::Fill).into()];
    if let Some(speed) = speed {
        let chip = speed_label(speed);
        let accessible_label = t!("w10-playback-speed-chip", speed = chip.as_str());
        head_items.push(accessible::labelled(
            button::tertiary(&chip, on_speed),
            &accessible_label,
        ));
    }
    head_items.push(button::secondary(&t!("w5-media-file-download"), on_download).into());
    let head = row(head_items)
        .spacing(tokens.space.x3)
        .align_y(Vertical::Center);

    let position_ms = progress.map_or(0, |p| p.position_ms);
    let duration_ms = progress.and_then(|p| p.duration_ms);
    let played_segments = fraction(position_ms, duration_ms) * SEGMENTS as f32;
    let cells: Vec<Element<'a, M>> = (0..SEGMENTS)
        .map(|index| {
            let colour = if (index as f32) < played_segments {
                played_colour
            } else {
                unplayed_colour
            };
            let line = container(Space::new())
                .width(Length::Fill)
                .height(Length::Fixed(TRACK_HEIGHT))
                .style(move |_: &Theme| container::Style {
                    background: Some(Background::Color(colour)),
                    ..container::Style::default()
                });
            let cell = container(line)
                .width(Length::Fill)
                .height(Length::Fixed(SEGMENT_HEIGHT))
                .align_y(Vertical::Center);
            mouse_area(cell)
                .interaction(mouse::Interaction::Pointer)
                .on_press(on_seek(seek_fraction_from_segment(index)))
                .into()
        })
        .collect();
    let track = row(cells).width(Length::Fill).align_y(Vertical::Center);
    let clock_text = text(time_label(position_ms, duration_ms))
        .size(tokens.font.size_body_sm)
        .color(secondary);
    let seek = row![track, clock_text]
        .spacing(space)
        .align_y(Vertical::Center);

    let content = column![head, seek].spacing(space);
    container(content)
        .padding(space)
        .width(Length::Fixed(WIDTH))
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

/// The fraction of the file a segment of the seek bar seeks to: the start of the segment, from
/// 0 to 1 (the first segment is 0, the last one is just before 1).
pub fn seek_fraction_from_segment(segment: usize) -> f32 {
    segment as f32 / SEGMENTS as f32
}

/// The played part of the file, from 0 to 1. Without a known length it is 0.
fn fraction(position_ms: u64, duration_ms: Option<u64>) -> f32 {
    match duration_ms {
        Some(total) if total > 0 => (position_ms as f32 / total as f32).clamp(0.0, 1.0),
        _ => 0.0,
    }
}

/// The position and the length of the file as `m:ss / m:ss`. The length reads `--:--` while it
/// is not known.
pub fn time_label(position_ms: u64, duration_ms: Option<u64>) -> String {
    let duration = match duration_ms {
        Some(ms) => clock(ms),
        None => UNKNOWN_CLOCK.to_owned(),
    };
    t!(
        "w10-audio-time",
        position = clock(position_ms),
        duration = duration
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seek_fraction_from_segment() {
        // The test has the name of the function, so the function is called by its path.
        assert_eq!(super::seek_fraction_from_segment(0), 0.0);
        assert_eq!(super::seek_fraction_from_segment(25), 0.5);
        assert_eq!(super::seek_fraction_from_segment(SEGMENTS - 1), 0.98);
    }

    #[test]
    fn the_played_fraction_is_clamped_and_zero_without_a_length() {
        assert_eq!(fraction(75_000, Some(300_000)), 0.25);
        assert_eq!(fraction(400_000, Some(300_000)), 1.0);
        assert_eq!(fraction(1_000, Some(0)), 0.0);
        assert_eq!(fraction(75_000, None), 0.0);
    }

    #[test]
    fn time_label_unknown_duration() {
        assert_eq!(time_label(75_000, None), "1:15 / --:--");
        assert_eq!(time_label(75_000, Some(300_000)), "1:15 / 5:00");
        assert_eq!(time_label(0, Some(0)), "0:00 / 0:00");
    }

    #[test]
    fn the_tile_builds_playing_idle_and_unknown_duration() {
        let playing = VoiceProgress {
            playing: true,
            position_ms: 75_000,
            duration_ms: Some(300_000),
        };
        let _ = audio_tile::<()>(
            "interview.mp3",
            Some(4_404_019),
            Some(playing),
            Some(2.0),
            Some(()),
            Some(()),
            |_| (),
            Some(()),
        );
        let _ = audio_tile::<()>(
            "interview.mp3",
            Some(4_404_019),
            None,
            None,
            None,
            None,
            |_| (),
            None,
        );
        let _ = audio_tile::<()>(
            "",
            None,
            None,
            Some(1.5),
            Some(()),
            Some(()),
            |_| (),
            None,
        );
    }
}
