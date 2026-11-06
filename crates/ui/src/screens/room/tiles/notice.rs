//! Notice rows: one line of text with an optional detail line under it, and the centred
//! separator rows (day, read marker, beginning of the room).

use chrono::{DateTime, Local};
use iced::alignment::Horizontal;
use iced::widget::{column, container, text};
use iced::{Element, Length};

use crate::app;
use crate::theme::Tokens;

/// A notice: `main` in the secondary colour, `detail` (the reason, the core's explanation)
/// under it.
pub fn view<'a>(
    main: String,
    detail: Option<String>,
    tokens: &Tokens,
) -> Element<'a, app::Message> {
    let colour = tokens.colors.text_secondary;
    let mut lines = column![text(main).size(tokens.font.size_body_sm).color(colour)];
    if let Some(detail) = detail {
        lines = lines.push(text(detail).size(tokens.font.size_body_xs).color(colour));
    }
    container(lines).padding(tokens.space.x1).into()
}

/// A separator row: `label` centred on the line.
pub fn centred<'a>(label: String, tokens: &Tokens) -> Element<'a, app::Message> {
    container(
        text(label)
            .size(tokens.font.size_body_xs)
            .color(tokens.colors.text_secondary),
    )
    .width(Length::Fill)
    .align_x(Horizontal::Center)
    .padding(tokens.space.x2)
    .into()
}

/// The detail line of a notice: `text`, unless it is empty (then there is no detail line).
pub fn detail_of(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_owned())
}

/// The local calendar day of a timestamp (ms since the epoch), as `YYYY-MM-DD`. Empty when
/// the timestamp is out of range.
pub fn day_label(timestamp_ms: u64) -> String {
    i64::try_from(timestamp_ms)
        .ok()
        .and_then(DateTime::from_timestamp_millis)
        .map(|utc| utc.with_timezone(&Local).format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{day_label, detail_of};

    #[test]
    fn empty_text_has_no_detail_line() {
        assert_eq!(detail_of(""), None);
        assert_eq!(detail_of("spam").as_deref(), Some("spam"));
    }

    #[test]
    fn day_label_is_a_calendar_day() {
        let label = day_label(1_800_000_000_000);
        assert_eq!(label.len(), 10, "{label}");
        assert_eq!(label.matches('-').count(), 2, "{label}");
    }

    #[test]
    fn day_label_of_an_out_of_range_timestamp_is_empty() {
        assert_eq!(day_label(u64::MAX), "");
    }
}
