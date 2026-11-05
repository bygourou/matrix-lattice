//! Gallery page of the rich text (5.5a): one formatted body, drawn with `ui::widgets::rich_text`.
//! The page keeps the last link the user clicked, and shows the body's plain text, so that a
//! test (and a reader of the dump) can see what the body says. Fixtures are plain data (see
//! `fixtures::widgets::rich_text`); no network.
//!
//! The dump does not see iced rich text, only the plain `text` widgets (list markers, code
//! blocks, the lines above). Links are checked by a simulator click in the tests.

use iced::Element;
use iced::widget::{column, text};
use ui::theme;
use ui::widgets::rich_text::{Doc, parse, rich_text};

use crate::fixtures::widgets::rich_text::body;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `simple` (default), `blocks`, `long`, `hostile` and `empty`.
pub fn page() -> Page {
    Page {
        name: "rich_text",
        fixtures: &["simple", "blocks", "long", "hostile", "empty"],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    Box::new(RichTextPage {
        doc: parse(&body(fixture)),
        last_link: None,
        log: Vec::new(),
    })
}

/// A message of the page, as its controls send it.
#[derive(Debug, Clone)]
enum Msg {
    /// A link of the body was clicked, with its target.
    Link(String),
}

/// The page: the parsed body, and the last link the user clicked.
struct RichTextPage {
    doc: Doc,
    last_link: Option<String>,
    /// Events since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl PageView for RichTextPage {
    fn view(&self) -> Element<'_, PageMsg> {
        let spacing = theme::active().space.x3;
        let last = self.last_link.as_deref().unwrap_or("none");
        column![
            rich_text(&self.doc, |href| PageMsg::new(Msg::Link(href))),
            text(format!("Last link: {last}")),
            text(format!("Plain text: {}", self.doc.plain_text())),
        ]
        .spacing(spacing)
        .into()
    }

    /// Applies a message to the page's state, and logs the link.
    fn update(&mut self, msg: &PageMsg) {
        let Some(Msg::Link(href)) = msg.downcast::<Msg>() else {
            return;
        };
        self.log.push(format!("link: {href}"));
        self.last_link = Some(href.clone());
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        crate::harness::transcript(page.as_mut(), None).expect("dump")
    }

    /// The height in pixels of the first dump line whose text starts with `start`.
    fn height_of(out: &str, start: &str) -> f32 {
        let needle = format!("text \"{start}");
        let line = out
            .lines()
            .find(|line| line.trim_start().starts_with(&needle))
            .expect("a text line with that start");
        let bounds = line
            .rsplit_once(" [")
            .expect("bounds")
            .1
            .trim_end_matches(']');
        bounds
            .split(' ')
            .nth(1)
            .and_then(|size| size.split('x').nth(1))
            .and_then(|height| height.parse::<f32>().ok())
            .expect("a height")
    }

    #[test]
    fn simple_body_shows_its_plain_text() {
        let out = dump("simple");
        assert!(
            out.contains("Plain text: The docs say: Hello bold, italic, struck, underlined and code. Or write to us."),
            "{out}"
        );
        assert!(out.contains("Last link: none"), "{out}");
    }

    #[test]
    fn blocks_body_keeps_each_block_on_its_own_line() {
        // The dump prints the text with its newlines escaped.
        let out = dump("blocks");
        assert!(
            out.contains("Release notes\\nVersion 2.0 is out.\\nTwo changes to note:"),
            "{out}"
        );
        assert!(out.contains("Faster room list\\nNew search bar"), "{out}");
        assert!(out.contains("Third step\\nFourth step"), "{out}");
        assert!(out.contains("fn main() {"), "{out}");
        assert!(out.contains("Footnote"), "{out}");
    }

    #[test]
    fn ordered_list_markers_count_from_the_start_attribute() {
        let out = dump("blocks");
        assert!(out.contains("text \"3.\""), "{out}");
        assert!(out.contains("text \"4.\""), "{out}");
        assert!(!out.contains("text \"1.\""), "{out}");
    }

    #[test]
    fn hostile_body_shows_no_script_or_reply_text() {
        let out = dump("hostile");
        assert!(
            out.contains("Plain text: Visible bad link and data link."),
            "{out}"
        );
        assert!(!out.contains("alert"), "{out}");
        assert!(!out.contains("Old quoted text"), "{out}");
    }

    #[test]
    fn empty_body_has_no_plain_text() {
        let out = dump("empty");
        assert!(out.contains("Plain text:"), "{out}");
        assert!(out.contains("Last link: none"), "{out}");
    }

    #[test]
    fn long_body_keeps_its_last_words() {
        let out = dump("long");
        assert!(out.contains("laborum."), "{out}");
        assert!(out.contains("fifth_line"), "{out}");
    }

    #[test]
    fn long_code_line_does_not_wrap() {
        // Code scrolls sideways: its text is one line high, however long the line is.
        let out = dump("long");
        let height = height_of(&out, "let a_very_long_line_of_code");
        assert!(height < 30.0, "code wrapped, height {height}\n{out}");
    }

    #[test]
    fn a_link_click_is_recorded_and_logged() {
        let mut page = build("simple");
        page.update(&PageMsg::new(Msg::Link(
            "https://example.org/docs".to_owned(),
        )));
        assert_eq!(
            page.take_log(),
            vec!["link: https://example.org/docs".to_owned()]
        );
        assert!(page.take_log().is_empty());
        let out = crate::harness::transcript(page.as_mut(), None).expect("dump");
        assert!(out.contains("Last link: https://example.org/docs"), "{out}");
    }

    #[test]
    fn a_click_on_the_first_link_sends_its_href() {
        // The link is the first run of the body, at the top left of the rich text.
        let doc = parse(&body("simple"));
        let element = rich_text(&doc, |href| PageMsg::new(Msg::Link(href)));
        let mut sim = iced_test::simulator(element);
        sim.point_at((4.0, 4.0));
        let _ = sim.simulate(iced_test::simulator::click());
        let messages: Vec<PageMsg> = sim.into_messages().collect();

        let mut page = build("simple");
        for message in &messages {
            page.update(message);
        }
        assert_eq!(
            page.take_log(),
            vec!["link: https://example.org/docs".to_owned()]
        );
    }
}
