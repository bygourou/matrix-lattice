//! Jump to a date (F34b): the choices of the day separator menu, the date entry, and the local
//! midnights a search starts from.
//!
//! The day separator of the timeline is a button. Its menu offers the last week, the last
//! month, the beginning of the room, and "Jump to date…". The first three search for the first
//! event at or after a timestamp (`TimelineCmd::FindEventAt`). "Jump to date…" opens the date
//! entry: a dialog where the user types a day as YYYY-MM-DD.
//!
//! Every timestamp is the local midnight of its day, in the zone the caller gives. The pure
//! functions here take the time and the zone as arguments, so the room view can be tested with a
//! fixed clock.

use chrono::{DateTime, Days, Months, NaiveDate, TimeZone};
use lattice_core::api::{RequestId, RoomId};

use crate::app;
use crate::screens::room::Message as RoomMessage;
use crate::t;
use crate::widgets::modal::Dialog;
use crate::widgets::text_field::text_field;
use crate::widgets::time::{DAY_FORMAT, format_day};

/// How far back "Last week" goes, in days.
const WEEK_DAYS: u64 = 7;

/// How many hours of the day are tried for its midnight: some zones skip midnight on a DST
/// change, and the day then starts at the first hour that exists.
const MIDNIGHT_HOURS: u32 = 3;

/// The choices of the day separator menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// Seven days before today, at its local midnight.
    LastWeek,
    /// One month before today, at its local midnight (the day is clamped to the month's length).
    LastMonth,
    /// The start of the room: timestamp 0.
    Beginning,
    /// Opens the date entry.
    Date,
}

impl Choice {
    /// The entries of the menu, in order.
    pub const MENU: [Choice; 4] = [
        Choice::LastWeek,
        Choice::LastMonth,
        Choice::Beginning,
        Choice::Date,
    ];

    /// The label of the entry in the menu.
    pub fn label(self) -> String {
        match self {
            Choice::LastWeek => t!("w11-jump-last-week"),
            Choice::LastMonth => t!("w11-jump-last-month"),
            Choice::Beginning => t!("w11-jump-beginning"),
            Choice::Date => t!("w11-jump-to-date"),
        }
    }
}

/// Why a typed day is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateError {
    /// The text is not a day as YYYY-MM-DD.
    Invalid,
    /// The day is after today.
    Future,
}

/// The date entry: the text typed and the error of the last try.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Entry {
    /// The text of the field.
    pub text: String,
    /// The error of the last "Go", shown under the field until the text changes.
    pub error: Option<DateError>,
}

/// A search for an event by date, in flight: the request, the room it is for, and the day it
/// searches from, as YYYY-MM-DD.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Search {
    /// The request sent to the core; its answer is the only one this search takes.
    pub request: RequestId,
    /// The room searched.
    pub room: RoomId,
    /// The day the search starts from, as YYYY-MM-DD, for the notice. `None` for "The
    /// beginning", which starts from no day.
    pub day: Option<String>,
}

/// What the room view tells the user about a jump that did not happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    /// No event at or after the day, as YYYY-MM-DD. `None` for "The beginning": the room has
    /// no event at all.
    NoMessages(Option<String>),
    /// The search failed.
    Failed,
    /// The event of a jump (a search hit, a reply quote, a permalink) cannot be loaded: it may
    /// be deleted, or the user may not have access to it.
    EventUnavailable,
    /// The return to the live end ("Jump to present") failed: the timeline stays focused on its
    /// event.
    PresentFailed,
}

/// Messages of the date entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    /// The field changed.
    Input(String),
    /// Go: the typed day is searched, or refused with an error line.
    Submit,
    /// Cancel, or a click outside the dialog.
    Dismiss,
}

/// The timestamp (ms since the Unix epoch) a menu choice searches from, for the time `now_ms`
/// in `tz`. `None` for [`Choice::Date`], which takes its day from the date entry, and when the
/// time is out of range.
pub fn target_ms<Tz: TimeZone>(choice: Choice, now_ms: u64, tz: &Tz) -> Option<u64> {
    let today = day_of_ms(now_ms, tz)?;
    match choice {
        Choice::LastWeek => day_ms(today.checked_sub_days(Days::new(WEEK_DAYS))?, tz),
        Choice::LastMonth => day_ms(today.checked_sub_months(Months::new(1))?, tz),
        Choice::Beginning => Some(0),
        Choice::Date => None,
    }
}

/// The local day of the time `ms` in `tz`. `None` when the time is out of range.
pub fn day_of_ms<Tz: TimeZone>(ms: u64, tz: &Tz) -> Option<NaiveDate> {
    let utc = DateTime::from_timestamp_millis(i64::try_from(ms).ok()?)?;
    Some(utc.with_timezone(tz).date_naive())
}

/// The local midnight of `day` in `tz`, in ms since the Unix epoch. A midnight before 1970 is
/// 0, the start of every room: the search from there finds the first event. `None` when the
/// day has no midnight in `tz` or is out of range.
pub fn day_ms<Tz: TimeZone>(day: NaiveDate, tz: &Tz) -> Option<u64> {
    let midnight = (0..MIDNIGHT_HOURS).find_map(|hour| {
        let naive = day.and_hms_opt(hour, 0, 0)?;
        tz.from_local_datetime(&naive).earliest()
    })?;
    Some(u64::try_from(midnight.timestamp_millis()).unwrap_or(0))
}

/// The local day of the time `ms` in `tz`, as YYYY-MM-DD. Empty when the time is out of range.
pub fn day_label<Tz: TimeZone>(ms: u64, tz: &Tz) -> String {
    day_of_ms(ms, tz).map(format_day).unwrap_or_default()
}

/// Reads a day typed as YYYY-MM-DD. It is refused when it is not a day, or when it is after
/// `today`.
pub fn parse_day(text: &str, today: NaiveDate) -> Result<NaiveDate, DateError> {
    let day = NaiveDate::parse_from_str(text.trim(), DAY_FORMAT).map_err(|_| DateError::Invalid)?;
    if day > today {
        Err(DateError::Future)
    } else {
        Ok(day)
    }
}

/// The line shown under the field for `error`.
pub fn error_text(error: DateError) -> String {
    match error {
        DateError::Invalid => t!("w11-jump-invalid"),
        DateError::Future => t!("w11-jump-future"),
    }
}

/// The date entry as a dialog: the field with its error line, and the Go and Cancel buttons.
pub fn dialog<'a>(entry: &'a Entry) -> Dialog<'a, app::Message> {
    let label = t!("w11-jump-date-label");
    let placeholder = t!("w11-jump-date-placeholder");
    let mut field = text_field(Some(label.as_str()), &entry.text, &placeholder, |text| {
        message(Message::Input(text))
    })
    .on_submit(message(Message::Submit));
    let error = entry.error.map(error_text);
    if let Some(error) = error.as_deref() {
        field = field.error(error);
    }
    Dialog::new(t!("w11-jump-dialog-title"), field)
        .primary(t!("w11-jump-go"), Some(message(Message::Submit)))
        .secondary(t!("w11-jump-cancel"), Some(message(Message::Dismiss)))
}

/// The date entry message as an app message.
fn message(message: Message) -> app::Message {
    app::Message::Room(RoomMessage::Date(message))
}

#[cfg(test)]
mod tests {
    use chrono::{FixedOffset, MappedLocalTime, NaiveDateTime, Timelike, Utc};

    use super::*;

    /// The ms since the epoch of `at` (a UTC time).
    fn ms_of(at: DateTime<Utc>) -> u64 {
        u64::try_from(at.timestamp_millis()).unwrap()
    }

    /// The ms of 2026-03-31 12:00 UTC.
    fn march_noon_utc() -> u64 {
        ms_of(Utc.with_ymd_and_hms(2026, 3, 31, 12, 0, 0).unwrap())
    }

    fn ymd(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).unwrap()
    }

    #[test]
    fn last_week_is_seven_days_before_at_local_midnight() {
        let tz = FixedOffset::east_opt(2 * 3600).unwrap();
        // 2026-03-31 12:00 UTC is 14:00 at UTC+2: today is the 31st, last week the 24th.
        // The midnight of the 24th at UTC+2 is 2026-03-23 22:00 UTC.
        let expected = ms_of(Utc.with_ymd_and_hms(2026, 3, 23, 22, 0, 0).unwrap());
        assert_eq!(day_ms(ymd(2026, 3, 24), &tz), Some(expected));
        assert_eq!(
            target_ms(Choice::LastWeek, march_noon_utc(), &tz),
            Some(expected)
        );
    }

    #[test]
    fn last_month_clamps_the_day_to_the_month_length() {
        let tz = Utc;
        // 2026-03-31 minus one month is 2026-02-28, not an invalid day.
        assert_eq!(
            target_ms(Choice::LastMonth, march_noon_utc(), &tz),
            day_ms(ymd(2026, 2, 28), &tz)
        );
    }

    #[test]
    fn beginning_is_timestamp_zero_and_date_has_no_target() {
        let tz = Utc;
        assert_eq!(target_ms(Choice::Beginning, march_noon_utc(), &tz), Some(0));
        assert_eq!(target_ms(Choice::Date, march_noon_utc(), &tz), None);
    }

    #[test]
    fn day_ms_is_the_local_midnight() {
        let tz = FixedOffset::west_opt(5 * 3600).unwrap();
        // 2026-01-10 00:00 at UTC-5 is 05:00 UTC.
        let expected = ms_of(Utc.with_ymd_and_hms(2026, 1, 10, 5, 0, 0).unwrap());
        assert_eq!(day_ms(ymd(2026, 1, 10), &tz), Some(expected));
    }

    #[test]
    fn day_label_is_the_local_day() {
        let tz = FixedOffset::east_opt(3600).unwrap();
        // 2026-03-31 23:30 UTC is 2026-04-01 00:30 at UTC+1.
        let ms = ms_of(Utc.with_ymd_and_hms(2026, 3, 31, 23, 30, 0).unwrap());
        assert_eq!(day_label(ms, &tz), "2026-04-01");
    }

    #[test]
    fn parse_day_accepts_a_past_day_and_today() {
        let today = ymd(2026, 11, 10);
        assert_eq!(parse_day("2026-11-10", today), Ok(today));
        assert_eq!(parse_day(" 2026-01-02 ", today), Ok(ymd(2026, 1, 2)));
    }

    #[test]
    fn parse_day_refuses_an_invalid_day() {
        let today = ymd(2026, 11, 10);
        assert_eq!(parse_day("2026-02-30", today), Err(DateError::Invalid));
        assert_eq!(parse_day("next tuesday", today), Err(DateError::Invalid));
        assert_eq!(parse_day("", today), Err(DateError::Invalid));
    }

    #[test]
    fn parse_day_refuses_a_future_day() {
        let today = ymd(2026, 11, 10);
        assert_eq!(parse_day("2026-11-11", today), Err(DateError::Future));
    }

    #[test]
    fn parse_day_accepts_a_leap_day_and_refuses_it_when_not_leap() {
        let today = ymd(2026, 11, 10);
        assert_eq!(parse_day("2024-02-29", today), Ok(ymd(2024, 2, 29)));
        assert_eq!(parse_day("2026-02-29", today), Err(DateError::Invalid));
    }

    #[test]
    fn last_month_from_january_goes_to_the_same_day_of_december() {
        let tz = Utc;
        let now = ms_of(Utc.with_ymd_and_hms(2026, 1, 15, 12, 0, 0).unwrap());
        assert_eq!(
            target_ms(Choice::LastMonth, now, &tz),
            day_ms(ymd(2025, 12, 15), &tz)
        );
    }

    #[test]
    fn last_week_from_early_january_crosses_the_year() {
        let tz = Utc;
        let now = ms_of(Utc.with_ymd_and_hms(2026, 1, 3, 12, 0, 0).unwrap());
        assert_eq!(
            target_ms(Choice::LastWeek, now, &tz),
            day_ms(ymd(2025, 12, 27), &tz)
        );
    }

    #[test]
    fn midnight_before_1970_is_the_start_of_the_room() {
        assert_eq!(day_ms(ymd(1969, 12, 31), &Utc), Some(0));
    }

    /// A zone whose midnight of 2026-03-29 does not exist (the clocks jump over it, as in some
    /// zones at a DST change). Every other local time is UTC+1.
    #[derive(Debug, Clone, Copy)]
    struct GapZone;

    impl GapZone {
        fn offset() -> FixedOffset {
            FixedOffset::east_opt(3600).unwrap()
        }
    }

    impl TimeZone for GapZone {
        type Offset = FixedOffset;

        fn from_offset(_: &FixedOffset) -> Self {
            GapZone
        }

        fn offset_from_local_date(&self, _: &NaiveDate) -> MappedLocalTime<FixedOffset> {
            MappedLocalTime::Single(GapZone::offset())
        }

        fn offset_from_local_datetime(
            &self,
            local: &NaiveDateTime,
        ) -> MappedLocalTime<FixedOffset> {
            if local.date() == ymd(2026, 3, 29) && local.hour() == 0 {
                MappedLocalTime::None
            } else {
                MappedLocalTime::Single(GapZone::offset())
            }
        }

        fn offset_from_utc_date(&self, _: &NaiveDate) -> FixedOffset {
            GapZone::offset()
        }

        fn offset_from_utc_datetime(&self, _: &NaiveDateTime) -> FixedOffset {
            GapZone::offset()
        }
    }

    #[test]
    fn midnight_skipped_by_a_dst_change_starts_at_the_first_hour_that_exists() {
        // 01:00 at UTC+1 is 2026-03-29 00:00 UTC.
        let expected = ms_of(Utc.with_ymd_and_hms(2026, 3, 29, 0, 0, 0).unwrap());
        assert_eq!(day_ms(ymd(2026, 3, 29), &GapZone), Some(expected));
    }
}
