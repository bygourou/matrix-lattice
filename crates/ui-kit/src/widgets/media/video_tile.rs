//! Video tile (W5.10): the thumbnail of a video, its duration, and a play button.
//!
//! The tile does not play the video. M1 has no player: `on_play` leads to the system's player
//! (the file is saved and opened by the screen). The in-app player is M2, behind the `video`
//! feature (D12), and the tile does not depend on it.
//!
//! The whole thumbnail is the play button: a click anywhere on it sends `on_play`. Accessibility
//! gap (W5.13): that button has no accessible name yet; the screen must label it when 5.13 lands.

use std::time::Duration;

use crate::theme::fonts::text;
use iced::alignment::{Horizontal, Vertical};
use iced::widget::image::Handle;
use iced::widget::{button, container, image, stack};
use iced::{ContentFit, Element, Length, Theme};

use super::image::ImageView;
use crate::theme;
use crate::widgets::icon::{Icon, icon};

/// Glyph size of the play mark (logical px).
const PLAY_SIZE: f32 = 32.0;

/// The video tile: `thumbnail` under a play mark and, when known, the duration in its corner.
/// The whole tile is the button: a click sends `on_play`. Without it the tile is not a button.
pub fn video_tile<'a, M: Clone + 'a>(
    thumbnail: &'a ImageView,
    duration: Option<Duration>,
    on_play: Option<M>,
) -> Element<'a, M> {
    video_tile_with_frame(thumbnail, None, duration, on_play)
}

/// The video tile as [`video_tile`], but `frame` (the current frame of a video playing inline)
/// is drawn in place of the thumbnail when given.
pub fn video_tile_with_frame<'a, M: Clone + 'a>(
    thumbnail: &'a ImageView,
    frame: Option<&Handle>,
    duration: Option<Duration>,
    on_play: Option<M>,
) -> Element<'a, M> {
    let tokens = theme::active();
    let on_video = tokens.colors.text_on_solid_primary;
    let size = tokens.font.size_body_sm;
    let space = tokens.space.x2;

    let picture: Element<'a, M> = match frame {
        Some(frame) => image(frame.clone())
            .width(Length::Fill)
            .height(Length::Fill)
            .content_fit(ContentFit::Contain)
            .into(),
        None => thumbnail.view::<M>(None),
    };
    let mark = container(icon::<M>(Icon::Play, PLAY_SIZE, on_video))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Horizontal::Center)
        .align_y(Vertical::Center);

    let mut layers: Vec<Element<'a, M>> = vec![picture, mark.into()];
    if let Some(duration) = duration {
        let label = container(text(format_duration(duration)).size(size).color(on_video))
            .padding(space)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Horizontal::Right)
            .align_y(Vertical::Bottom);
        layers.push(label.into());
    }
    let tile: Element<'a, M> = stack(layers).into();
    match on_play {
        Some(message) => button(tile)
            .on_press(message)
            .padding(0)
            .style(|_: &Theme, _| button::Style::default())
            .into(),
        None => tile,
    }
}

/// The duration as a clock: `m:ss`, or `h:mm:ss` from one hour.
pub fn format_duration(duration: Duration) -> String {
    let total = duration.as_secs();
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let seconds = total % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duration_is_a_clock() {
        assert_eq!(format_duration(Duration::from_secs(0)), "0:00");
        assert_eq!(format_duration(Duration::from_secs(65)), "1:05");
        assert_eq!(format_duration(Duration::from_millis(59_999)), "0:59");
        assert_eq!(format_duration(Duration::from_secs(3_725)), "1:02:05");
    }

    #[test]
    fn the_tile_builds_with_and_without_a_duration() {
        let thumbnail = ImageView::new(Some((16, 9)), (320.0, 180.0), None);
        let _ = video_tile::<()>(&thumbnail, Some(Duration::from_secs(12)), Some(()));
        let _ = video_tile::<()>(&thumbnail, None, None);
    }
}
