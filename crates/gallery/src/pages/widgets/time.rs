//! Gallery page of the local-time labels (W5): the room list label, the date separator, the
//! timeline clock and the tooltip of sample timestamps, around a fixed `now` and in a fixed
//! zone (+02:00). Fixtures `h24` (default) and `h12`. Plain text, no network; the test at the
//! bottom checks the dump lists the expected labels.

use iced::Element;
use iced::widget::{column, text};
use ui::widgets::time::{self, ClockFormat};

use crate::fixtures::widgets::time::{H12, H24, NOW_MS, ZONE_HOURS, samples};
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `h24` (default) and `h12`.
pub fn page() -> Page {
    Page {
        name: "time",
        fixtures: &[H24, H12],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let format = if fixture == H12 {
        ClockFormat::H12
    } else {
        ClockFormat::H24
    };
    let zone = time::fixed_zone(ZONE_HOURS);
    // One line per sample: its name, then each label of the helper.
    let rows = samples()
        .iter()
        .map(|sample| {
            let ts = sample.ts_ms;
            format!(
                "{}: list {} | separator {} | timeline {} | tooltip {}",
                sample.name,
                time::room_list_label(ts, NOW_MS, &zone, format),
                time::date_separator(ts, NOW_MS, &zone),
                time::timeline_time(ts, &zone, format),
                time::full_timestamp(ts, &zone, format),
            )
        })
        .collect();
    Box::new(TimePage { rows })
}

/// The page: one line of labels per sample.
struct TimePage {
    rows: Vec<String>,
}

impl PageView for TimePage {
    fn view(&self) -> Element<'_, PageMsg> {
        let lines: Vec<Element<'_, PageMsg>> = self
            .rows
            .iter()
            .map(|row| text(row.as_str()).size(14).into())
            .collect();
        column(lines).spacing(8).padding(16).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::transcript;

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        transcript(page.as_mut(), None).expect("dump")
    }

    #[test]
    fn dump_lists_the_labels_with_the_24_hour_clock() {
        let out = dump(H24);
        for expected in [
            "today: list 09:05 | separator Today | timeline 09:05 | tooltip Wed, 16 Oct 2024, 09:05:00",
            "today, past midnight: list 00:30 | separator Today | timeline 00:30 | tooltip Wed, 16 Oct 2024, 00:30:00",
            "yesterday: list Tue | separator Yesterday | timeline 23:30 | tooltip Tue, 15 Oct 2024, 23:30:00",
            "two days ago: list Mon | separator Monday | timeline 08:00 | tooltip Mon, 14 Oct 2024, 08:00:00",
            "four days ago: list Sat | separator Saturday | timeline 00:30 | tooltip Sat, 12 Oct 2024, 00:30:00",
            "seven days ago: list 9 Oct | separator Wednesday, 9 October | timeline 12:00 | tooltip Wed, 9 Oct 2024, 12:00:00",
            "tomorrow: list 17 Oct | separator Thursday, 17 October | timeline 18:00 | tooltip Thu, 17 Oct 2024, 18:00:00",
            "last year: list 31 Dec 2023 | separator Sunday, 31 December 2023 | timeline 23:00 | tooltip Sun, 31 Dec 2023, 23:00:00",
        ] {
            assert!(out.contains(expected), "missing {expected:?} in:\n{out}");
        }
    }

    #[test]
    fn dump_lists_the_labels_with_the_12_hour_clock() {
        let out = dump(H12);
        for expected in [
            "today: list 9:05 AM | separator Today | timeline 9:05 AM | tooltip Wed, 16 Oct 2024, 9:05:00 AM",
            "today, past midnight: list 12:30 AM | separator Today | timeline 12:30 AM | tooltip Wed, 16 Oct 2024, 12:30:00 AM",
            "yesterday: list Tue | separator Yesterday | timeline 11:30 PM | tooltip Tue, 15 Oct 2024, 11:30:00 PM",
            "seven days ago: list 9 Oct | separator Wednesday, 9 October | timeline 12:00 PM | tooltip Wed, 9 Oct 2024, 12:00:00 PM",
            "tomorrow: list 17 Oct | separator Thursday, 17 October | timeline 6:00 PM | tooltip Thu, 17 Oct 2024, 6:00:00 PM",
        ] {
            assert!(out.contains(expected), "missing {expected:?} in:\n{out}");
        }
        assert!(
            !out.contains("23:30"),
            "the 12-hour fixture shows a 24-hour clock:\n{out}"
        );
    }
}
