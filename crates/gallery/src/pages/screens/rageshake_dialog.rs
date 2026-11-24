//! Gallery page of the debug logs dialog (M3). The page keeps the dialog state: its messages are
//! applied to it, and each Send is uploaded by a fake host, as the app would do it: the upload
//! succeeds, except in the `failed` fixture. The request the dialog hands out is logged. Fixtures
//! are plain data; no network.

use iced::widget::Space;
use iced::{Element, Length};
use ui::screens::dialogs::rageshake::{Message, State};
use ui::widgets::modal;

use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `editing` (the empty form), `empty_error` (Send pressed with nothing
/// written), `sending` (the logs are uploading), `sent` (the host sent them) and `failed` (the
/// host could not send them: the message says why).
pub fn page() -> Page {
    Page {
        name: "rageshake_dialog",
        fixtures: &["editing", "empty_error", "sending", "sent", "failed"],
        build,
    }
}

/// Height of the base the dialog is centred over, in logical pixels.
const BASE_HEIGHT: f32 = 640.0;

/// The notes and the issue link of the fixtures that send.
const NOTES: &str = "The room list froze after I joined a space.";
const ISSUE: &str = "https://github.com/example/lattice/issues/42";

/// The error the host gives in the `failed` fixture.
const FAILURE: &str = "the server did not answer (HTTP 503)";

/// The host's answer to an upload, for `fixture`: the logs were sent, or they were not.
fn host_answer(fixture: &str) -> Result<(), String> {
    match fixture {
        "failed" => Err(FAILURE.to_owned()),
        _ => Ok(()),
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut state = State::default();
    state.open();
    let answer = host_answer(fixture);
    let mut log = Vec::new();
    match fixture {
        "empty_error" => state.update(Message::Send),
        "sending" | "sent" | "failed" => {
            state.update(Message::NotesChanged(NOTES.to_owned()));
            state.update(Message::IssueChanged(ISSUE.to_owned()));
            state.update(Message::Send);
            // The `sending` fixture stops while the upload is in flight.
            let answer = (fixture != "sending").then_some(&answer);
            log.extend(take_upload(&mut state, answer));
        }
        _ => {}
    }
    Box::new(RageshakePage { state, answer, log })
}

/// Takes the upload the dialog asked for, if one waits: its log line (the request is redacted by
/// its `Debug`). With `answer`, the fake host answers it at once.
fn take_upload(state: &mut State, answer: Option<&Result<(), String>>) -> Option<String> {
    let request = state.take_request()?;
    let line = format!("upload: {request:?}");
    if let Some(answer) = answer {
        state.on_result(request.ticket, answer.clone());
    }
    Some(line)
}

/// The page: the dialog over an empty base, its messages wrapped as [`PageMsg`], and the log of
/// the uploads it asked for.
struct RageshakePage {
    state: State,
    /// The answer of the fake host to an upload.
    answer: Result<(), String>,
    /// Log lines since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl PageView for RageshakePage {
    fn view(&self) -> Element<'_, PageMsg> {
        // The base gives the page its height: the dialog is centred over it.
        modal::modal(
            Space::new().width(Length::Fill).height(BASE_HEIGHT).into(),
            self.state.dialog(PageMsg::new),
            None,
        )
    }

    /// Applies a dialog message. A Send is uploaded by the fake host at once, and the logs of the
    /// upload are logged.
    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        self.state.update(message.clone());
        if let Some(line) = take_upload(&mut self.state, Some(&self.answer)) {
            self.log.push(line);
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
    fn editing_fixture_shows_the_form() {
        let out = dump("editing");
        for wanted in [
            "Submit debug logs",
            "Issue link (optional)",
            "Notes",
            "Send logs",
            "Cancel",
        ] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
        assert!(!out.contains("Please tell us"), "{out}");
    }

    #[test]
    fn empty_error_fixture_asks_for_a_reason() {
        let out = dump("empty_error");
        assert!(out.contains("Please tell us what went wrong"), "{out}");
    }

    #[test]
    fn sending_fixture_says_uploading_and_offers_no_send() {
        let out = dump("sending");
        assert!(out.contains("Uploading logs"), "{out}");
        assert!(!out.contains("Thank you"), "{out}");
    }

    #[test]
    fn sent_fixture_thanks_and_closes() {
        let out = dump("sent");
        assert!(out.contains("Logs sent. Thank you!"), "{out}");
        assert!(out.contains("Close"), "{out}");
        assert!(!out.contains("Issue link"), "{out}");
        assert!(!out.contains("Send logs"), "{out}");
    }

    #[test]
    fn failed_fixture_gives_the_reason() {
        let out = dump("failed");
        assert!(
            out.contains("Failed to send logs: the server did not answer (HTTP 503)"),
            "{out}"
        );
        assert!(out.contains("Send logs"), "{out}");
    }

    #[test]
    fn failed_fixture_shows_the_reason_before_the_send_button() {
        // The status is at the top of the body, so it is seen without scrolling past the fields.
        let out = dump("failed");
        let reason = out.find("Failed to send logs").expect("reason in the dump");
        let send = out.find("Send logs").expect("Send in the dump");
        assert!(reason < send, "the reason comes after Send:\n{out}");
    }

    #[test]
    fn sent_fixture_logs_the_upload_redacted() {
        let mut page = build("sent");
        let log = page.take_log();
        assert!(
            log.iter()
                .any(|line| line.starts_with("upload: ") && line.contains(ISSUE)),
            "{log:?}"
        );
        assert!(
            log.iter().all(|line| !line.contains(NOTES)),
            "the notes are not logged: {log:?}"
        );
    }
}
