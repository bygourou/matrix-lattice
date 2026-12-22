//! Video player (M2a): the controls of a video, and the engine that plays it.
//!
//! [`VideoPlayer`] plays a [`VideoSource`] with GStreamer (behind the `video` feature) and gives
//! its frames to iced as images. [`controls`] draws the play and pause button, the seek bar with
//! the position and the length, and the mute button. It plays nothing: it sends
//! [`ControlMessage`]s, which the screen hands to [`VideoPlayer::apply`].
//!
//! Decrypted media never reaches the disk: a [`VideoSource::Bytes`] is fed to the pipeline from
//! memory, and only an unencrypted cache file is given by its path. The first
//! [`VideoPlayer::open`] starts GStreamer, which can take a moment: call it off the UI thread.
//! Without the `video` feature, `open` fails and the other methods do nothing, so callers need no
//! `cfg`.

#[cfg(feature = "video")]
mod engine;
pub mod view;

pub use view::{SharedPlayer, VideoClip, VideoView, VideoViewMessage};

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use crate::theme::fonts::text;
use iced::alignment::Vertical;
use iced::mouse;
use iced::widget::image::Handle;
use iced::widget::{Space, container, mouse_area, row};
use iced::{Background, Element, Length, Theme};

use crate::t;
use crate::theme;
use crate::widgets::button;
use crate::widgets::icon::{Icon, IconButtonSize, round_icon_button_labelled};
use crate::widgets::media::voice_tile::clock;
use crate::widgets::tooltip::Position;

/// The number of segments of the seek bar. A click on a segment seeks to its start.
const SEGMENTS: usize = 100;

/// The height of the seek bar's track (logical px).
const TRACK_HEIGHT: f32 = 4.0;

/// The height of a segment, which is also the area that takes a click (logical px).
const SEGMENT_HEIGHT: f32 = 16.0;

/// The clock shown while the length of the video is not known.
const UNKNOWN_CLOCK: &str = "--:--";

/// Where the video comes from.
#[derive(Clone)]
pub enum VideoSource {
    /// The bytes of the video, in memory. They are never written to disk.
    Bytes(Arc<[u8]>),
    /// A file of the unencrypted media cache, by absolute path.
    File(PathBuf),
}

/// Prints the length of the bytes, and the file without its path: the content never reaches a log.
impl fmt::Debug for VideoSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bytes(bytes) => write!(f, "Bytes({} bytes)", bytes.len()),
            Self::File(_) => f.write_str("File"),
        }
    }
}

/// What the player shows: whether it plays, where it is, and what it knows about the video.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VideoStatus {
    /// Whether the video plays (`false` when it is paused, not started or ended).
    pub playing: bool,
    /// The position in the video, in milliseconds.
    pub position_ms: u64,
    /// The length of the video in milliseconds, `None` while the player has not read it.
    pub duration_ms: Option<u64>,
    /// Whether the sound is muted.
    pub muted: bool,
    /// Whether the video reached its end. The next play restarts it.
    pub ended: bool,
    /// The width and height of the video in pixels, `None` until the first frame.
    pub size: Option<(u32, u32)>,
}

/// What a control asks the player to do.
#[derive(Debug, Clone)]
pub enum ControlMessage {
    /// The play or pause button. After the end of the video, it plays it again from the start.
    TogglePlay,
    /// A seek bar segment: the fraction of the video to seek to, from 0 to 1.
    Seek(f32),
    /// The mute button.
    ToggleMute,
}

/// A video being played. Build it with [`VideoPlayer::open`]; dropping it stops the playback.
pub struct VideoPlayer {
    #[cfg(feature = "video")]
    engine: engine::Engine,
}

#[cfg(feature = "video")]
impl VideoPlayer {
    /// Opens `source` paused, on its first frame. The error is short and never names the file.
    pub fn open(source: VideoSource) -> Result<Self, String> {
        engine::Engine::open(source).map(|engine| Self { engine })
    }

    /// The playback as the controls show it. It also drains the bus, without waiting: an error is
    /// kept for [`Self::error`], an end of stream sets `ended`.
    pub fn status(&mut self) -> VideoStatus {
        self.engine.status()
    }

    /// The error that stopped the playback, if any.
    pub fn error(&self) -> Option<&str> {
        self.engine.error()
    }

    /// The current frame as an image, `None` before the first frame. The handle keeps its
    /// identity until a new frame arrives, so iced does not upload the same frame again.
    pub fn frame(&mut self) -> Option<Handle> {
        self.engine.frame()
    }

    /// Applies a control: play or pause, seek to a fraction of the length, or mute.
    pub fn apply(&mut self, message: ControlMessage) {
        self.engine.apply(message);
    }
}

#[cfg(not(feature = "video"))]
impl VideoPlayer {
    /// Always fails: this build has no video playback.
    pub fn open(_source: VideoSource) -> Result<Self, String> {
        Err("video playback is not available in this build".into())
    }

    /// Always the default status: there is no playback.
    pub fn status(&mut self) -> VideoStatus {
        VideoStatus::default()
    }

    /// Always `None`: there is no playback.
    pub fn error(&self) -> Option<&str> {
        None
    }

    /// Always `None`: there is no playback.
    pub fn frame(&mut self) -> Option<Handle> {
        None
    }

    /// Does nothing: there is no playback.
    pub fn apply(&mut self, _message: ControlMessage) {}
}

#[cfg(feature = "video")]
impl Drop for VideoPlayer {
    fn drop(&mut self) {
        self.engine.stop();
    }
}

/// The play and pause controls of a video: a round button (the pause while the video plays, the
/// play otherwise), the seek bar, the time, and the mute button. `wrap` turns each control into
/// the message of the screen.
pub fn controls<'a, M: Clone + 'a>(
    status: &VideoStatus,
    wrap: impl Fn(ControlMessage) -> M + 'a,
) -> Element<'a, M> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let space = tokens.space.x2;
    let secondary = colors.text_secondary;
    let played_colour = colors.icon_accent_primary;
    let unplayed_colour = colors.icon_tertiary;

    let (icon, label) = play_button(status.playing);
    let play = round_icon_button_labelled(
        icon,
        IconButtonSize::Medium,
        Some(wrap(ControlMessage::TogglePlay)),
        &label,
        Position::Top,
    );

    let played_segments = played_fraction(status.position_ms, status.duration_ms) * SEGMENTS as f32;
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
                .on_press(wrap(ControlMessage::Seek(seek_fraction_from_segment(
                    index,
                ))))
                .into()
        })
        .collect();
    let track = row(cells).width(Length::Fill).align_y(Vertical::Center);

    let clock_text = text(time_label(status.position_ms, status.duration_ms))
        .size(tokens.font.size_body_sm)
        .color(secondary);
    let mute = button::tertiary(
        &mute_label(status.muted),
        Some(wrap(ControlMessage::ToggleMute)),
    );

    row![play, track, clock_text, mute]
        .spacing(space)
        .align_y(Vertical::Center)
        .into()
}

/// The fraction of the video a segment of the seek bar seeks to: the start of the segment, from
/// 0 to 1 (the first segment is 0, the last one is just before 1).
pub fn seek_fraction_from_segment(segment: usize) -> f32 {
    segment as f32 / SEGMENTS as f32
}

/// The played part of the video, from 0 to 1. Without a known length it is 0.
fn played_fraction(position_ms: u64, duration_ms: Option<u64>) -> f32 {
    match duration_ms {
        Some(total) if total > 0 => (position_ms as f32 / total as f32).clamp(0.0, 1.0),
        _ => 0.0,
    }
}

/// The position and the length of the video as `m:ss / m:ss`. The length reads `--:--` while it
/// is not known.
pub fn time_label(position_ms: u64, duration_ms: Option<u64>) -> String {
    let duration = match duration_ms {
        Some(ms) => clock(ms),
        None => UNKNOWN_CLOCK.to_owned(),
    };
    t!(
        "w10-video-time",
        position = clock(position_ms),
        duration = duration
    )
}

/// The icon and the accessible label of the play button: the pause while the video plays, the
/// play otherwise.
pub fn play_button(playing: bool) -> (Icon, String) {
    if playing {
        (Icon::Pause, t!("w10-video-pause"))
    } else {
        (Icon::Play, t!("w10-video-play"))
    }
}

/// The label of the mute button: it names the action, so `Unmute` while the sound is muted.
pub fn mute_label(muted: bool) -> String {
    if muted {
        t!("w10-video-unmute")
    } else {
        t!("w10-video-mute")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seek_fraction_from_segment() {
        assert_eq!(super::seek_fraction_from_segment(0), 0.0);
        assert_eq!(super::seek_fraction_from_segment(50), 0.5);
        assert_eq!(super::seek_fraction_from_segment(SEGMENTS - 1), 0.99);
    }

    #[test]
    fn the_played_fraction_is_clamped_and_zero_without_a_length() {
        assert_eq!(played_fraction(45_000, Some(90_000)), 0.5);
        assert_eq!(played_fraction(120_000, Some(90_000)), 1.0);
        assert_eq!(played_fraction(1_000, Some(0)), 0.0);
        assert_eq!(played_fraction(45_000, None), 0.0);
    }

    #[test]
    fn time_label_with_and_without_a_length() {
        assert_eq!(time_label(42_000, Some(90_000)), "0:42 / 1:30");
        assert_eq!(time_label(0, None), "0:00 / --:--");
        assert_eq!(time_label(0, Some(0)), "0:00 / 0:00");
    }

    #[test]
    fn the_play_button_follows_the_playing_state() {
        assert_eq!(play_button(true), (Icon::Pause, "Pause video".to_owned()));
        assert_eq!(play_button(false), (Icon::Play, "Play video".to_owned()));
    }

    #[test]
    fn the_mute_label_names_the_action() {
        assert_eq!(mute_label(false), "Mute");
        assert_eq!(mute_label(true), "Unmute");
    }

    #[test]
    fn the_debug_of_a_source_hides_its_content() {
        let bytes = VideoSource::Bytes(Arc::from(vec![1_u8, 2, 3]));
        assert_eq!(format!("{bytes:?}"), "Bytes(3 bytes)");
        let file = VideoSource::File(PathBuf::from("/private/cache/clip.mp4"));
        let shown = format!("{file:?}");
        assert_eq!(shown, "File");
        assert!(!shown.contains("private"));
    }

    #[test]
    fn the_controls_build_in_each_state() {
        let playing = VideoStatus {
            playing: true,
            position_ms: 42_000,
            duration_ms: Some(90_000),
            ..VideoStatus::default()
        };
        let _ = controls::<()>(&playing, |_| ());
        let _ = controls::<()>(&VideoStatus::default(), |_| ());
        let ended = VideoStatus {
            muted: true,
            ended: true,
            ..VideoStatus::default()
        };
        let _ = controls::<()>(&ended, |_| ());
    }

    #[cfg(not(feature = "video"))]
    #[test]
    fn open_fails_without_the_video_feature() {
        let opened = VideoPlayer::open(VideoSource::File(PathBuf::from("/clip.mp4")));
        assert_eq!(
            opened.err().as_deref(),
            Some("video playback is not available in this build")
        );
    }
}
