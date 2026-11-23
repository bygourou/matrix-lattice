//! Gallery page of the error text (W11 QA): an error message of a dialog, drawn with
//! `ui::widgets::error_text` (selectable, critical colour, Copy button). Fixtures `short`
//! (default) and `long` (three lines, one with a long URL-like token). Plain data, no network.

use iced::Element;
use ui::widgets::error_text::error_text;

use crate::fixtures::widgets::error_text::{LONG, SHORT, message};
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `short` (default) and `long`.
pub fn page() -> Page {
    Page {
        name: "error_text",
        fixtures: &[SHORT, LONG],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    Box::new(ErrorTextPage {
        message: message(fixture),
    })
}

/// The page: the error message of the fixture.
struct ErrorTextPage {
    message: &'static str,
}

impl PageView for ErrorTextPage {
    fn view(&self) -> Element<'_, PageMsg> {
        error_text(self.message)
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
    fn short_dump_shows_the_message() {
        let out = dump(SHORT);
        assert!(
            out.contains("Something went wrong with recovery. Close this and try again."),
            "{out}"
        );
    }

    #[test]
    fn long_dump_shows_all_three_lines() {
        // The dump lists each line of the message as its own text.
        let out = dump(LONG);
        assert!(out.contains("Could not back up the room keys."), "{out}");
        assert!(out.contains("The server refused the request."), "{out}");
        assert!(
            out.contains(
                "M_UNKNOWN: https://matrix.example.org/_matrix/client/v3/room_keys/version failed"
            ),
            "{out}"
        );
    }
}
