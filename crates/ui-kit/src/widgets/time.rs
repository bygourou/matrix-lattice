//! Local-time labels of timestamps: the room list rows, the timeline and its date separators,
//! and the tooltip of a timestamp (shared helper, W5).
//!
//! Every function takes the zone explicitly (`tz`, usually [`local_zone`]), so the labels are
//! testable with a fixed offset. Days are local calendar days of `tz`. A timestamp that chrono
//! cannot represent gives an empty string, never a panic.
//!
//! The rules:
//! - room list ([`room_list_label`]): today the clock; 1 to 6 days ago the short weekday
//!   (`Mon`); otherwise `12 Oct`, or `12 Oct 2024` when the year differs from now's.
//! - date separator ([`date_separator`]): `Today`, `Yesterday`, the weekday for 2 to 6 days
//!   ago (`Monday`), otherwise `Wednesday, 12 October`, with the year when it differs.
//! - timeline ([`timeline_time`], the clock) and tooltip ([`full_timestamp`],
//!   `Wed, 12 Oct 2024, 14:07:09`).
//! - a timestamp after now (clock skew) is never "Yesterday": the same day shows the clock
//!   (or `Today`), any other day its date.
//!
//! This module is the single source of local time formatting: every screen that shows a time
//! or a date calls it (room list through [`room_list_label`], timeline and separators, tooltips),
//! and none formats one on its own. The names and clock parts are Fluent messages in
//! `i18n/en/w5.ftl` (`w5-time-*`).

use chrono::{
    DateTime, Datelike, Days, FixedOffset, Local, NaiveDate, NaiveTime, Offset, TimeDelta,
    TimeZone, Timelike, Utc, Weekday,
};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::t;

/// How clock times are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockFormat {
    /// `14:07`, the 24-hour clock.
    H24,
    /// `2:07 PM`, the 12-hour clock.
    H12,
}

/// Days back from today that still show a weekday in the room list.
const WEEKDAY_DAYS: i64 = 6;

/// The current time, milliseconds since the Unix epoch. A clock before 1970 reads as 0.
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

/// The zone of this machine.
pub fn local_zone() -> Local {
    Local
}

/// A zone with a fixed offset of `hours` from UTC, for tests and the gallery (which has no
/// chrono dependency). Hours out of range give UTC.
pub fn fixed_zone(hours: i32) -> FixedOffset {
    FixedOffset::east_opt(hours.saturating_mul(3600)).unwrap_or_else(|| Utc.fix())
}

/// Format of a calendar day typed or shown as text: `2026-03-31`.
pub const DAY_FORMAT: &str = "%Y-%m-%d";

/// The calendar day `day` as `2026-03-31` ([`DAY_FORMAT`]).
pub fn format_day(day: NaiveDate) -> String {
    day.format(DAY_FORMAT).to_string()
}

/// The clock of `ts_ms` in `tz`: `14:07` or `2:07 PM`. Empty when out of range.
pub fn clock<Tz: TimeZone>(ts_ms: u64, tz: &Tz, format: ClockFormat) -> String {
    at(ts_ms, tz)
        .map(|dt| clock_of(&dt, format, false))
        .unwrap_or_default()
}

/// The clock of a message in a timeline. Same as [`clock`].
pub fn timeline_time<Tz: TimeZone>(ts_ms: u64, tz: &Tz, format: ClockFormat) -> String {
    clock(ts_ms, tz, format)
}

/// The room list label of a last activity at `ts_ms`, seen at `now_ms`, in `tz`:
/// the clock today, the short weekday within the last 6 days, otherwise `12 Oct`, or
/// `12 Oct 2024` when the year differs from now's. Empty when out of range.
pub fn room_list_label<Tz: TimeZone>(
    ts_ms: u64,
    now_ms: u64,
    tz: &Tz,
    format: ClockFormat,
) -> String {
    let Some((dt, now)) = pair(ts_ms, now_ms, tz) else {
        return String::new();
    };
    match days_before(&now, &dt) {
        0 => clock_of(&dt, format, false),
        days if (1..=WEEKDAY_DAYS).contains(&days) => weekday_short(dt.weekday()),
        _ => short_date(&dt, &now),
    }
}

/// The date separator above the timeline messages of `ts_ms`, seen at `now_ms`, in `tz`:
/// `Today`, `Yesterday`, the weekday for 2 to 6 days ago, otherwise `Wednesday, 12 October`
/// (with the year when it differs from now's). Empty when out of range.
pub fn date_separator<Tz: TimeZone>(ts_ms: u64, now_ms: u64, tz: &Tz) -> String {
    let Some((dt, now)) = pair(ts_ms, now_ms, tz) else {
        return String::new();
    };
    match days_before(&now, &dt) {
        0 => t!("w5-time-today"),
        1 => t!("w5-time-yesterday"),
        days if (2..=WEEKDAY_DAYS).contains(&days) => weekday_long(dt.weekday()),
        _ => long_date(&dt, &now),
    }
}

/// The full timestamp of `ts_ms` in `tz`, for tooltips: `Wed, 12 Oct 2024, 14:07:09`. Empty
/// when out of range.
pub fn full_timestamp<Tz: TimeZone>(ts_ms: u64, tz: &Tz, format: ClockFormat) -> String {
    let Some(dt) = at(ts_ms, tz) else {
        return String::new();
    };
    let date = t!(
        "w5-time-timestamp-date",
        weekday = weekday_short(dt.weekday()),
        day = dt.day(),
        month = month_short(dt.month()),
        year = dt.year(),
    );
    let time = clock_of(&dt, format, true);
    t!("w5-time-timestamp", date = date, time = time)
}

/// The moment `ts_ms`, past or to come, as a sentence names it at `now_ms`: `Today at 14:07`,
/// `Tomorrow at 09:00`, `Yesterday at 14:07`, otherwise `Mon 12 Oct at 09:00`, with the year when it
/// differs from now's. Empty when out of range.
pub fn moment_label<Tz: TimeZone>(ts_ms: u64, now_ms: u64, tz: &Tz, format: ClockFormat) -> String {
    let Some((dt, now)) = pair(ts_ms, now_ms, tz) else {
        return String::new();
    };
    let day = match days_before(&now, &dt) {
        0 => t!("w5-time-today"),
        1 => t!("w5-time-yesterday"),
        -1 => t!("w5-time-tomorrow"),
        _ => t!(
            "w5-time-weekday-date",
            weekday = weekday_short(dt.weekday()),
            date = short_date(&dt, &now)
        ),
    };
    t!(
        "w5-time-day-at",
        day = day,
        time = clock_of(&dt, format, false)
    )
}

/// The moment, in milliseconds since the epoch, at which the clocks of `tz` show `hour`:00 on the
/// calendar day `days` after the one of `now_ms`. Not `days` times 24 hours: a day can last 23 or 25.
/// It can be before `now_ms` when `days` is 0.
pub fn day_hour<Tz: TimeZone>(now_ms: u64, days: u64, hour: u32, tz: &Tz) -> Option<u64> {
    let day = at(now_ms, tz)?
        .date_naive()
        .checked_add_days(Days::new(days))?;
    wall_clock(day, NaiveTime::from_hms_opt(hour, 0, 0)?, tz)
}

/// The days from the day of `now_ms` to the next Monday: 7 on a Monday.
pub fn days_to_monday<Tz: TimeZone>(now_ms: u64, tz: &Tz) -> Option<u64> {
    let today = at(now_ms, tz)?.weekday();
    Some(7 - u64::from(today.num_days_from_monday()))
}

/// The day of `ts_ms` as text the user can edit: `2026-03-31` ([`DAY_FORMAT`]).
pub fn day_text<Tz: TimeZone>(ts_ms: u64, tz: &Tz) -> String {
    at(ts_ms, tz)
        .map(|dt| format_day(dt.date_naive()))
        .unwrap_or_default()
}

/// The clock of `ts_ms` as text the user can edit: `09:30`.
pub fn clock_text<Tz: TimeZone>(ts_ms: u64, tz: &Tz) -> String {
    at(ts_ms, tz)
        .map(|dt| format!("{:02}:{:02}", dt.hour(), dt.minute()))
        .unwrap_or_default()
}

/// The moment typed as a day (`2026-03-31`) and a time (`9:30`, `21:30` or `9:30 PM`). `None` when
/// either is not written that way.
pub fn typed_moment<Tz: TimeZone>(day: &str, clock: &str, tz: &Tz) -> Option<u64> {
    let day = NaiveDate::parse_from_str(day.trim(), DAY_FORMAT).ok()?;
    let clock = clock.trim();
    let clock = ["%H:%M", "%I:%M %p", "%I:%M%p"]
        .iter()
        .find_map(|format| NaiveTime::parse_from_str(clock, format).ok())?;
    wall_clock(day, clock, tz)
}

/// The moment the clocks of `tz` show `clock` on `day`. A time shown twice (the clocks go back) is
/// the first one; a time skipped (they go forward) is the first quarter of an hour after it that
/// exists.
fn wall_clock<Tz: TimeZone>(day: NaiveDate, clock: NaiveTime, tz: &Tz) -> Option<u64> {
    /// A day has 96 quarters: the longest gap ever was one day.
    const QUARTERS: i64 = 97;
    let wanted = day.and_time(clock);
    let found = (0..=QUARTERS).find_map(|quarters| {
        let shown = wanted.checked_add_signed(TimeDelta::minutes(quarters * 15))?;
        tz.from_local_datetime(&shown).earliest()
    })?;
    u64::try_from(found.timestamp_millis()).ok()
}

/// `ts_ms` in `tz`, or `None` when chrono cannot represent it.
fn at<Tz: TimeZone>(ts_ms: u64, tz: &Tz) -> Option<DateTime<Tz>> {
    let ms = i64::try_from(ts_ms).ok()?;
    DateTime::<Utc>::from_timestamp_millis(ms).map(|utc| utc.with_timezone(tz))
}

/// `ts_ms` and `now_ms` in `tz`, when both are in range.
fn pair<Tz: TimeZone>(ts_ms: u64, now_ms: u64, tz: &Tz) -> Option<(DateTime<Tz>, DateTime<Tz>)> {
    Some((at(ts_ms, tz)?, at(now_ms, tz)?))
}

/// Local calendar days from `dt` back to `now`: 0 is today, 1 yesterday, negative the future.
fn days_before<Tz: TimeZone>(now: &DateTime<Tz>, dt: &DateTime<Tz>) -> i64 {
    now.date_naive()
        .signed_duration_since(dt.date_naive())
        .num_days()
}

/// The clock of `dt`, with the seconds when asked.
fn clock_of<Tz: TimeZone>(dt: &DateTime<Tz>, format: ClockFormat, seconds: bool) -> String {
    let minute = format!("{:02}", dt.minute());
    let second = format!("{:02}", dt.second());
    match format {
        ClockFormat::H24 => {
            let hour = format!("{:02}", dt.hour());
            if seconds {
                t!(
                    "w5-time-clock-24-seconds",
                    hour = hour,
                    minute = minute,
                    second = second
                )
            } else {
                t!("w5-time-clock-24", hour = hour, minute = minute)
            }
        }
        ClockFormat::H12 => {
            let period = if dt.hour() < 12 {
                t!("w5-time-am")
            } else {
                t!("w5-time-pm")
            };
            let hour = match dt.hour() % 12 {
                0 => 12,
                h => h,
            };
            if seconds {
                t!(
                    "w5-time-clock-12-seconds",
                    hour = hour,
                    minute = minute,
                    second = second,
                    period = period,
                )
            } else {
                t!(
                    "w5-time-clock-12",
                    hour = hour,
                    minute = minute,
                    period = period
                )
            }
        }
    }
}

/// `12 Oct`, or `12 Oct 2024` when the year of `dt` differs from `now`'s.
fn short_date<Tz: TimeZone>(dt: &DateTime<Tz>, now: &DateTime<Tz>) -> String {
    let day = dt.day();
    let month = month_short(dt.month());
    if dt.year() == now.year() {
        t!("w5-time-date-short", day = day, month = month)
    } else {
        t!(
            "w5-time-date-short-year",
            day = day,
            month = month,
            year = dt.year()
        )
    }
}

/// `Wednesday, 12 October`, or with the year when it differs from `now`'s.
fn long_date<Tz: TimeZone>(dt: &DateTime<Tz>, now: &DateTime<Tz>) -> String {
    let weekday = weekday_long(dt.weekday());
    let day = dt.day();
    let month = month_long(dt.month());
    if dt.year() == now.year() {
        t!(
            "w5-time-date-long",
            weekday = weekday,
            day = day,
            month = month
        )
    } else {
        t!(
            "w5-time-date-long-year",
            weekday = weekday,
            day = day,
            month = month,
            year = dt.year(),
        )
    }
}

/// The full weekday name, e.g. `Wednesday`.
fn weekday_long(day: Weekday) -> String {
    match day {
        Weekday::Sun => t!("w5-time-weekday-sun"),
        Weekday::Mon => t!("w5-time-weekday-mon"),
        Weekday::Tue => t!("w5-time-weekday-tue"),
        Weekday::Wed => t!("w5-time-weekday-wed"),
        Weekday::Thu => t!("w5-time-weekday-thu"),
        Weekday::Fri => t!("w5-time-weekday-fri"),
        Weekday::Sat => t!("w5-time-weekday-sat"),
    }
}

/// The short weekday name, e.g. `Wed`.
fn weekday_short(day: Weekday) -> String {
    match day {
        Weekday::Sun => t!("w5-time-weekday-short-sun"),
        Weekday::Mon => t!("w5-time-weekday-short-mon"),
        Weekday::Tue => t!("w5-time-weekday-short-tue"),
        Weekday::Wed => t!("w5-time-weekday-short-wed"),
        Weekday::Thu => t!("w5-time-weekday-short-thu"),
        Weekday::Fri => t!("w5-time-weekday-short-fri"),
        Weekday::Sat => t!("w5-time-weekday-short-sat"),
    }
}

/// The full month name for `month` (1 to 12), e.g. `October`.
fn month_long(month: u32) -> String {
    match month {
        1 => t!("w5-time-month-jan"),
        2 => t!("w5-time-month-feb"),
        3 => t!("w5-time-month-mar"),
        4 => t!("w5-time-month-apr"),
        5 => t!("w5-time-month-may"),
        6 => t!("w5-time-month-jun"),
        7 => t!("w5-time-month-jul"),
        8 => t!("w5-time-month-aug"),
        9 => t!("w5-time-month-sep"),
        10 => t!("w5-time-month-oct"),
        11 => t!("w5-time-month-nov"),
        _ => t!("w5-time-month-dec"),
    }
}

/// The short month name for `month` (1 to 12), e.g. `Oct`.
fn month_short(month: u32) -> String {
    match month {
        1 => t!("w5-time-month-short-jan"),
        2 => t!("w5-time-month-short-feb"),
        3 => t!("w5-time-month-short-mar"),
        4 => t!("w5-time-month-short-apr"),
        5 => t!("w5-time-month-short-may"),
        6 => t!("w5-time-month-short-jun"),
        7 => t!("w5-time-month-short-jul"),
        8 => t!("w5-time-month-short-aug"),
        9 => t!("w5-time-month-short-sep"),
        10 => t!("w5-time-month-short-oct"),
        11 => t!("w5-time-month-short-nov"),
        _ => t!("w5-time-month-short-dec"),
    }
}

#[cfg(test)]
mod tests {
    use chrono::{FixedOffset, NaiveDate};

    use super::*;

    /// The zone of most tests: +02:00.
    fn plus_two() -> FixedOffset {
        fixed_zone(2)
    }

    /// The zone of the midnight test: +10:00.
    fn plus_ten() -> FixedOffset {
        fixed_zone(10)
    }

    /// Milliseconds since the epoch of a wall-clock time in `tz`.
    fn local_ms<Tz: TimeZone>(tz: &Tz, y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> u64 {
        let naive = NaiveDate::from_ymd_opt(y, mo, d)
            .unwrap()
            .and_hms_opt(h, mi, s)
            .unwrap();
        let ms = naive
            .and_local_timezone(tz.clone())
            .single()
            .unwrap()
            .timestamp_millis();
        u64::try_from(ms).unwrap()
    }

    /// Milliseconds of a UTC wall-clock time.
    fn utc_ms(y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> u64 {
        local_ms(&Utc, y, mo, d, h, mi, s)
    }

    /// A zone like Paris in 2026: +01:00, +02:00 from 29 March 02:00 to 25 October 03:00, local.
    #[derive(Clone, Copy, Debug)]
    struct Summer;

    impl TimeZone for Summer {
        type Offset = FixedOffset;

        fn from_offset(_: &FixedOffset) -> Self {
            Self
        }

        fn offset_from_local_date(&self, day: &NaiveDate) -> chrono::MappedLocalTime<FixedOffset> {
            self.offset_from_local_datetime(&day.and_time(NaiveTime::MIN))
        }

        fn offset_from_local_datetime(
            &self,
            local: &chrono::NaiveDateTime,
        ) -> chrono::MappedLocalTime<FixedOffset> {
            let hour = |mo, d, h| {
                NaiveDate::from_ymd_opt(2026, mo, d)
                    .unwrap()
                    .and_hms_opt(h, 0, 0)
                    .unwrap()
            };
            let (winter, summer) = (fixed_zone(1), fixed_zone(2));
            if *local < hour(3, 29, 2) || *local >= hour(10, 25, 3) {
                chrono::MappedLocalTime::Single(winter)
            } else if *local < hour(3, 29, 3) {
                chrono::MappedLocalTime::None
            } else if *local < hour(10, 25, 2) {
                chrono::MappedLocalTime::Single(summer)
            } else {
                chrono::MappedLocalTime::Ambiguous(summer, winter)
            }
        }

        fn offset_from_utc_date(&self, day: &NaiveDate) -> FixedOffset {
            self.offset_from_utc_datetime(&day.and_time(NaiveTime::MIN))
        }

        fn offset_from_utc_datetime(&self, utc: &chrono::NaiveDateTime) -> FixedOffset {
            let one = |mo, d| {
                NaiveDate::from_ymd_opt(2026, mo, d)
                    .unwrap()
                    .and_hms_opt(1, 0, 0)
                    .unwrap()
            };
            fixed_zone(if (one(3, 29)..one(10, 25)).contains(utc) {
                2
            } else {
                1
            })
        }
    }

    #[test]
    fn tomorrow_at_nine_is_nine_on_the_clock_across_a_clock_change() {
        // 23 and 25 hour days: 07:00 UTC once in summer time, 08:00 UTC in winter time.
        let spring = utc_ms(2026, 3, 28, 20, 0, 0);
        assert_eq!(
            day_hour(spring, 1, 9, &Summer),
            Some(utc_ms(2026, 3, 29, 7, 0, 0))
        );
        let autumn = utc_ms(2026, 10, 24, 20, 0, 0);
        assert_eq!(
            day_hour(autumn, 1, 9, &Summer),
            Some(utc_ms(2026, 10, 25, 8, 0, 0))
        );
        // Just before midnight, local: tomorrow is still the next calendar day.
        let late = utc_ms(2026, 6, 10, 21, 59, 0);
        assert_eq!(
            day_hour(late, 1, 9, &Summer),
            Some(utc_ms(2026, 6, 11, 7, 0, 0))
        );
    }

    #[test]
    fn typed_time_in_a_clock_change_is_a_moment_that_exists() {
        // 02:30 does not exist on 29 March: 03:00 summer time is 01:00 UTC.
        assert_eq!(
            typed_moment("2026-03-29", "02:30", &Summer),
            Some(utc_ms(2026, 3, 29, 1, 0, 0))
        );
        // 02:30 happens twice on 25 October: the first one, in summer time.
        assert_eq!(
            typed_moment("2026-10-25", "02:30", &Summer),
            Some(utc_ms(2026, 10, 25, 0, 30, 0))
        );
    }

    #[test]
    fn typed_time_reads_both_clocks_and_refuses_the_rest() {
        let half_past_nine = |h| Some(local_ms(&plus_two(), 2026, 12, 1, h, 30, 0));
        for (typed, hour) in [
            ("9:30", 9),
            (" 09:30 ", 9),
            ("21:30", 21),
            ("9:30 PM", 21),
            ("9:30pm", 21),
        ] {
            assert_eq!(
                typed_moment("2026-12-01", typed, &plus_two()),
                half_past_nine(hour),
                "{typed}"
            );
        }
        for (day, clock) in [
            ("01/12/2026", "09:30"),
            ("2026-12-01", "9h30"),
            ("2026-02-30", "09:30"),
            ("", ""),
        ] {
            assert_eq!(typed_moment(day, clock, &plus_two()), None);
        }
    }

    #[test]
    fn edited_texts_read_back_as_the_same_moment() {
        let at = local_ms(&plus_two(), 2026, 12, 1, 9, 5, 0);
        let (day, clock) = (day_text(at, &plus_two()), clock_text(at, &plus_two()));
        assert_eq!((day.as_str(), clock.as_str()), ("2026-12-01", "09:05"));
        assert_eq!(typed_moment(&day, &clock, &plus_two()), Some(at));
    }

    #[test]
    fn next_monday_is_never_today() {
        // 26 October 2026 is a Monday.
        let day = |d| local_ms(&plus_two(), 2026, 10, d, 12, 0, 0);
        assert_eq!(days_to_monday(day(26), &plus_two()), Some(7));
        assert_eq!(days_to_monday(day(27), &plus_two()), Some(6));
        assert_eq!(days_to_monday(day(25), &plus_two()), Some(1));
    }

    #[test]
    fn moment_label_names_the_day_then_the_clock() {
        let tz = plus_two();
        let now = local_ms(&tz, 2026, 12, 25, 20, 0, 0);
        let label = |at| moment_label(at, now, &tz, ClockFormat::H24);
        assert_eq!(
            label(local_ms(&tz, 2026, 12, 25, 21, 0, 0)),
            "Today at 21:00"
        );
        assert_eq!(
            label(local_ms(&tz, 2026, 12, 26, 9, 0, 0)),
            "Tomorrow at 09:00"
        );
        assert_eq!(
            label(local_ms(&tz, 2026, 12, 24, 14, 7, 0)),
            "Yesterday at 14:07"
        );
        assert_eq!(
            label(local_ms(&tz, 2026, 12, 28, 9, 0, 0)),
            "Mon 28 Dec at 09:00"
        );
        assert_eq!(
            moment_label(
                local_ms(&tz, 2027, 1, 4, 9, 0, 0),
                now,
                &tz,
                ClockFormat::H12
            ),
            "Mon 4 Jan 2027 at 9:00 AM"
        );
    }

    #[test]
    fn clock_in_24_and_12_hours() {
        let tz = plus_two();
        let at = local_ms(&tz, 2024, 10, 16, 14, 7, 9);
        assert_eq!(clock(at, &tz, ClockFormat::H24), "14:07");
        assert_eq!(clock(at, &tz, ClockFormat::H12), "2:07 PM");
        let midnight = local_ms(&tz, 2024, 10, 16, 0, 5, 0);
        assert_eq!(clock(midnight, &tz, ClockFormat::H24), "00:05");
        assert_eq!(clock(midnight, &tz, ClockFormat::H12), "12:05 AM");
        let noon = local_ms(&tz, 2024, 10, 16, 12, 30, 0);
        assert_eq!(clock(noon, &tz, ClockFormat::H12), "12:30 PM");
        assert_eq!(timeline_time(at, &tz, ClockFormat::H24), "14:07");
    }

    #[test]
    fn zone_moves_the_midnight_boundary() {
        // Seen at 12:00 on 16 Oct in +10:00, which is 02:00 UTC.
        let now = utc_ms(2024, 10, 16, 2, 0, 0);
        // 15 Oct 14:30 UTC is 16 Oct 00:30 in +10:00: today there, yesterday in UTC.
        let ts = utc_ms(2024, 10, 15, 14, 30, 0);
        assert_eq!(
            room_list_label(ts, now, &plus_ten(), ClockFormat::H24),
            "00:30"
        );
        assert_eq!(date_separator(ts, now, &plus_ten()), "Today");
        assert_eq!(room_list_label(ts, now, &Utc, ClockFormat::H24), "Tue");
        assert_eq!(date_separator(ts, now, &Utc), "Yesterday");
    }

    #[test]
    fn year_boundary_shows_weekday_then_date_with_year() {
        let tz = plus_two();
        // Tuesday 31 Dec 2024 12:00, seen on Thursday 2 Jan 2025.
        let ts = local_ms(&tz, 2024, 12, 31, 12, 0, 0);
        let now = local_ms(&tz, 2025, 1, 2, 10, 0, 0);
        assert_eq!(room_list_label(ts, now, &tz, ClockFormat::H24), "Tue");
        assert_eq!(date_separator(ts, now, &tz), "Tuesday");
        // Seen on 10 Jan 2025: the date, with the year of the message.
        let later = local_ms(&tz, 2025, 1, 10, 10, 0, 0);
        assert_eq!(
            room_list_label(ts, later, &tz, ClockFormat::H24),
            "31 Dec 2024"
        );
        assert_eq!(date_separator(ts, later, &tz), "Tuesday, 31 December 2024");
    }

    #[test]
    fn six_and_seven_days_ago_at_the_edge() {
        let tz = plus_two();
        // Monday 14 Oct 2024 10:00, the now of the test.
        let now = local_ms(&tz, 2024, 10, 14, 10, 0, 0);
        // Tuesday 8 Oct: six days back, the weekday.
        let six = local_ms(&tz, 2024, 10, 8, 9, 0, 0);
        assert_eq!(room_list_label(six, now, &tz, ClockFormat::H24), "Tue");
        assert_eq!(date_separator(six, now, &tz), "Tuesday");
        // Monday 7 Oct: seven days back, the date.
        let seven = local_ms(&tz, 2024, 10, 7, 9, 0, 0);
        assert_eq!(room_list_label(seven, now, &tz, ClockFormat::H24), "7 Oct");
        assert_eq!(date_separator(seven, now, &tz), "Monday, 7 October");
    }

    #[test]
    fn separator_names_today_and_yesterday() {
        let tz = plus_two();
        let now = local_ms(&tz, 2024, 10, 16, 12, 0, 0);
        let today_midnight = local_ms(&tz, 2024, 10, 16, 0, 0, 0);
        let yesterday_late = local_ms(&tz, 2024, 10, 15, 23, 59, 0);
        let two_days = local_ms(&tz, 2024, 10, 14, 8, 0, 0);
        assert_eq!(date_separator(today_midnight, now, &tz), "Today");
        assert_eq!(date_separator(yesterday_late, now, &tz), "Yesterday");
        assert_eq!(date_separator(two_days, now, &tz), "Monday");
        assert_eq!(
            room_list_label(yesterday_late, now, &tz, ClockFormat::H24),
            "Tue"
        );
    }

    #[test]
    fn future_timestamps_are_never_yesterday() {
        let tz = plus_two();
        let now = local_ms(&tz, 2024, 10, 16, 12, 0, 0);
        // Later the same day: the clock, or Today in the separator.
        let later_today = local_ms(&tz, 2024, 10, 16, 20, 0, 0);
        assert_eq!(
            room_list_label(later_today, now, &tz, ClockFormat::H24),
            "20:00"
        );
        assert_eq!(date_separator(later_today, now, &tz), "Today");
        // Tomorrow: the date, both in the room list and the separator.
        let tomorrow = local_ms(&tz, 2024, 10, 17, 9, 0, 0);
        assert_eq!(
            room_list_label(tomorrow, now, &tz, ClockFormat::H24),
            "17 Oct"
        );
        assert_eq!(date_separator(tomorrow, now, &tz), "Thursday, 17 October");
    }

    #[test]
    fn room_list_label_follows_the_clock_format() {
        let tz = plus_two();
        let now = local_ms(&tz, 2024, 10, 16, 18, 0, 0);
        let ts = local_ms(&tz, 2024, 10, 16, 14, 7, 0);
        assert_eq!(room_list_label(ts, now, &tz, ClockFormat::H12), "2:07 PM");
    }

    #[test]
    fn full_timestamp_has_the_date_and_the_seconds() {
        let tz = plus_two();
        let ts = local_ms(&tz, 2024, 10, 12, 14, 7, 9);
        assert_eq!(
            full_timestamp(ts, &tz, ClockFormat::H24),
            "Sat, 12 Oct 2024, 14:07:09"
        );
        assert_eq!(
            full_timestamp(ts, &tz, ClockFormat::H12),
            "Sat, 12 Oct 2024, 2:07:09 PM"
        );
    }

    #[test]
    fn out_of_range_timestamps_give_empty_labels() {
        let tz = plus_two();
        let now = local_ms(&tz, 2024, 10, 16, 12, 0, 0);
        let huge = [u64::MAX, i64::MAX as u64, 1 << 62];
        for ts in huge {
            assert_eq!(clock(ts, &tz, ClockFormat::H24), "");
            assert_eq!(timeline_time(ts, &tz, ClockFormat::H12), "");
            assert_eq!(room_list_label(ts, now, &tz, ClockFormat::H24), "");
            assert_eq!(date_separator(ts, now, &tz), "");
            assert_eq!(full_timestamp(ts, &tz, ClockFormat::H24), "");
        }
        // An out-of-range "now" gives the same empty label.
        let ts = local_ms(&tz, 2024, 10, 16, 9, 0, 0);
        assert_eq!(room_list_label(ts, u64::MAX, &tz, ClockFormat::H24), "");
        assert_eq!(date_separator(ts, u64::MAX, &tz), "");
    }

    #[test]
    fn edge_of_the_representable_range_does_not_panic() {
        // The last millisecond chrono represents (9999-12-31 23:59:59.999 UTC), then the next.
        let last = 253_402_300_799_999_u64;
        let tz = plus_two();
        let _ = clock(last, &tz, ClockFormat::H12);
        let _ = room_list_label(last, last, &tz, ClockFormat::H24);
        let _ = date_separator(last, 0, &tz);
        let _ = full_timestamp(last, &Utc, ClockFormat::H24);
        let _ = full_timestamp(last + 1, &Utc, ClockFormat::H24);
    }

    #[test]
    fn local_zone_and_now_are_usable() {
        assert!(now_ms() > utc_ms(2024, 1, 1, 0, 0, 0));
        let label = room_list_label(now_ms(), now_ms(), &local_zone(), ClockFormat::H24);
        assert_eq!(label.len(), 5, "clock of today, got {label:?}");
    }
}
