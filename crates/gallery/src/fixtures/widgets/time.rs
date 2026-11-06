//! Fixtures for the local-time page (W5): sample timestamps around a fixed `now`, seen in a
//! fixed zone (+02:00), so the labels are the same on every machine. No network.

/// The fixture with the 24-hour clock: the default.
pub const H24: &str = "h24";

/// The fixture with the 12-hour clock.
pub const H12: &str = "h12";

/// The fixed "now": Wednesday 16 October 2024, 12:00 at +02:00.
pub const NOW_MS: u64 = 1_729_072_800_000;

/// The offset of the page's zone from UTC, in hours.
pub const ZONE_HOURS: i32 = 2;

/// A sample timestamp, with what it stands for.
pub struct Sample {
    pub name: &'static str,
    pub ts_ms: u64,
}

/// The samples: today, the midnight boundary (still yesterday in UTC), the days before, a
/// week back, tomorrow (clock skew) and a date of the previous year.
const SAMPLES: [Sample; 8] = [
    Sample {
        name: "today",
        ts_ms: 1_729_062_300_000,
    },
    Sample {
        name: "today, past midnight",
        ts_ms: 1_729_031_400_000,
    },
    Sample {
        name: "yesterday",
        ts_ms: 1_729_027_800_000,
    },
    Sample {
        name: "two days ago",
        ts_ms: 1_728_885_600_000,
    },
    Sample {
        name: "four days ago",
        ts_ms: 1_728_685_800_000,
    },
    Sample {
        name: "seven days ago",
        ts_ms: 1_728_468_000_000,
    },
    Sample {
        name: "tomorrow",
        ts_ms: 1_729_180_800_000,
    },
    Sample {
        name: "last year",
        ts_ms: 1_704_056_400_000,
    },
];

/// The samples, in display order.
pub fn samples() -> &'static [Sample] {
    &SAMPLES
}
