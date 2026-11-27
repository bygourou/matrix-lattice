//! Gallery page of the virtualised list (W5.4a) and of its chat timeline mode (W5.4b). The
//! list's own messages (scroll and row measurements) are applied to its state, so a script's
//! `scroll` step moves the rows. Timeline fixtures log the load-more requests they raise.

use iced::Element;
use iced::widget::{column, container, text};
use ui::widgets::virtual_list::{self, Edge, State};

use crate::fixtures::widgets::virtual_list::{Row, rows};
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `short`, `long`, `empty` and the timeline fixtures
/// `timeline_short` and `timeline_long` (older items exist beyond the start).
pub fn page() -> Page {
    Page {
        name: "virtual_list",
        fixtures: &["short", "long", "empty", "timeline_short", "timeline_long"],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    match fixture {
        "timeline_short" => Box::new(TimelinePage {
            state: State::timeline(rows(fixture)),
            log: Vec::new(),
        }),
        "timeline_long" => {
            let mut state = State::timeline(rows(fixture));
            state.set_has_more(true, false);
            Box::new(TimelinePage {
                state,
                log: Vec::new(),
            })
        }
        _ => Box::new(VirtualListPage {
            state: State::new(rows(fixture)),
        }),
    }
}

/// The page: a virtual list over the fixture rows.
struct VirtualListPage {
    state: State<Row>,
}

impl PageView for VirtualListPage {
    fn view(&self) -> Element<'_, PageMsg> {
        // The list draws nothing without rows: the gallery says so (the widget has no empty state).
        if self.state.items().is_empty() {
            return container(text("No rows: the list is empty."))
                .padding(16.0)
                .into();
        }
        virtual_list::virtual_list(&self.state, row_view, PageMsg::new)
    }

    fn update(&mut self, msg: &PageMsg) {
        if let Some(message) = msg.downcast::<virtual_list::Message>() {
            // The list's follow-up task (if any) is not run: the gallery has no runtime.
            let _ = self.state.update(message.clone());
        }
    }
}

/// The timeline page: the list in chat mode, logging the load-more requests it raises.
/// Nothing answers them here, so each edge asks once.
struct TimelinePage {
    state: State<Row>,
    /// Log lines not taken yet, one per raised request.
    log: Vec<String>,
}

impl PageView for TimelinePage {
    fn view(&self) -> Element<'_, PageMsg> {
        virtual_list::virtual_list(&self.state, row_view, PageMsg::new)
    }

    fn update(&mut self, msg: &PageMsg) {
        if let Some(message) = msg.downcast::<virtual_list::Message>() {
            // The list's follow-up task (if any) is not run: the gallery has no runtime.
            let _ = self.state.update(message.clone());
            while let Some(edge) = self.state.take_edge_request() {
                let end = match edge {
                    Edge::Start => "start",
                    Edge::End => "end",
                };
                self.log.push(format!("load more: {end}"));
            }
        }
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

/// One row: title and body.
fn row_view(row: &Row) -> Element<'_, PageMsg> {
    column![text(row.title.as_str()), text(row.body.as_str())].into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::transcript;

    /// The y of the first dump line that prints `label`, from its `[x,y WxH]` bounds.
    fn y_of(out: &str, label: &str) -> i64 {
        let marker = format!("text \"{label}\" [");
        let line = out
            .lines()
            .find(|line| line.contains(&marker))
            .expect("label in dump");
        let bounds = line.split_once(&marker).expect("bounds").1;
        let y = bounds
            .split(',')
            .nth(1)
            .expect("y")
            .split_whitespace()
            .next();
        y.expect("y value").parse().expect("integer y")
    }

    #[test]
    fn timeline_short_is_bottom_aligned() {
        let mut page = build("timeline_short");
        let out = transcript(page.as_mut(), None).expect("dump");
        assert!(out.contains("text \"Row 0\" ["), "{out}");
        assert!(out.contains("text \"Row 3\" ["), "{out}");
        // The four rows sit below a spacer, not at the top of the viewport.
        assert!(y_of(&out, "Row 0") > 0, "{out}");
        assert!(y_of(&out, "Row 0") < y_of(&out, "Row 3"), "{out}");
    }

    #[test]
    fn timeline_long_scrolled_to_the_end_shows_the_newest_row() {
        let mut page = build("timeline_long");
        let out = transcript(page.as_mut(), Some("scroll -100000\ndump\n")).expect("script");
        assert!(out.contains("text \"Row 9999\" ["), "{out}");
        assert!(!out.contains("text \"Row 0\" ["), "{out}");
    }

    #[test]
    fn timeline_long_logs_one_start_request_at_the_top() {
        let mut page = build("timeline_long");
        let script = "scroll -100000\nscroll 100000\nscroll 100000\n";
        let out = transcript(page.as_mut(), Some(script)).expect("script");
        assert_eq!(out.matches("load more: start").count(), 1, "{out}");
        assert!(!out.contains("load more: end"), "{out}");
    }
}
