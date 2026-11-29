//! Export chat dialog (W11): Element's Export Chat, opened from the room info card. It asks for
//! the format (HTML, plain text or JSON), the part of the room (from the beginning, or the last
//! messages) and whether the attachments are included. With attachments the file is a zip, and
//! each attachment is limited in size.
//!
//! The dialog never saves a file itself. Export asks the app for the save dialog (see
//! [`State::take_save_request`]); the path chosen comes back to [`State::path_chosen`], which
//! queues `RoomsCmd::ExportChat`. While the export runs, Cancel queues `RoomsCmd::CancelExport`,
//! and the core's answers (progress, finished, failure) drive the dialog. A cancelled export
//! closes the dialog without a message. The app sends what [`State::take_outbox`] returns, and
//! closes the dialog on the [`Outcome`] it takes.

use std::path::PathBuf;

use crate::theme::fonts::text;
use iced::widget::Column;
use iced::{Element, Length};
use lattice_core::api::rooms::{ExportFormat, ExportOptions, ExportRange, RoomsCmd, RoomsEvt};
use lattice_core::api::{Command, ErrorKind, Event, RequestId, RoomId};

use crate::t;
use crate::theme;
use crate::widgets::checkbox::checkbox;
use crate::widgets::error_text::error_text;
use crate::widgets::modal::Dialog;
use crate::widgets::radio::radio_group_disabled;
use crate::widgets::text_field::text_field;

/// Width of the dialog, in logical pixels.
const DIALOG_WIDTH: f32 = 480.0;

/// Fewest and most messages of a "last messages" export.
const MIN_MESSAGES: u32 = 1;
const MAX_MESSAGES: u32 = 10_000;
const DEFAULT_MESSAGES: u32 = 100;

/// Smallest and largest size limit of an attachment, in megabytes.
const MIN_SIZE_MB: u32 = 1;
const MAX_SIZE_MB: u32 = 2_000;
const DEFAULT_SIZE_MB: u32 = 8;

/// Bytes in a megabyte.
const BYTES_PER_MB: u64 = 1024 * 1024;

/// The error the core answers a cancelled export with.
const CANCELLED: &str = "export cancelled";

/// The part of the room the export covers, as the radio buttons choose it. The count of the
/// last messages is kept in the dialog as typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RangeChoice {
    /// Every event of the room.
    #[default]
    FromBeginning,
    /// The last messages, as many as the count field says.
    LastMessages,
}

/// Dialog messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// The output format was picked.
    FormatChanged(ExportFormat),
    /// The part of the room was picked.
    RangeChanged(RangeChoice),
    /// The count of the last messages was typed.
    MessagesChanged(String),
    /// The attachments were turned on or off.
    AttachmentsChanged(bool),
    /// The size limit of an attachment was typed, in megabytes.
    SizeChanged(String),
    /// Export: asks where to save the file.
    Export,
    /// Cancel: closes the form, or stops the export that runs.
    Cancel,
    /// Close, once the export failed.
    Close,
}

/// How the dialog ended, for the app to act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Closed without an export (Cancel, Escape, or an export that was cancelled).
    Closed,
    /// The file was written; `skipped_attachments` attachments were left out.
    Exported {
        /// Attachments over the size limit, or not downloadable.
        skipped_attachments: u32,
    },
}

/// Where the export stands.
#[derive(Debug, Clone, Default, PartialEq)]
enum Phase {
    /// The form is filled in by the user.
    #[default]
    Editing,
    /// The save dialog is open: the app asked where to save the file.
    Choosing,
    /// The core writes the file: its progress so far.
    Exporting { request: RequestId, events: u32 },
    /// The export failed: the error is shown until the dialog is closed.
    Failed(ErrorKind),
}

/// Dialog state: the room, the form, where the export stands, the commands it queued and how it
/// ended.
#[derive(Debug)]
pub struct State {
    /// Whether the dialog is open.
    open: bool,
    /// The room exported.
    room: Option<RoomId>,
    /// The name of the room, for the suggested file name.
    room_name: String,
    /// The local date of the export, `YYYY-MM-DD`, for the suggested file name.
    date: String,
    /// The output format.
    format: ExportFormat,
    /// The part of the room.
    range: RangeChoice,
    /// The count of the last messages, as typed.
    messages: String,
    /// Whether the attachments are included.
    attachments: bool,
    /// Whether the user chose the attachments themselves: then the format no longer sets them.
    attachments_touched: bool,
    /// The size limit of an attachment, in megabytes, as typed.
    size_mb: String,
    /// Where the export stands.
    phase: Phase,
    /// The options of the export, from Export until the path is chosen.
    pending: Option<ExportOptions>,
    /// The suggested file name the app must ask a save dialog for, not yet asked.
    save_request: Option<String>,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
    /// How the dialog ended, once it did.
    outcome: Option<Outcome>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            open: false,
            room: None,
            room_name: String::new(),
            date: String::new(),
            format: ExportFormat::Html,
            range: RangeChoice::default(),
            messages: DEFAULT_MESSAGES.to_string(),
            attachments: true,
            attachments_touched: false,
            size_mb: DEFAULT_SIZE_MB.to_string(),
            phase: Phase::default(),
            pending: None,
            save_request: None,
            outbox: Vec::new(),
            outcome: None,
        }
    }
}

impl State {
    /// Opens the dialog on `room`, named `room_name`, with the export dated `date` (`YYYY-MM-DD`).
    /// The form starts with its defaults: HTML, the whole room, attachments on.
    pub fn open(&mut self, room: RoomId, room_name: String, date: String) {
        *self = Self::default();
        self.open = true;
        self.room = Some(room);
        self.room_name = room_name;
        self.date = date;
    }

    /// Whether the dialog is open.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Whether an export is under way: the save dialog is open, or the core writes the file. The
    /// dialog cannot be dismissed then.
    pub fn busy(&self) -> bool {
        matches!(self.phase, Phase::Choosing | Phase::Exporting { .. })
    }

    /// Whether the form can be changed: nothing runs and nothing failed.
    fn editable(&self) -> bool {
        self.phase == Phase::Editing
    }

    /// Closes the dialog and records that it was closed (Escape, a click on the overlay). Ignored
    /// while an export is under way.
    pub fn cancel(&mut self) {
        if !self.open || self.busy() {
            return;
        }
        self.open = false;
        self.outcome = Some(Outcome::Closed);
    }

    /// Takes the commands the dialog queued.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Takes how the dialog ended, if it did.
    pub fn take_outcome(&mut self) -> Option<Outcome> {
        self.outcome.take()
    }

    /// Takes the suggested file name of the save dialog the app must open, if one was asked.
    pub fn take_save_request(&mut self) -> Option<String> {
        self.save_request.take()
    }

    /// The save dialog's answer: the path to write the export to, or `None` when it was
    /// cancelled (the form comes back). A path queues the export.
    pub fn path_chosen(&mut self, path: Option<PathBuf>) {
        if self.phase != Phase::Choosing {
            return;
        }
        let options = self.pending.take();
        let (Some(options), Some(destination), Some(room)) = (options, path, self.room.clone())
        else {
            self.phase = Phase::Editing;
            return;
        };
        let request = RequestId::next();
        self.outbox.push(Command::Rooms(RoomsCmd::ExportChat {
            request,
            room,
            options,
            destination,
        }));
        self.phase = Phase::Exporting { request, events: 0 };
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) {
        if !self.open {
            return;
        }
        match message {
            Message::FormatChanged(format) if self.editable() => {
                self.format = format;
                if !self.attachments_touched {
                    self.attachments = format == ExportFormat::Html;
                }
            }
            Message::RangeChanged(range) if self.editable() => self.range = range,
            Message::MessagesChanged(value) if self.editable() => self.messages = value,
            Message::AttachmentsChanged(on) if self.editable() => {
                self.attachments = on;
                self.attachments_touched = true;
            }
            Message::SizeChanged(value) if self.editable() => self.size_mb = value,
            Message::Export => self.start_export(),
            Message::Cancel => match self.phase {
                Phase::Exporting { request, .. } => {
                    self.outbox
                        .push(Command::Rooms(RoomsCmd::CancelExport { request }));
                }
                _ => self.cancel(),
            },
            Message::Close => self.cancel(),
            // A form change while the export runs or failed: dropped.
            Message::FormatChanged(_)
            | Message::RangeChanged(_)
            | Message::MessagesChanged(_)
            | Message::AttachmentsChanged(_)
            | Message::SizeChanged(_) => {}
        }
    }

    /// Applies a core event: the progress and the end of the export it started, or its failure.
    /// A cancelled export closes the dialog silently.
    pub fn on_event(&mut self, event: &Event) {
        if !self.open {
            return;
        }
        match event {
            Event::Rooms(RoomsEvt::ExportProgress { request, events })
                if self.is_exporting(*request) =>
            {
                self.phase = Phase::Exporting {
                    request: *request,
                    events: *events,
                };
            }
            Event::Rooms(RoomsEvt::ExportFinished {
                request,
                skipped_attachments,
                ..
            }) if self.is_exporting(*request) => {
                self.finish(Outcome::Exported {
                    skipped_attachments: *skipped_attachments,
                });
            }
            Event::Error {
                request: Some(request),
                kind,
                ..
            } if self.is_exporting(*request) => {
                if matches!(kind, ErrorKind::Other(message) if message == CANCELLED) {
                    self.finish(Outcome::Closed);
                } else {
                    self.phase = Phase::Failed(kind.clone());
                }
            }
            _ => {}
        }
    }

    /// Tells the dialog that its export command was not sent (no core is connected): the export
    /// stops and the failure is shown.
    pub fn send_failed(&mut self) {
        if matches!(self.phase, Phase::Exporting { .. }) {
            self.phase = Phase::Failed(ErrorKind::Network);
        }
    }

    /// The form, the status line and the buttons. `wrap` turns the dialog's messages into the
    /// app's.
    pub fn dialog<'a, M: Clone + 'a>(
        &'a self,
        wrap: impl Fn(Message) -> M + Copy + 'a,
    ) -> Dialog<'a, M> {
        let dialog = Dialog::new(t!("w11-export-title"), self.body().map(wrap))
            .close_button(true)
            .width(DIALOG_WIDTH);
        let export_enabled = self.editable() && self.options().is_some();
        match self.phase {
            Phase::Editing => dialog
                .secondary(t!("w6-actions-cancel"), Some(wrap(Message::Cancel)))
                .primary(
                    t!("w11-export-action"),
                    export_enabled.then(|| wrap(Message::Export)),
                ),
            Phase::Choosing => dialog
                .secondary(t!("w6-actions-cancel"), None)
                .primary(t!("w11-export-action"), None),
            Phase::Exporting { .. } => {
                dialog.primary(t!("w6-actions-cancel"), Some(wrap(Message::Cancel)))
            }
            Phase::Failed(_) => dialog.primary(t!("w5-action-close"), Some(wrap(Message::Close))),
        }
    }

    /// Whether `request` is the export under way.
    fn is_exporting(&self, request: RequestId) -> bool {
        matches!(self.phase, Phase::Exporting { request: current, .. } if current == request)
    }

    /// Closes the dialog with `outcome`.
    fn finish(&mut self, outcome: Outcome) {
        self.phase = Phase::Editing;
        self.open = false;
        self.outcome = Some(outcome);
    }

    /// Asks for the save dialog with the file name of the export, when the form is valid.
    fn start_export(&mut self) {
        if !self.editable() {
            return;
        }
        let Some(options) = self.options() else {
            return;
        };
        let extension = extension(options.format, options.attachments);
        self.save_request = Some(file_name(&self.room_name, &self.date, extension));
        self.pending = Some(options);
        self.phase = Phase::Choosing;
    }

    /// The options of the export as the form says them, `None` while a number is out of range.
    fn options(&self) -> Option<ExportOptions> {
        let range = match self.range {
            RangeChoice::FromBeginning => ExportRange::Beginning,
            RangeChoice::LastMessages => {
                ExportRange::LastMessages(parse_in(&self.messages, MIN_MESSAGES, MAX_MESSAGES)?)
            }
        };
        // The size limit only counts with attachments: without them it is not checked.
        let size = parse_in(&self.size_mb, MIN_SIZE_MB, MAX_SIZE_MB);
        let size = match (self.attachments, size) {
            (true, None) => return None,
            (_, size) => size.unwrap_or(DEFAULT_SIZE_MB),
        };
        Some(ExportOptions {
            format: self.format,
            range,
            attachments: self.attachments,
            max_attachment_bytes: u64::from(size) * BYTES_PER_MB,
        })
    }

    /// The form, then the status: the progress of the export, or its failure.
    fn body(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let colors = &tokens.colors;
        let editable = self.editable();

        let html = t!("w11-export-format-html");
        let plain = t!("w11-export-format-text");
        let json = t!("w11-export-format-json");
        let formats = [
            (ExportFormat::Html, html.as_str()),
            (ExportFormat::PlainText, plain.as_str()),
            (ExportFormat::Json, json.as_str()),
        ];
        let all = t!("w11-export-range-all");
        let last = t!("w11-export-range-last");
        let ranges = [
            (RangeChoice::FromBeginning, all.as_str()),
            (RangeChoice::LastMessages, last.as_str()),
        ];

        let mut body = Column::new()
            .width(Length::Fill)
            .spacing(tokens.space.x3)
            .push(label(t!("w11-export-format-label")))
            .push(radio_group_disabled(
                &formats,
                Some(self.format),
                Message::FormatChanged,
                !editable,
            ))
            .push(label(t!("w11-export-range-label")))
            .push(radio_group_disabled(
                &ranges,
                Some(self.range),
                Message::RangeChanged,
                !editable,
            ));

        if self.range == RangeChoice::LastMessages {
            let field_label = t!("w11-export-num-messages");
            let placeholder = t!("w11-export-num-messages-placeholder");
            let mut field = text_field(
                Some(&field_label),
                &self.messages,
                &placeholder,
                Message::MessagesChanged,
            );
            if parse_in(&self.messages, MIN_MESSAGES, MAX_MESSAGES).is_none() {
                let invalid = t!(
                    "w11-export-num-messages-invalid",
                    min = MIN_MESSAGES,
                    max = MAX_MESSAGES
                );
                field = field.error(&invalid);
            }
            field = if editable {
                field.on_submit(Message::Export)
            } else {
                field.disabled()
            };
            body = body.push(Element::from(field));
        }

        let toggle = editable.then_some(Message::AttachmentsChanged as fn(bool) -> Message);
        body = body.push(checkbox(
            t!("w11-export-attachments"),
            self.attachments,
            toggle,
        ));

        if self.attachments {
            let field_label = t!("w11-export-size-limit");
            let mut field = text_field(Some(&field_label), &self.size_mb, "", Message::SizeChanged);
            if parse_in(&self.size_mb, MIN_SIZE_MB, MAX_SIZE_MB).is_none() {
                let invalid = t!(
                    "w11-export-size-invalid",
                    min = MIN_SIZE_MB,
                    max = MAX_SIZE_MB
                );
                field = field.error(&invalid);
            }
            field = if editable {
                field.on_submit(Message::Export)
            } else {
                field.disabled()
            };
            body = body.push(Element::from(field));
        }

        match &self.phase {
            Phase::Exporting { events, .. } => {
                body = body.push(
                    text(t!("w11-export-progress", count = *events))
                        .size(tokens.font.size_body_sm)
                        .color(colors.text_secondary),
                );
            }
            Phase::Failed(kind) => body = body.push(error_text(error_message(kind))),
            Phase::Editing | Phase::Choosing => {}
        }
        body.into()
    }
}

/// A caption above a group of the form.
fn label<'a>(value: String) -> Element<'a, Message> {
    let tokens = theme::active();
    text(value)
        .size(tokens.font.size_body_sm)
        .color(tokens.colors.text_secondary)
        .into()
}

/// The text of a failed export: a network failure gets its own message.
fn error_message(kind: &ErrorKind) -> String {
    match kind {
        ErrorKind::Network => t!("w11-export-error-network"),
        _ => t!("w11-export-failed"),
    }
}

/// `value` as a number in `min..=max`, `None` when it is not one (spaces around it are ignored).
fn parse_in(value: &str, min: u32, max: u32) -> Option<u32> {
    value
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|number| (min..=max).contains(number))
}

/// The file extension of an export: zip with attachments, else the format's.
fn extension(format: ExportFormat, attachments: bool) -> &'static str {
    match (attachments, format) {
        (true, _) => "zip",
        (false, ExportFormat::Html) => "html",
        (false, ExportFormat::PlainText) => "txt",
        (false, ExportFormat::Json) => "json",
    }
}

/// The suggested file name: `<room name> - Chat Export - <date>.<extension>`. Characters a file
/// name cannot hold are replaced by `_`.
fn file_name(room_name: &str, date: &str, extension: &str) -> String {
    let room: String = room_name
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    format!("{room} - Chat Export - {date}.{extension}")
}

#[cfg(test)]
mod tests {
    use lattice_core::api::Area;

    use super::*;

    const ROOM: &str = "!design:lattice.test";
    const DATE: &str = "2026-11-27";
    const MB: u64 = BYTES_PER_MB;

    /// The dialog open on the design room, dated `DATE`.
    fn opened() -> State {
        let mut state = State::default();
        state.open(RoomId::from(ROOM), "Design".to_owned(), DATE.to_owned());
        state
    }

    /// Clicks Export and takes the file name the save dialog is asked for.
    fn export(state: &mut State) -> Option<String> {
        state.update(Message::Export);
        state.take_save_request()
    }

    /// The single export command queued, with its request.
    fn export_command(state: &mut State) -> (RequestId, ExportOptions, PathBuf) {
        match state.take_outbox().as_slice() {
            [
                Command::Rooms(RoomsCmd::ExportChat {
                    request,
                    options,
                    destination,
                    ..
                }),
            ] => (*request, options.clone(), destination.clone()),
            other => panic!("one ExportChat command, got {other:?}"),
        }
    }

    /// The request of the export under way, from the command it queued.
    fn running(state: &mut State) -> RequestId {
        export(state);
        state.path_chosen(Some(PathBuf::from("/exports/design.zip")));
        export_command(state).0
    }

    fn error(request: RequestId, kind: ErrorKind) -> Event {
        Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind,
        }
    }

    #[test]
    fn defaults_are_html_from_the_beginning_with_attachments() {
        let state = opened();
        assert!(state.is_open());
        assert_eq!(state.format, ExportFormat::Html);
        assert_eq!(state.range, RangeChoice::FromBeginning);
        assert_eq!(state.messages, "100");
        assert!(state.attachments);
        assert_eq!(state.size_mb, "8");
        assert_eq!(
            state.options(),
            Some(ExportOptions {
                format: ExportFormat::Html,
                range: ExportRange::Beginning,
                attachments: true,
                max_attachment_bytes: 8 * MB,
            })
        );
    }

    #[test]
    fn attachments_follow_the_format_until_the_user_chooses() {
        let mut state = opened();
        state.update(Message::FormatChanged(ExportFormat::PlainText));
        assert!(!state.attachments);
        state.update(Message::FormatChanged(ExportFormat::Json));
        assert!(!state.attachments);
        state.update(Message::FormatChanged(ExportFormat::Html));
        assert!(state.attachments);

        state.update(Message::AttachmentsChanged(false));
        state.update(Message::FormatChanged(ExportFormat::Html));
        assert!(!state.attachments, "a choice of the user is kept");
    }

    #[test]
    fn last_messages_must_be_between_1_and_10000() {
        let mut state = opened();
        state.update(Message::RangeChanged(RangeChoice::LastMessages));
        for value in ["0", "10001", "-1", "x", ""] {
            state.update(Message::MessagesChanged(value.to_owned()));
            assert_eq!(state.options(), None, "{value:?} is refused");
            assert_eq!(export(&mut state), None, "{value:?} asks for no file");
        }
        for (value, count) in [("1", 1), (" 10000 ", 10_000)] {
            state.update(Message::MessagesChanged(value.to_owned()));
            assert_eq!(
                state.options().map(|options| options.range),
                Some(ExportRange::LastMessages(count))
            );
        }
    }

    #[test]
    fn size_limit_is_checked_only_with_attachments() {
        let mut state = opened();
        for value in ["0", "2001", "abc"] {
            state.update(Message::SizeChanged(value.to_owned()));
            assert_eq!(
                state.options(),
                None,
                "{value:?} is refused with attachments"
            );
        }
        state.update(Message::SizeChanged("1".to_owned()));
        assert_eq!(
            state.options().map(|options| options.max_attachment_bytes),
            Some(MB)
        );
        state.update(Message::SizeChanged("2000".to_owned()));
        assert_eq!(
            state.options().map(|options| options.max_attachment_bytes),
            Some(2000 * MB)
        );

        state.update(Message::SizeChanged("0".to_owned()));
        state.update(Message::AttachmentsChanged(false));
        assert!(
            state.options().is_some(),
            "no attachments: the limit is not checked"
        );
    }

    #[test]
    fn export_asks_for_a_file_named_with_the_extension() {
        let cases = [
            (ExportFormat::Html, true, "zip"),
            (ExportFormat::Html, false, "html"),
            (ExportFormat::PlainText, false, "txt"),
            (ExportFormat::Json, false, "json"),
        ];
        for (format, attachments, extension) in cases {
            let mut state = opened();
            state.update(Message::FormatChanged(format));
            state.update(Message::AttachmentsChanged(attachments));
            let name = export(&mut state).expect("a save request");
            assert_eq!(
                name,
                format!("Design - Chat Export - {DATE}.{extension}"),
                "{format:?} with attachments {attachments}"
            );
            assert!(state.busy(), "the save dialog is open");
        }
    }

    #[test]
    fn room_name_characters_a_file_name_cannot_hold_are_replaced() {
        assert_eq!(
            file_name("a/b:c?", DATE, "html"),
            "a_b_c_ - Chat Export - 2026-11-27.html"
        );
    }

    #[test]
    fn chosen_path_queues_the_export_with_the_options() {
        let mut state = opened();
        state.update(Message::RangeChanged(RangeChoice::LastMessages));
        state.update(Message::MessagesChanged("50".to_owned()));
        assert!(export(&mut state).is_some());
        state.path_chosen(Some(PathBuf::from("/exports/design.zip")));

        let (_, options, destination) = export_command(&mut state);
        assert_eq!(
            options,
            ExportOptions {
                format: ExportFormat::Html,
                range: ExportRange::LastMessages(50),
                attachments: true,
                max_attachment_bytes: 8 * MB,
            }
        );
        assert_eq!(destination, PathBuf::from("/exports/design.zip"));
        assert!(matches!(state.phase, Phase::Exporting { events: 0, .. }));
    }

    #[test]
    fn cancelled_save_returns_to_the_form() {
        let mut state = opened();
        assert!(export(&mut state).is_some());
        state.path_chosen(None);
        assert!(state.take_outbox().is_empty());
        assert!(!state.busy());
        assert!(export(&mut state).is_some(), "Export works again");
    }

    #[test]
    fn progress_counts_the_events_read() {
        let mut state = opened();
        let request = running(&mut state);
        state.on_event(&Event::Rooms(RoomsEvt::ExportProgress {
            request,
            events: 42,
        }));
        assert!(matches!(state.phase, Phase::Exporting { events: 42, .. }));
        assert!(state.busy());
    }

    #[test]
    fn finished_closes_and_reports_the_skipped_attachments() {
        let mut state = opened();
        let request = running(&mut state);
        state.on_event(&Event::Rooms(RoomsEvt::ExportFinished {
            request,
            path: PathBuf::from("/exports/design.zip"),
            events: 120,
            skipped_attachments: 3,
        }));
        assert!(!state.is_open());
        assert_eq!(
            state.take_outcome(),
            Some(Outcome::Exported {
                skipped_attachments: 3
            })
        );
    }

    #[test]
    fn error_shows_the_failure_until_close() {
        let mut state = opened();
        let request = running(&mut state);
        state.on_event(&error(request, ErrorKind::Network));
        assert!(state.is_open());
        assert!(matches!(state.phase, Phase::Failed(ErrorKind::Network)));

        state.update(Message::Close);
        assert!(!state.is_open());
        assert_eq!(state.take_outcome(), Some(Outcome::Closed));
    }

    #[test]
    fn cancelled_export_closes_silently() {
        let mut state = opened();
        let request = running(&mut state);
        state.on_event(&error(request, ErrorKind::Other(CANCELLED.to_owned())));
        assert!(!state.is_open());
        assert_eq!(state.take_outcome(), Some(Outcome::Closed));
    }

    #[test]
    fn cancel_button_stops_the_running_export() {
        let mut state = opened();
        let request = running(&mut state);
        state.update(Message::Cancel);
        assert!(state.is_open(), "the dialog waits for the core's answer");
        assert!(matches!(
            state.take_outbox().as_slice(),
            [Command::Rooms(RoomsCmd::CancelExport { request: sent })] if *sent == request
        ));
    }

    #[test]
    fn busy_dialog_cannot_be_dismissed() {
        let mut state = opened();
        assert!(export(&mut state).is_some());
        state.cancel();
        assert!(state.is_open(), "the save dialog is open");

        state.path_chosen(Some(PathBuf::from("/exports/design.zip")));
        state.cancel();
        assert!(state.is_open(), "the export runs");
    }

    #[test]
    fn answers_of_other_requests_are_ignored() {
        let mut state = opened();
        let _ = running(&mut state);
        state.on_event(&Event::Rooms(RoomsEvt::ExportFinished {
            request: RequestId::next(),
            path: PathBuf::from("/elsewhere.zip"),
            events: 1,
            skipped_attachments: 0,
        }));
        assert!(state.is_open());
        assert_eq!(state.take_outcome(), None);
    }

    #[test]
    fn failed_send_shows_the_failure() {
        let mut state = opened();
        let _ = running(&mut state);
        state.send_failed();
        assert!(matches!(state.phase, Phase::Failed(ErrorKind::Network)));
    }

    #[test]
    fn form_is_frozen_while_running() {
        let mut state = opened();
        let _ = running(&mut state);
        state.update(Message::FormatChanged(ExportFormat::Json));
        assert_eq!(state.format, ExportFormat::Html);
    }
}
