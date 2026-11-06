//! Times of the room list rows: the clock time of today, the weekday within the last week,
//! then the date.
//!
//! Everything is computed in UTC. The ui crate has no time-zone dependency, so a message
//! sent late in the evening local time can show the next day's date.

use std::time::{SystemTime, UNIX_EPOCH};

use crate::t;

/// Milliseconds in a day.
const DAY_MS: u64 = 86_400_000;

/// Milliseconds in an hour.
const HOUR_MS: u64 = 3_600_000;

/// Milliseconds in a minute.
const MINUTE_MS: u64 = 60_000;

/// Days before today that still show the weekday (today is "HH:MM", older is a date).
const WEEKDAY_DAYS: u64 = 6;

/// The current time, milliseconds since the Unix epoch. A clock before 1970 reads as 0.
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

/// The label of a room's last activity at `ts_ms`, seen at `now_ms`:
/// - the same UTC day: `HH:MM`;
/// - within the last 6 days: the short weekday (`Mon`);
/// - otherwise `12 Oct`, or `12 Oct 2024` when the year differs from `now_ms`'s.
pub fn format_time(ts_ms: u64, now_ms: u64) -> String {
    let day = ts_ms / DAY_MS;
    let today = now_ms / DAY_MS;
    if day == today {
        let within_day = ts_ms % DAY_MS;
        let hour = within_day / HOUR_MS;
        let minute = (within_day % HOUR_MS) / MINUTE_MS;
        return format!("{hour:02}:{minute:02}");
    }
    let (year, month, date) = civil_from_days(day);
    if day < today && today - day <= WEEKDAY_DAYS {
        return weekday_name(weekday_index(day));
    }
    let (now_year, _, _) = civil_from_days(today);
    let short = format!("{date} {}", month_name(month));
    if year == now_year {
        short
    } else {
        format!("{short} {year}")
    }
}

/// Day of the week of `days` since the epoch, 0 for Sunday. 1970-01-01 was a Thursday.
fn weekday_index(days: u64) -> usize {
    ((days + 4) % 7) as usize
}

/// Year, month (1 to 12) and day of the month (1 to 31) of `days` since the epoch, in the
/// proleptic Gregorian calendar (Howard Hinnant's `civil_from_days`).
fn civil_from_days(days: u64) -> (i64, usize, u32) {
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month as usize, day as u32)
}

/// The short weekday name for `index` (0 for Sunday).
fn weekday_name(index: usize) -> String {
    match index {
        0 => t!("w6-room-list-weekday-sun"),
        1 => t!("w6-room-list-weekday-mon"),
        2 => t!("w6-room-list-weekday-tue"),
        3 => t!("w6-room-list-weekday-wed"),
        4 => t!("w6-room-list-weekday-thu"),
        5 => t!("w6-room-list-weekday-fri"),
        _ => t!("w6-room-list-weekday-sat"),
    }
}

/// The short month name for `month` (1 to 12).
fn month_name(month: usize) -> String {
    match month {
        1 => t!("w6-room-list-month-jan"),
        2 => t!("w6-room-list-month-feb"),
        3 => t!("w6-room-list-month-mar"),
        4 => t!("w6-room-list-month-apr"),
        5 => t!("w6-room-list-month-may"),
        6 => t!("w6-room-list-month-jun"),
        7 => t!("w6-room-list-month-jul"),
        8 => t!("w6-room-list-month-aug"),
        9 => t!("w6-room-list-month-sep"),
        10 => t!("w6-room-list-month-oct"),
        11 => t!("w6-room-list-month-nov"),
        _ => t!("w6-room-list-month-dec"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2024-10-12 13:05 UTC.
    const OCT_12_1305: u64 = 1_728_738_300_000;
    /// 2024-10-12 20:00 UTC, the same day.
    const OCT_12_2000: u64 = 1_728_763_200_000;
    /// 2024-10-14 10:00 UTC, a Monday.
    const MON_OCT_14: u64 = 1_728_900_000_000;
    /// 2024-10-19 09:00 UTC, a Saturday (five days after the Monday).
    const SAT_OCT_19: u64 = 1_729_328_400_000;
    /// 2024-10-12 12:00 UTC.
    const OCT_12_1200: u64 = 1_728_734_400_000;
    /// 2024-11-05 09:00 UTC.
    const NOV_5_2024: u64 = 1_730_797_200_000;
    /// 2025-03-01 09:00 UTC.
    const MAR_1_2025: u64 = 1_740_819_600_000;

    #[test]
    fn format_time_same_day_shows_hours() {
        assert_eq!(format_time(OCT_12_1305, OCT_12_2000), "13:05");
    }

    #[test]
    fn format_time_this_week_shows_weekday() {
        assert_eq!(format_time(MON_OCT_14, SAT_OCT_19), "Mon");
    }

    #[test]
    fn format_time_older_shows_date() {
        assert_eq!(format_time(OCT_12_1200, NOV_5_2024), "12 Oct");
    }

    #[test]
    fn format_time_other_year_shows_year() {
        assert_eq!(format_time(OCT_12_1200, MAR_1_2025), "12 Oct 2024");
    }

    #[test]
    fn civil_from_days_matches_known_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_010), (2024, 10, 14));
        assert_eq!(civil_from_days(59), (1970, 3, 1));
    }

    #[test]
    fn weekday_index_of_epoch_is_thursday() {
        assert_eq!(weekday_index(0), 4);
        assert_eq!(weekday_index(20_010), 1);
    }

    #[test]
    fn six_days_ago_shows_the_weekday_and_seven_days_ago_the_date() {
        // 2024-10-08 is a Tuesday, six days before the Monday 2024-10-14.
        assert_eq!(format_time(1_728_388_800_000, MON_OCT_14), "Tue");
        // 2024-10-07, seven days before.
        assert_eq!(format_time(1_728_302_400_000, MON_OCT_14), "7 Oct");
    }

    #[test]
    fn clock_time_runs_from_midnight_to_23_59() {
        // 2024-10-12 00:00 and 23:59 UTC, seen at 20:00 the same day.
        assert_eq!(format_time(1_728_691_200_000, OCT_12_2000), "00:00");
        assert_eq!(format_time(1_728_777_540_000, OCT_12_2000), "23:59");
    }

    #[test]
    fn midnight_starts_a_new_day() {
        // 2024-10-12 23:59 is the Saturday before; 2024-10-13 00:00 is today.
        let oct_13_1000 = 1_728_813_600_000;
        assert_eq!(format_time(1_728_777_540_000, oct_13_1000), "Sat");
        assert_eq!(format_time(1_728_777_600_000, oct_13_1000), "00:00");
    }

    #[test]
    fn leap_day_2024_is_a_date() {
        assert_eq!(civil_from_days(19_782), (2024, 2, 29));
        // 2024-02-29 09:00 UTC, seen on 2024-03-10: ten days later, so a date.
        assert_eq!(format_time(1_709_197_200_000, 1_710_064_800_000), "29 Feb");
    }

    #[test]
    fn new_year_crosses_the_years() {
        // 2024-12-31 12:00 UTC, a Tuesday, seen on 2025-01-01: the weekday, not the year.
        let dec_31_1200 = 1_735_646_400_000;
        let jan_1_1000 = 1_735_725_600_000;
        assert_eq!(format_time(dec_31_1200, jan_1_1000), "Tue");
        // Seen on 2025-01-10: a date, with the year of the message.
        let jan_10_1000 = 1_736_503_200_000;
        assert_eq!(format_time(dec_31_1200, jan_10_1000), "31 Dec 2024");
    }

    #[test]
    fn future_timestamps_do_not_panic() {
        // 2024-10-12 20:00, seen at 12:00 the same day: the clock time.
        assert_eq!(format_time(OCT_12_2000, OCT_12_1200), "20:00");
        // 2024-10-14 10:00, seen two days earlier: the date.
        assert_eq!(format_time(MON_OCT_14, OCT_12_1200), "14 Oct");
        let _ = format_time(u64::MAX, 0);
    }
}
