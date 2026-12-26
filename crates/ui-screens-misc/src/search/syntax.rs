//! What the user types in the search field when the search filters are on: `from:`, `in:`, `has:`,
//! `before:` and `after:` followed by a value, anywhere between the words. Everything else, the
//! operators in quotes included, is words to search.

use std::ops::Range;

use chrono::{DateTime, Days, LocalResult, NaiveDate, TimeZone, Utc};
use core_api::search::HasKind;

use crate::t;
use crate::widgets::time::{ClockFormat, DAY_FORMAT, format_day, full_timestamp};

/// A filter operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// `from:`, the sender.
    From,
    /// `in:`, the room.
    In,
    /// `has:`, what the message carries.
    Has,
    /// `before:`, sent before a day.
    Before,
    /// `after:`, sent on a day or later.
    After,
}

impl Kind {
    /// Every operator, in the order they are offered.
    pub const ALL: [Self; 5] = [Self::From, Self::In, Self::Has, Self::Before, Self::After];

    /// The operator as typed, with its colon. It is the same in every language.
    pub fn typed(self) -> &'static str {
        match self {
            Self::From => "from:",
            Self::In => "in:",
            Self::Has => "has:",
            Self::Before => "before:",
            Self::After => "after:",
        }
    }
}

/// An operator and its value in the typed text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    /// The operator.
    pub kind: Kind,
    /// The value, without its quotes.
    pub value: String,
    /// The bytes of the operator and its value.
    pub range: Range<usize>,
    /// The user may still be typing it: nothing follows it, not even a space.
    pub open: bool,
}

/// The operators of `text`, in order. A value with spaces is written in double quotes; a quote
/// before the operator makes it plain words.
pub fn tokens(text: &str) -> Vec<Token> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(start) = text[at..]
        .find(|c: char| !c.is_whitespace())
        .map(|skip| at + skip)
    {
        let rest = &text[start..];
        let kind = Kind::ALL.into_iter().find(|kind| {
            rest.get(..kind.typed().len())
                .is_some_and(|head| head.eq_ignore_ascii_case(kind.typed()))
        });
        let value_at = start + kind.map_or(0, |kind| kind.typed().len());
        let (value, mut end, closed) = value(text, value_at);
        // A lone quote among the words is not the start of a phrase.
        if kind.is_none() && end == text.len() && !closed {
            end = rest
                .find(char::is_whitespace)
                .map_or(end, |len| start + len);
        }
        if let Some(kind) = kind {
            found.push(Token {
                kind,
                value: value.trim().to_owned(),
                range: start..end,
                open: end == text.len() && !closed,
            });
        }
        at = end;
    }
    found
}

/// The word or the quoted phrase at `at`: its text, its end, and whether a quote closed it.
fn value(text: &str, at: usize) -> (&str, usize, bool) {
    let rest = &text[at..];
    let quote = |c: char| matches!(c, '"' | '“' | '”');
    if let Some(open) = rest.chars().next().filter(|c| quote(*c)) {
        let inner = at + open.len_utf8();
        if let Some(close) = text[inner..].find(quote) {
            let after = text[inner + close..]
                .chars()
                .next()
                .map_or(0, char::len_utf8);
            return (&text[inner..inner + close], inner + close + after, true);
        }
        // Not closed yet: the rest is the value being typed.
        return (&text[inner..], text.len(), false);
    }
    let end = rest
        .find(char::is_whitespace)
        .map_or(text.len(), |len| at + len);
    (&text[at..end], end, false)
}

/// `text` without the bytes of `range`, and without the space that kept it apart.
pub fn without(text: &str, range: &Range<usize>) -> String {
    let before = text[..range.start].trim_end();
    let after = text[range.end..].trim_start();
    let gap = if before.is_empty() || after.is_empty() {
        ""
    } else {
        " "
    };
    let mut rest = format!("{before}{gap}{after}");
    // The caret is after the space: the next word must not stick to the last one.
    if after.is_empty() && !before.is_empty() {
        rest.push(' ');
    }
    rest
}

/// The kinds of `has:`, in the order they are offered.
pub const HAS: [HasKind; 5] = [
    HasKind::Image,
    HasKind::File,
    HasKind::Video,
    HasKind::Audio,
    HasKind::Link,
];

/// The word of `kind` in English, that works in every language.
pub fn has_word(kind: HasKind) -> &'static str {
    match kind {
        HasKind::Image => "image",
        HasKind::File => "file",
        HasKind::Video => "video",
        HasKind::Audio => "audio",
        HasKind::Link => "link",
    }
}

/// The word of `kind` in the language of the app. It can be typed too.
pub fn has_label(kind: HasKind) -> String {
    match kind {
        HasKind::Image => t!("mod-search-filters-has-image"),
        HasKind::File => t!("mod-search-filters-has-file"),
        HasKind::Video => t!("mod-search-filters-has-video"),
        HasKind::Audio => t!("mod-search-filters-has-audio"),
        HasKind::Link => t!("mod-search-filters-has-link"),
    }
}

/// The kind a value of `has:` names, singular or plural.
pub fn parse_has(value: &str) -> Option<HasKind> {
    let typed = value.to_lowercase();
    HAS.into_iter().find(|kind| {
        [has_word(*kind).to_owned(), has_label(*kind).to_lowercase()]
            .iter()
            .any(|word| typed == *word || typed.strip_suffix('s') == Some(word))
    })
}

/// When a `before:` or `after:` cuts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    /// At the start of this local day.
    Day(NaiveDate),
    /// At this time, in milliseconds since the Unix epoch.
    Time(u64),
}

/// The first day a date can name: no message is older.
const FIRST_DAY: Option<NaiveDate> = NaiveDate::from_ymd_opt(1970, 1, 2);

impl When {
    /// The time it cuts at, in `tz`. `None` when it is out of range.
    pub fn ms<Tz: TimeZone>(self, tz: &Tz) -> Option<u64> {
        match self {
            Self::Day(day) => day_start_ms(day, tz),
            Self::Time(ms) => Some(ms),
        }
    }

    /// The day, or the time, as shown on a chip.
    pub fn label<Tz: TimeZone>(self, tz: &Tz, clock: ClockFormat) -> String {
        match self {
            Self::Day(day) => format_day(day),
            Self::Time(ms) => full_timestamp(ms, tz, clock),
        }
    }
}

/// The start of `day` in `tz`: midnight, or the first moment of the day where the clocks skip
/// midnight. Not `day` plus 24 hours of the day before: a day can last 23 or 25 hours.
pub fn day_start_ms<Tz: TimeZone>(day: NaiveDate, tz: &Tz) -> Option<u64> {
    // Clocks move by quarters of an hour at the finest.
    let start = (0..24 * 4).find_map(|quarter| {
        let time = day.and_hms_opt(quarter / 4, quarter % 4 * 15, 0)?;
        let (one, other) = match tz.from_local_datetime(&time) {
            LocalResult::Single(start) => (Some(start), None),
            LocalResult::Ambiguous(one, other) => (Some(one), Some(other)),
            LocalResult::None => (None, None),
        };
        // Where the clocks go back around midnight, the zone of the machine gives the two in no
        // sure order, and midnight for a moment that is still 23:00 of the day before.
        [one, other]
            .into_iter()
            .flatten()
            .filter(|start| tz.from_utc_datetime(&start.naive_utc()).date_naive() == day)
            .min()
    })?;
    u64::try_from(start.timestamp_millis()).ok()
}

/// The local day of `now_ms` in `tz`.
pub fn today<Tz: TimeZone>(now_ms: u64, tz: &Tz) -> NaiveDate {
    i64::try_from(now_ms)
        .ok()
        .and_then(DateTime::<Utc>::from_timestamp_millis)
        .unwrap_or_default()
        .with_timezone(tz)
        .date_naive()
}

/// The days offered for a date, with their names: the ones that can be typed as words too.
pub fn preset_days(today: NaiveDate) -> Vec<(String, NaiveDate)> {
    let ago = |days| today.checked_sub_days(Days::new(days)).unwrap_or(today);
    vec![
        (t!("mod-search-filters-day-today"), today),
        (t!("mod-search-filters-day-yesterday"), ago(1)),
        (t!("mod-search-filters-day-week"), ago(7)),
        (t!("mod-search-filters-day-month"), ago(30)),
    ]
}

/// Reads a date: a day (`2026-03-10`), a day by name, or a time with its zone
/// (`2026-03-10T09:30:00+01:00`).
pub fn parse_when(value: &str, today: NaiveDate) -> Option<When> {
    let typed = value.trim().to_lowercase();
    let english = [("today", 0), ("yesterday", 1)];
    if let Some((_, ago)) = english.iter().find(|(word, _)| *word == typed) {
        return today.checked_sub_days(Days::new(*ago)).map(When::Day);
    }
    if let Some((_, day)) = preset_days(today)
        .into_iter()
        .find(|(word, _)| word.to_lowercase() == typed)
    {
        return Some(When::Day(day));
    }
    if let Ok(day) = NaiveDate::parse_from_str(&typed, DAY_FORMAT) {
        let known = FIRST_DAY.is_some_and(|first| day >= first) && day <= today + Days::new(36_600);
        return known.then_some(When::Day(day));
    }
    let time = DateTime::parse_from_rfc3339(value.trim()).ok()?;
    u64::try_from(time.timestamp_millis()).ok().map(When::Time)
}

#[cfg(test)]
mod tests {
    use chrono::{FixedOffset, Local, NaiveDateTime, Timelike};

    use super::*;

    fn day(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).unwrap()
    }

    /// The operators of `text` as `kind value`, with `…` after an open one.
    fn read(text: &str) -> Vec<String> {
        tokens(text)
            .into_iter()
            .map(|token| {
                let open = if token.open { "…" } else { "" };
                format!("{}{}{open}", token.kind.typed(), token.value)
            })
            .collect()
    }

    #[test]
    fn operators_are_read_anywhere_and_other_text_stays_words() {
        assert_eq!(
            read("from:me lunch In:general has:image"),
            ["from:me", "in:general", "has:image…"]
        );
        assert_eq!(read("from:me "), ["from:me"]);
        assert_eq!(read("from:"), ["from:…"]);
        assert_eq!(read("in: the"), ["in:"]);
        for words in [
            "",
            "  ",
            "lunch",
            "to:me",
            "-from:me",
            "https://x.org/?in:a",
            "\"from:me\"",
            "\"say from:me now\"",
            "é from",
        ] {
            assert!(read(words).is_empty(), "{words}");
        }
    }

    #[test]
    fn quotes_keep_the_spaces_of_a_value() {
        assert_eq!(read("from:\"Ann Lee\" lunch"), ["from:Ann Lee"]);
        assert_eq!(read("in:“Équipe de nuit”"), ["in:Équipe de nuit"]);
        assert_eq!(read("\"big from:me "), ["from:me"]);
        // Closed: nothing more is typed in it. Not closed: it goes on to the end.
        assert_eq!(read("from:\"Ann\""), ["from:Ann"]);
        assert_eq!(read("from:\"Ann L"), ["from:Ann L…"]);
    }

    #[test]
    fn a_token_taken_out_leaves_the_words_apart() {
        let take = |text: &str| without(text, &tokens(text)[0].range);
        assert_eq!(take("big from:me lunch"), "big lunch");
        assert_eq!(take("from:me lunch"), "lunch");
        assert_eq!(take("lunch from:me"), "lunch ");
        assert_eq!(take("from:me "), "");
        assert_eq!(take("été in:“Équipe de nuit” là"), "été là");
    }

    #[test]
    fn has_reads_singular_and_plural() {
        assert_eq!(parse_has("image"), Some(HasKind::Image));
        assert_eq!(parse_has("Links"), Some(HasKind::Link));
        assert_eq!(parse_has("sound"), None);
        assert_eq!(parse_has(""), None);
    }

    #[test]
    fn dates_are_days_names_or_times() {
        let today = day(2026, 3, 10);
        let read = |text: &str| parse_when(text, today);
        assert_eq!(read("2026-02-28"), Some(When::Day(day(2026, 2, 28))));
        assert_eq!(read("Today"), Some(When::Day(today)));
        assert_eq!(read("yesterday"), Some(When::Day(day(2026, 3, 9))));
        assert_eq!(
            read("1970-01-02T01:00:00+01:00"),
            Some(When::Time(86_400_000))
        );
        for wrong in [
            "",
            "2026-02-30",
            "26-03-10",
            "10/03/2026",
            "2026-03",
            "0001-01-01",
            "9999-01-01",
            "march",
            "2026-03-10T09:30:00",
        ] {
            assert_eq!(read(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_day_starts_at_midnight_of_the_zone() {
        let paris = FixedOffset::east_opt(3600).unwrap();
        assert_eq!(
            day_start_ms(day(2026, 3, 10), &Utc),
            Some(1_773_100_800_000)
        );
        assert_eq!(
            day_start_ms(day(2026, 3, 10), &paris),
            Some(1_773_100_800_000 - 3_600_000)
        );
        assert_eq!(today(1_773_100_800_000 - 1, &Utc), day(2026, 3, 9));
        assert_eq!(today(1_773_100_800_000 - 1, &paris), day(2026, 3, 10));
    }

    /// A zone whose clocks go from 0:00 to 1:00 on 2026-03-10 (as Beirut or Havana do).
    #[derive(Clone, Copy, Debug)]
    struct SkipsMidnight;

    impl TimeZone for SkipsMidnight {
        type Offset = FixedOffset;

        fn from_offset(_: &FixedOffset) -> Self {
            Self
        }

        fn offset_from_local_date(&self, _: &NaiveDate) -> LocalResult<FixedOffset> {
            LocalResult::None
        }

        fn offset_from_local_datetime(&self, local: &NaiveDateTime) -> LocalResult<FixedOffset> {
            let gap = local.date() == day(2026, 3, 10) && local.hour() == 0;
            if gap {
                LocalResult::None
            } else {
                LocalResult::Single(FixedOffset::east_opt(3600).unwrap())
            }
        }

        fn offset_from_utc_date(&self, _: &NaiveDate) -> FixedOffset {
            FixedOffset::east_opt(3600).unwrap()
        }

        fn offset_from_utc_datetime(&self, _: &NaiveDateTime) -> FixedOffset {
            FixedOffset::east_opt(3600).unwrap()
        }
    }

    #[test]
    fn a_day_without_midnight_starts_when_its_clocks_do() {
        assert_eq!(
            day_start_ms(day(2026, 3, 10), &SkipsMidnight),
            Some(1_773_100_800_000)
        );
    }

    /// In the zone of the machine (the tests run in several): every day of two years starts once,
    /// on that day, and lasts from 23 to 25 hours.
    #[test]
    fn every_local_day_starts_on_itself() {
        let mut at = day(2025, 1, 1);
        while at < day(2027, 1, 1) {
            let next = at + Days::new(1);
            let start = day_start_ms(at, &Local).unwrap();
            let end = day_start_ms(next, &Local).unwrap();
            assert_eq!(today(start, &Local), at);
            assert_eq!(today(start - 1, &Local), at - Days::new(1));
            assert!((23..=25).contains(&((end - start) / 3_600_000)), "{at}");
            at = next;
        }
    }
}
