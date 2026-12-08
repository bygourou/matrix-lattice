//! Notice rows: one line of text with an optional detail line under it, and the centred
//! separator rows (day, read marker, beginning of the room).

use crate::theme::fonts::text;
use chrono::TimeZone;
use iced::alignment::Horizontal;
use iced::widget::{column, container};
use iced::{Element, Length};

use lattice_core::api::crypto::UtdReason;

use crate::app;
use crate::t;
use crate::theme::Tokens;
use crate::widgets::rich_text::emoji;
use crate::widgets::time::date_separator;

/// A notice: `main` in the secondary colour, `detail` (the reason, the core's explanation)
/// under it.
pub fn view<'a>(
    main: String,
    detail: Option<String>,
    tokens: &Tokens,
) -> Element<'a, app::Message> {
    let colour = tokens.colors.text_secondary;
    let mut lines = column![
        emoji::text(&main)
            .size(tokens.font.size_body_sm)
            .color(colour)
    ];
    if let Some(detail) = detail {
        lines = lines.push(
            emoji::text(&detail)
                .size(tokens.font.size_body_xs)
                .color(colour),
        );
    }
    container(lines).padding(tokens.space.x1).into()
}

/// The line and detail of an undecryptable event, worded from its typed cause; `reason` is
/// the core's explanation. Only the generic causes show the reason as the detail line: the
/// others have their own line, which says what to do.
pub fn utd(cause: &UtdReason, reason: &str) -> (String, Option<String>) {
    match cause {
        UtdReason::SentBeforeJoined => (t!("w6-tile-utd-sent-before-joined"), None),
        UtdReason::HistoricalNoBackup => (t!("w6-tile-utd-historical-no-backup"), None),
        UtdReason::HistoricalUnverifiedDevice => {
            (t!("w6-tile-utd-historical-unverified-device"), None)
        }
        UtdReason::WithheldUnverifiedDevice => (t!("w6-tile-utd-withheld-unverified-device"), None),
        UtdReason::SenderIdentityChanged => (t!("w6-tile-utd-identity-changed"), None),
        UtdReason::SenderDeviceUnsigned => (t!("w6-tile-utd-unsigned-device"), None),
        UtdReason::Unknown | UtdReason::WithheldBySender | UtdReason::SenderDeviceUnknown => {
            (t!("w6-tile-utd"), detail_of(reason))
        }
    }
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

/// The label of a day divider: the shared date separator of `timestamp_ms`, read at `now` (ms
/// since the epoch) in `tz`. The view passes `now_ms()` and `local_zone()`.
pub fn day_label<Tz: TimeZone>(timestamp_ms: u64, now: u64, tz: &Tz) -> String {
    date_separator(timestamp_ms, now, tz)
}

#[cfg(test)]
mod tests {
    use chrono::{TimeZone, Utc};

    use lattice_core::api::crypto::UtdReason;

    use super::{day_label, detail_of, utd};
    use crate::widgets::time::fixed_zone;

    /// Milliseconds since the epoch of a UTC wall-clock time.
    fn at(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> u64 {
        let utc = Utc
            .with_ymd_and_hms(y, mo, d, h, mi, 0)
            .single()
            .expect("valid date");
        u64::try_from(utc.timestamp_millis()).expect("after 1970")
    }

    #[test]
    fn empty_text_has_no_detail_line() {
        assert_eq!(detail_of(""), None);
        assert_eq!(detail_of("spam").as_deref(), Some("spam"));
    }

    #[test]
    fn day_divider_says_today_for_now() {
        let tz = fixed_zone(2);
        // 12:00 on 16 Oct in +02:00.
        let now = at(2024, 10, 16, 10, 0);
        assert_eq!(day_label(now, now, &tz), "Today");
        // 09:30 the same day, in the same zone.
        assert_eq!(day_label(at(2024, 10, 16, 7, 30), now, &tz), "Today");
        assert_eq!(day_label(at(2024, 10, 15, 10, 0), now, &tz), "Yesterday");
    }

    #[test]
    fn day_divider_of_an_out_of_range_timestamp_is_empty() {
        let tz = fixed_zone(2);
        assert_eq!(day_label(u64::MAX, at(2024, 10, 16, 10, 0), &tz), "");
    }

    #[test]
    fn utd_wording_unknown() {
        // Generic: the core's reason is the detail line.
        let (line, detail) = utd(&UtdReason::Unknown, "no key");
        assert_eq!(line, "Unable to decrypt message");
        assert_eq!(detail.as_deref(), Some("no key"));
        assert_eq!(utd(&UtdReason::Unknown, "").1, None);
    }

    #[test]
    fn utd_wording_sent_before_joined() {
        let (line, detail) = utd(&UtdReason::SentBeforeJoined, "x");
        assert_eq!(line, "You don't have access to this message");
        assert_eq!(detail, None);
    }

    #[test]
    fn utd_wording_historical() {
        let (line, detail) = utd(&UtdReason::HistoricalNoBackup, "x");
        assert_eq!(line, "Historical messages are not available on this device");
        assert_eq!(detail, None);

        let (line, detail) = utd(&UtdReason::HistoricalUnverifiedDevice, "x");
        assert_eq!(
            line,
            "You need to verify this device for access to historical messages"
        );
        assert_eq!(detail, None);
    }

    #[test]
    fn utd_wording_withheld() {
        let (line, detail) = utd(&UtdReason::WithheldUnverifiedDevice, "x");
        assert_eq!(
            line,
            "The sender has blocked you from receiving this message because your device is unverified"
        );
        assert_eq!(detail, None);

        // Withheld on purpose: generic line, the reason is the detail.
        let (line, detail) = utd(&UtdReason::WithheldBySender, "sender policy");
        assert_eq!(line, "Unable to decrypt message");
        assert_eq!(detail.as_deref(), Some("sender policy"));
    }

    #[test]
    fn utd_wording_sender_identity_changed() {
        let (line, detail) = utd(&UtdReason::SenderIdentityChanged, "x");
        assert_eq!(line, "Sender's verified digital identity was reset");
        assert_eq!(detail, None);
    }

    #[test]
    fn utd_wording_unverified_sender_device() {
        let (line, detail) = utd(&UtdReason::SenderDeviceUnsigned, "x");
        assert_eq!(line, "Sent from an insecure device.");
        assert_eq!(detail, None);

        // Unknown device: generic line, the reason is the detail.
        let (line, detail) = utd(&UtdReason::SenderDeviceUnknown, "unknown device");
        assert_eq!(line, "Unable to decrypt message");
        assert_eq!(detail.as_deref(), Some("unknown device"));
    }
}
