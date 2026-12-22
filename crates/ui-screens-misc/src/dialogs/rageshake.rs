//! Submit debug logs dialog (M3): Element's "Submit debug logs". The user writes notes and,
//! optionally, the link of the issue the logs are about; Send asks the host to upload the logs.
//! The dialog shows Sending, then Sent ("Thank you!"), or the failure.
//!
//! The dialog never talks to the core or the network. The app takes the [`Request`] that
//! [`State::take_request`] returns, uploads it through the host, and gives the result back with
//! [`State::on_result`]. The app builds the dialog with [`State::dialog`] and closes it on the
//! [`Outcome`] it takes.

use crate::theme::fonts::text;
use iced::alignment::Vertical;
use iced::widget::{Column, Row};
use iced::{Element, Length};

use crate::t;
use crate::theme;
use crate::widgets::error_text::error_text;
use crate::widgets::modal::Dialog;
use crate::widgets::spinner;
use crate::widgets::text_field::text_field;

/// Width of the dialog, in logical pixels.
const DIALOG_WIDTH: f32 = 520.0;

/// Side of the spinner shown while the logs are uploaded, in logical pixels.
const SPINNER_SIZE: f32 = 16.0;

/// The example of an issue link, shown in the empty issue field.
const ISSUE_PLACEHOLDER: &str = "https://github.com/…";

/// The logs to send: the notes the user wrote, and the issue link when there is one.
#[derive(Clone, PartialEq)]
pub struct Request {
    /// The notes, as written.
    pub notes: String,
    /// The issue link, trimmed; `None` when the field was empty.
    pub issue_url: Option<String>,
    /// The upload's ticket: the app gives it back with the answer, see [`State::on_result`].
    pub ticket: u64,
}

impl Request {
    /// The text uploaded with the logs: the issue link first, then the notes, both trimmed. With
    /// no notes, the issue link alone.
    pub fn text(&self) -> String {
        let notes = self.notes.trim();
        match self.issue_url.as_deref() {
            Some(url) if notes.is_empty() => url.to_owned(),
            Some(url) => format!("{url}\n\n{notes}"),
            None => notes.to_owned(),
        }
    }
}

/// The notes are not printed: a debug line shows their length only.
impl std::fmt::Debug for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Request")
            .field("notes", &format_args!("{} bytes", self.notes.len()))
            .field("issue_url", &self.issue_url)
            .field("ticket", &self.ticket)
            .finish()
    }
}

/// Where the upload is.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Phase {
    /// The fields are open for editing.
    #[default]
    Editing,
    /// The logs are being uploaded by the host.
    Sending,
    /// The host sent the logs.
    Sent,
    /// The host could not send the logs; the message says why.
    Failed(String),
}

/// What the status line says, when it says something.
#[derive(Debug, Clone, PartialEq)]
enum StatusLine {
    /// Send was pressed with both fields empty.
    Empty,
    /// The logs are being uploaded.
    Uploading,
    /// The host could not send the logs; the message says why.
    Failed(String),
}

/// Dialog messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// The notes were edited.
    NotesChanged(String),
    /// The issue link was edited.
    IssueChanged(String),
    /// Send the logs.
    Send,
    /// Close the dialog.
    Close,
}

/// How the dialog ended; the app closes it on any outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Closed.
    Closed,
}

/// The fields, the upload and the answer of the host.
#[derive(Debug, Default)]
pub struct State {
    /// Whether the dialog is open.
    open: bool,
    /// The notes typed.
    notes: String,
    /// The issue link typed.
    issue: String,
    /// Where the upload is.
    phase: Phase,
    /// Whether Send was pressed with both fields empty.
    empty_error: bool,
    /// The logs to upload, waiting for the app to take them.
    request: Option<Request>,
    /// How the dialog ended, once it did.
    outcome: Option<Outcome>,
    /// The ticket of the last upload. It counts up on each Send and is never reset, so an answer
    /// to an earlier upload cannot be taken for the current one.
    ticket: u64,
}

impl State {
    /// Opens the dialog with empty fields.
    pub fn open(&mut self) {
        self.reset();
        self.outcome = None;
        self.open = true;
    }

    /// Whether the dialog is open.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Where the upload is.
    pub fn phase(&self) -> &Phase {
        &self.phase
    }

    /// The ticket of the last upload asked for.
    pub fn ticket(&self) -> u64 {
        self.ticket
    }

    /// Closes the dialog and records that it was closed (Esc, a click on the overlay).
    pub fn cancel(&mut self) {
        if !self.open {
            return;
        }
        self.reset();
        self.outcome = Some(Outcome::Closed);
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) {
        if !self.open {
            return;
        }
        match message {
            Message::NotesChanged(notes) => {
                if self.phase != Phase::Sending {
                    self.notes = notes;
                    self.empty_error = false;
                }
            }
            Message::IssueChanged(issue) => {
                if self.phase != Phase::Sending {
                    self.issue = issue;
                    self.empty_error = false;
                }
            }
            Message::Send => self.send(),
            Message::Close => self.cancel(),
        }
    }

    /// Takes the logs the app must upload, if Send was pressed.
    pub fn take_request(&mut self) -> Option<Request> {
        self.request.take()
    }

    /// Gives the host's answer to the upload with `ticket`. Only the answer of the upload in flight
    /// counts: after Close, with no upload running, or for an earlier upload (a dialog closed and
    /// opened again since), it is ignored.
    pub fn on_result(&mut self, ticket: u64, result: Result<(), String>) {
        if self.phase != Phase::Sending || ticket != self.ticket {
            return;
        }
        self.phase = match result {
            Ok(()) => Phase::Sent,
            Err(message) => Phase::Failed(message),
        };
    }

    /// Takes how the dialog ended, if it did.
    pub fn take_outcome(&mut self) -> Option<Outcome> {
        self.outcome.take()
    }

    /// The fields and the status, with Cancel and Send (or Close once the logs are sent). `wrap`
    /// turns the dialog's messages into the app's.
    pub fn dialog<'a, M: Clone + 'a>(
        &'a self,
        wrap: impl Fn(Message) -> M + Copy + 'a,
    ) -> Dialog<'a, M> {
        let dialog = Dialog::new(t!("w10-rageshake-title"), self.body().map(wrap));
        let dialog = match self.phase {
            Phase::Sent => dialog.primary(t!("w5-action-close"), Some(wrap(Message::Close))),
            Phase::Sending => dialog
                .secondary(t!("w10-rageshake-cancel"), Some(wrap(Message::Close)))
                .primary(t!("w10-rageshake-send"), None),
            Phase::Editing | Phase::Failed(_) => dialog
                .secondary(t!("w10-rageshake-cancel"), Some(wrap(Message::Close)))
                .primary(t!("w10-rageshake-send"), Some(wrap(Message::Send))),
        };
        dialog.close_button(true).width(DIALOG_WIDTH)
    }

    /// Send: asks for the upload, unless both fields are empty.
    fn send(&mut self) {
        if matches!(self.phase, Phase::Sending | Phase::Sent) {
            return;
        }
        let issue = self.issue.trim();
        if self.notes.trim().is_empty() && issue.is_empty() {
            self.empty_error = true;
            return;
        }
        self.ticket = self.ticket.wrapping_add(1);
        self.request = Some(Request {
            notes: self.notes.clone(),
            issue_url: (!issue.is_empty()).then(|| issue.to_owned()),
            ticket: self.ticket,
        });
        self.empty_error = false;
        self.phase = Phase::Sending;
    }

    /// Clears the fields and the upload, and closes the dialog. The outcome is left alone.
    fn reset(&mut self) {
        self.open = false;
        self.notes.clear();
        self.issue.clear();
        self.phase = Phase::Editing;
        self.empty_error = false;
        self.request = None;
    }

    /// The status line: the empty-fields error, the upload, or the failure. `None` when there is
    /// nothing to say.
    fn status(&self) -> Option<StatusLine> {
        if self.empty_error {
            return Some(StatusLine::Empty);
        }
        match &self.phase {
            Phase::Sending => Some(StatusLine::Uploading),
            Phase::Failed(error) => Some(StatusLine::Failed(error.clone())),
            Phase::Editing | Phase::Sent => None,
        }
    }

    /// The status line, the description and the fields. Once the logs are sent, only the thank
    /// you line is left. The status line comes first, above the fields: it is the body's first
    /// line, so it is not left below the fold of the fields.
    fn body(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let colors = &tokens.colors;
        let size_sm = tokens.font.size_body_sm;

        if self.phase == Phase::Sent {
            return Column::new()
                .width(Length::Fill)
                .push(
                    text(t!("w10-rageshake-thank-you"))
                        .size(tokens.font.size_body_md)
                        .color(colors.text_primary),
                )
                .into();
        }

        let issue_label = t!("w10-rageshake-issue");
        let notes_label = t!("w10-rageshake-notes");
        let help = t!("w10-rageshake-additional-context");
        let mut column = Column::new().spacing(tokens.space.x3).width(Length::Fill);
        if let Some(status) = self.status() {
            column = column.push(status_view(status));
        }
        column
            .push(
                text(t!("w10-rageshake-description"))
                    .size(size_sm)
                    .color(colors.text_secondary),
            )
            .push(
                text(t!("w10-rageshake-introduction"))
                    .size(tokens.font.size_body_md)
                    .color(colors.text_primary),
            )
            .push(text_field(
                Some(issue_label.as_str()),
                &self.issue,
                ISSUE_PLACEHOLDER,
                Message::IssueChanged,
            ))
            .push(
                text_field(
                    Some(notes_label.as_str()),
                    &self.notes,
                    "",
                    Message::NotesChanged,
                )
                .help(help.as_str()),
            )
            .into()
    }
}

/// The status line as an element: the error (selectable, with its Copy button), or the upload
/// with its spinner.
fn status_view<'a>(status: StatusLine) -> Element<'a, Message> {
    match status {
        StatusLine::Empty => error_text(t!("w10-rageshake-error-empty")),
        StatusLine::Uploading => {
            let tokens = theme::active();
            Row::new()
                .spacing(tokens.space.x2)
                .align_y(Vertical::Center)
                .push(spinner::spinner_static(SPINNER_SIZE))
                .push(
                    text(t!("w10-rageshake-uploading"))
                        .size(tokens.font.size_body_sm)
                        .color(tokens.colors.text_secondary),
                )
                .into()
        }
        StatusLine::Failed(error) => error_text(t!("w10-rageshake-failed", error = error.as_str())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The dialog open, with `notes` and `issue` typed.
    fn filled(notes: &str, issue: &str) -> State {
        let mut state = State::default();
        state.open();
        state.update(Message::NotesChanged(notes.to_owned()));
        state.update(Message::IssueChanged(issue.to_owned()));
        state
    }

    #[test]
    fn send_with_empty_fields_shows_error_and_no_request() {
        let mut state = filled("  ", " \t ");
        state.update(Message::Send);
        assert!(state.empty_error);
        assert_eq!(state.take_request(), None);
        assert_eq!(state.phase(), &Phase::Editing);
    }

    #[test]
    fn empty_send_is_the_status_line() {
        let mut state = filled("  ", "");
        assert_eq!(state.status(), None);
        state.update(Message::Send);
        assert_eq!(state.status(), Some(StatusLine::Empty));
    }

    #[test]
    fn the_status_line_follows_the_upload() {
        let mut state = filled("logs", "");
        state.update(Message::Send);
        assert_eq!(state.status(), Some(StatusLine::Uploading));
        state.on_result(state.ticket(), Err("no route".to_owned()));
        assert_eq!(
            state.status(),
            Some(StatusLine::Failed("no route".to_owned()))
        );
        state.update(Message::Send);
        assert_eq!(state.status(), Some(StatusLine::Uploading));
        state.on_result(state.ticket(), Ok(()));
        assert_eq!(state.status(), None, "nothing to say once sent");
    }

    #[test]
    fn send_takes_request_with_trimmed_issue() {
        let mut state = filled("the sync stopped", "  https://github.com/x/y/issues/3 ");
        state.update(Message::Send);
        let request = state.take_request().expect("a request");
        assert_eq!(request.notes, "the sync stopped");
        assert_eq!(
            request.issue_url.as_deref(),
            Some("https://github.com/x/y/issues/3")
        );
        assert_eq!(state.phase(), &Phase::Sending);
        assert_eq!(state.take_request(), None, "the request is taken once");
    }

    #[test]
    fn request_text_puts_issue_first() {
        let with_both = Request {
            notes: "  it broke  ".to_owned(),
            issue_url: Some("https://example.org/1".to_owned()),
            ticket: 1,
        };
        assert_eq!(with_both.text(), "https://example.org/1\n\nit broke");

        let issue_only = Request {
            notes: " \n ".to_owned(),
            issue_url: Some("https://example.org/1".to_owned()),
            ticket: 1,
        };
        assert_eq!(issue_only.text(), "https://example.org/1");

        let notes_only = Request {
            notes: " it broke ".to_owned(),
            issue_url: None,
            ticket: 1,
        };
        assert_eq!(notes_only.text(), "it broke");
    }

    #[test]
    fn result_ok_moves_to_sent() {
        let mut state = filled("logs", "");
        state.update(Message::Send);
        state.on_result(state.ticket(), Ok(()));
        assert_eq!(state.phase(), &Phase::Sent);
    }

    #[test]
    fn result_err_moves_to_failed_and_send_retries() {
        let mut state = filled("logs", "");
        state.update(Message::Send);
        state.on_result(state.ticket(), Err("no route".to_owned()));
        assert_eq!(state.phase(), &Phase::Failed("no route".to_owned()));

        state.update(Message::Send);
        assert_eq!(state.phase(), &Phase::Sending);
        let request = state.take_request().expect("a retry request");
        assert_eq!(request.notes, "logs");
    }

    #[test]
    fn result_after_close_is_ignored() {
        let mut state = filled("logs", "");
        state.update(Message::Send);
        state.update(Message::Close);
        state.on_result(state.ticket(), Ok(()));
        assert_eq!(state.phase(), &Phase::Editing);
        assert!(!state.is_open());
    }

    #[test]
    fn stale_result_after_reopen_is_ignored() {
        let mut state = filled("first", "");
        state.update(Message::Send);
        let old = state.take_request().expect("a request").ticket;
        state.update(Message::Close);

        state.open();
        state.update(Message::NotesChanged("second".to_owned()));
        state.update(Message::Send);
        let new = state.take_request().expect("a request").ticket;
        assert_ne!(old, new);

        state.on_result(old, Err("old failure".to_owned()));
        assert_eq!(state.phase(), &Phase::Sending, "the old answer is ignored");

        state.on_result(new, Ok(()));
        assert_eq!(state.phase(), &Phase::Sent);
    }

    #[test]
    fn edits_ignored_while_sending() {
        let mut state = filled("logs", "");
        state.update(Message::Send);
        state.update(Message::NotesChanged("other".to_owned()));
        state.update(Message::IssueChanged("https://example.org".to_owned()));
        assert_eq!(state.notes, "logs");
        assert_eq!(state.issue, "");

        state.on_result(state.ticket(), Err("x".to_owned()));
        state.update(Message::NotesChanged("later".to_owned()));
        assert_eq!(state.notes, "later", "edits work again once failed");
    }

    #[test]
    fn close_sets_outcome() {
        let mut state = filled("logs", "");
        state.update(Message::Send);
        state.update(Message::Close);
        assert!(!state.is_open());
        assert_eq!(state.phase(), &Phase::Editing);
        assert_eq!(state.take_outcome(), Some(Outcome::Closed));
        assert_eq!(state.take_outcome(), None);

        state.open();
        state.cancel();
        assert_eq!(state.take_outcome(), Some(Outcome::Closed));
    }

    #[test]
    fn request_debug_redacts_notes() {
        let request = Request {
            notes: "my secret room !abc:example.org".to_owned(),
            issue_url: Some("https://example.org/1".to_owned()),
            ticket: 1,
        };
        let debug = format!("{request:?}");
        assert!(!debug.contains("secret"), "{debug}");
        assert!(!debug.contains("!abc"), "{debug}");
        let bytes = format!("{} bytes", request.notes.len());
        assert!(debug.contains(&bytes), "{debug}");
    }
}
