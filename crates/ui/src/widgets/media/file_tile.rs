//! File tile (W5.10): a file of a message, with its icon, its name, its size and a download
//! button.
//!
//! The tile holds no bytes. The screen gives the metadata, and `on_download` leads to the save
//! (the media area's `SaveTo`, on the user's click only).

use crate::theme::fonts::text;
use iced::widget::{column, container, progress_bar, row};
use iced::{Background, Border, Element, Length, Theme};

use crate::t;
use crate::theme;
use crate::widgets::button;
use crate::widgets::icon::{Icon, icon};

/// Glyph size of the file icon (logical px).
const ICON_SIZE: f32 = 24.0;

/// Longest name shown, in characters. A longer name keeps its start and its end.
pub const NAME_MAX_CHARS: usize = 32;

/// What the tile shows, as plain data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileInfo {
    /// The file name, as the sender wrote it.
    pub name: String,
    /// The size in bytes, when the event says it.
    pub size: Option<u64>,
}

/// The file tile. `progress` is the download in progress, from 0 to 1 (see [`clamp_progress`]):
/// while it is set, the tile shows a bar and its download button is disabled. Without it the
/// button sends `on_download`; without `on_download` the button is disabled too.
pub fn file_tile<'a, M: Clone + 'a>(
    info: &FileInfo,
    progress: Option<f32>,
    on_download: Option<M>,
) -> Element<'a, M> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let icon_colour = colors.icon_secondary;
    let name_colour = colors.text_primary;
    let secondary = colors.text_secondary;
    let surface = colors.bg_subtle_primary;
    let radius = tokens.radius.md;
    let space = tokens.space.x2;
    let size_text = match info.size {
        Some(bytes) => size_label(bytes),
        None => t!("w5-media-file-unknown-size"),
    };
    let mut parts = column![
        text(shorten(&info.name, NAME_MAX_CHARS))
            .size(tokens.font.size_body_md)
            .color(name_colour),
        text(size_text)
            .size(tokens.font.size_body_sm)
            .color(secondary),
    ]
    .spacing(space / 2.0);
    let on_download = match progress {
        Some(value) => {
            parts = parts.push(progress_bar(0.0..=1.0, clamp_progress(value)).girth(4.0));
            None
        }
        None => on_download,
    };
    let content = row![
        icon::<M>(Icon::Document, ICON_SIZE, icon_colour),
        parts.width(Length::Fill),
        button::secondary(&t!("w5-media-file-download"), on_download),
    ]
    .spacing(tokens.space.x3)
    .align_y(iced::alignment::Vertical::Center);
    container(content)
        .padding(tokens.space.x3)
        .width(Length::Fixed(320.0))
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

/// A download's progress, clamped to 0 to 1. Not a number (NaN) counts as 0.
pub fn clamp_progress(value: f32) -> f32 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(0.0, 1.0)
    }
}

/// The size as shown: bytes, kilobytes or megabytes, rounded up. A size that rounds up to 1024
/// KB is shown in MB.
pub fn size_label(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = 1024 * KB;
    if bytes < KB {
        t!("w5-composer-size-bytes", count = bytes)
    } else if bytes.div_ceil(KB) < KB {
        t!("w5-composer-size-kb", count = bytes.div_ceil(KB))
    } else {
        t!("w5-composer-size-mb", count = bytes.div_ceil(MB))
    }
}

/// `name` in at most `max_chars` characters: the start and the end are kept, with an ellipsis
/// in the middle (the end keeps the extension). A name that fits is returned as it is.
pub fn shorten(name: &str, max_chars: usize) -> String {
    const ELLIPSIS: char = '…';
    let chars: Vec<char> = name.chars().collect();
    let max_chars = max_chars.max(1);
    if chars.len() <= max_chars {
        return name.to_owned();
    }
    let kept = max_chars - 1;
    let head = kept.div_ceil(2);
    let tail = kept - head;
    let mut out: String = chars[..head].iter().collect();
    out.push(ELLIPSIS);
    out.extend(&chars[chars.len() - tail..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_is_shown_in_the_largest_unit_that_fits() {
        assert_eq!(size_label(0), "0 B");
        assert_eq!(size_label(1023), "1023 B");
        assert_eq!(size_label(1024), "1 KB");
        assert_eq!(size_label(1025), "2 KB", "rounded up");
        assert_eq!(size_label(3 * 1024 * 1024), "3 MB");
    }

    #[test]
    fn a_size_that_rounds_up_to_a_thousand_kilobytes_is_in_megabytes() {
        assert_eq!(size_label(1024 * 1024 - 1), "1 MB");
        assert_eq!(size_label(1024 * 1023 + 1), "1 MB");
        assert_eq!(size_label(1024 * 1023), "1023 KB");
    }

    #[test]
    fn the_progress_is_clamped_and_a_nan_is_zero() {
        assert_eq!(clamp_progress(-0.5), 0.0);
        assert_eq!(clamp_progress(0.25), 0.25);
        assert_eq!(clamp_progress(2.0), 1.0);
        assert_eq!(clamp_progress(f32::NAN), 0.0);
        assert_eq!(clamp_progress(f32::INFINITY), 1.0);
    }

    #[test]
    fn a_name_that_fits_is_kept() {
        assert_eq!(shorten("notes.txt", NAME_MAX_CHARS), "notes.txt");
        assert_eq!(shorten("abc", 3), "abc");
    }

    #[test]
    fn a_long_name_keeps_its_start_and_its_end() {
        let short = shorten("holiday-photos-from-the-mountains.jpeg", 12);
        assert_eq!(short.chars().count(), 12);
        assert!(short.starts_with("holid"), "{short}");
        assert!(short.ends_with(".jpeg"), "{short}");
        assert!(short.contains('…'));
    }

    #[test]
    fn a_tiny_limit_still_gives_one_character_and_an_ellipsis() {
        assert_eq!(shorten("abcdef", 1), "…");
        assert_eq!(shorten("abcdef", 0), "…");
        assert_eq!(shorten("abcdef", 2).chars().count(), 2);
    }

    #[test]
    fn a_name_of_accented_characters_is_cut_by_characters() {
        let name = "été-à-la-mer-très-long.pdf";
        let short = shorten(name, 10);
        assert_eq!(short.chars().count(), 10);
        assert!(short.ends_with(".pdf"), "{short}");
    }
}
