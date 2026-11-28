//! Tests of the widget-tree dump on gallery fixtures. The dump itself lives in `ui::drive::dump`.

use iced::Element;
use ui::drive::dump::DEFAULT_MAX_LINES;
use ui::widgets::accessible::labelled;

use super::fake::Fake;
use super::{transcript, transcript_capped};
use crate::registry::{PageMsg, PageView};

#[test]
fn dump_shows_button_and_text_labels() {
    let out = transcript(&mut Fake { rows: 0 }, None).expect("dump");
    assert!(out.starts_with("container "), "{out}");
    assert!(out.contains("text \"Save\" ["), "{out}");
    assert!(out.contains("text \"Hello\" ["), "{out}");
}

/// A page whose only widget is a text with the accessible label `Send`.
struct Labelled;

impl PageView for Labelled {
    fn view(&self) -> Element<'_, PageMsg> {
        labelled(iced::widget::text("x"), "Send")
    }
}

#[test]
fn dump_shows_accessible_label() {
    let out = transcript(&mut Labelled, None).expect("dump");
    let lines: Vec<&str> = out.lines().map(str::trim_start).collect();
    let at = lines
        .iter()
        .position(|line| line.starts_with("label \"Send\" ["))
        .unwrap_or_else(|| panic!("no label line in:\n{out}"));
    assert!(lines[at + 1].starts_with("text \"x\" ["), "{out}");
}

#[test]
fn dump_is_stable_between_runs() {
    let first = transcript(&mut Fake { rows: 3 }, None).expect("dump");
    let second = transcript(&mut Fake { rows: 3 }, None).expect("dump");
    assert_eq!(first, second);
}

#[test]
fn default_cap_truncates_a_longer_tree_to_400_lines() {
    let out = transcript(&mut Fake { rows: 300 }, None).expect("dump");
    assert!(
        !out.contains("more ("),
        "300 rows fit in the default cap:\n{out}"
    );

    let total = transcript_capped(&mut Fake { rows: 500 }, None, 0)
        .expect("dump")
        .lines()
        .count();
    assert!(
        total > DEFAULT_MAX_LINES,
        "{total} nodes is not over the cap"
    );
    let out = transcript(&mut Fake { rows: 500 }, None).expect("dump");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), DEFAULT_MAX_LINES + 1, "{out}");
    let notice = format!(
        "… {} more (raise the cap with --max-lines N, 0 for all)",
        total - DEFAULT_MAX_LINES
    );
    assert_eq!(lines[DEFAULT_MAX_LINES], notice);
}
