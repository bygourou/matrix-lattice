//! Gallery page of the feedback dialog (F64b). The page keeps the dialog state: its messages are
//! applied to it, and the commands and the outcome it hands out are logged, as the app would act
//! on them. The fixtures differ by whether bug reports are configured: the debug logs button is
//! offered only then. Fixtures are plain data; no network.

use iced::widget::Space;
use iced::{Element, Length};
use ui::screens::dialogs::feedback::{Message, State};
use ui::widgets::modal;

use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `without_bug_reports` (the issue tracker only) and `with_bug_reports`
/// (the debug logs button is offered too).
pub fn page() -> Page {
    Page {
        name: "feedback_dialog",
        fixtures: &["without_bug_reports", "with_bug_reports"],
        build,
    }
}

/// Height of the base the dialog is centred over, in logical pixels.
const BASE_HEIGHT: f32 = 640.0;

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut state = State::default();
    state.open(fixture == "with_bug_reports");
    Box::new(FeedbackPage {
        state,
        log: Vec::new(),
    })
}

/// The page: the dialog over an empty base, its messages wrapped as [`PageMsg`], and the log of
/// what the dialog asked the app to do.
struct FeedbackPage {
    state: State,
    /// Log lines since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl PageView for FeedbackPage {
    fn view(&self) -> Element<'_, PageMsg> {
        // The base gives the page its height: the dialog is centred over it.
        modal::modal(
            Space::new().width(Length::Fill).height(BASE_HEIGHT).into(),
            self.state.dialog(PageMsg::new),
            None,
        )
    }

    /// Applies a dialog message, then logs the commands it queued and how it ended.
    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        self.state.update(message.clone());
        for command in self.state.take_outbox() {
            self.log.push(format!("command: {command:?}"));
        }
        if let Some(outcome) = self.state.take_outcome() {
            self.log.push(format!("outcome: {outcome:?}"));
        }
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness;

    /// The whole tree of the page.
    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript_capped(page.as_mut(), None, 0).expect("dump")
    }

    #[test]
    fn feedback_hides_debug_logs_without_endpoint() {
        let out = dump("without_bug_reports");
        assert!(out.contains("Feedback"), "{out}");
        assert!(out.contains("Open the issue tracker"), "{out}");
        assert!(!out.contains("Send debug logs"), "{out}");
        assert!(out.contains("Close"), "{out}");
    }

    #[test]
    fn with_bug_reports_fixture_offers_debug_logs() {
        let out = dump("with_bug_reports");
        assert!(out.contains("Send debug logs"), "{out}");
        assert!(out.contains("Close"), "{out}");
    }
}
