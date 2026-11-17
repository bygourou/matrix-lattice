//! Edit history dialog (W11, F51): lists the versions of an edited message, newest first, under
//! their day, the oldest one labelled as the original. The core answers with every version; a
//! failed request shows an error with a Retry. The versions are shown as they are: there is no
//! diff between them.

use iced::alignment::Vertical;
use iced::widget::{column, container, row, scrollable, text};
use iced::{Element, Length};
use lattice_core::api::timeline::{EditRevision, TimelineCmd, TimelineEvt};
use lattice_core::api::{Command, Event, RequestId};

use super::MessageRef;
use crate::t;
use crate::theme;
use crate::widgets::button;
use crate::widgets::rich_text::{Doc, Target, parse, rich_text};
use crate::widgets::spinner;
use crate::widgets::time::{ClockFormat, date_separator, local_zone, now_ms, timeline_time};

/// Side of the spinner shown while the versions are awaited, in logical pixels.
const SPINNER_SIZE: f32 = 16.0;

/// Tallest the list of versions gets before it scrolls, in logical pixels.
const HISTORY_HEIGHT: f32 = 360.0;

/// Dialog state.
#[derive(Debug, Default)]
pub struct State {
    /// The message shown, `None` while the dialog is closed.
    message: Option<MessageRef>,
    /// The request whose answer is awaited.
    request: Option<RequestId>,
    /// What the dialog shows.
    history: History,
    /// Whether the times are shown on a 12-hour clock (the account's display setting).
    twelve_hour: bool,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
}

/// What the dialog shows for the message.
#[derive(Debug, Default)]
enum History {
    /// The core's answer is awaited.
    #[default]
    Loading,
    /// The versions, newest first.
    Loaded(Vec<Version>),
    /// The core failed to answer, or answered with no version.
    Failed,
}

/// One version of the message, as shown.
#[derive(Debug)]
struct Version {
    /// When the version was sent, ms since the epoch.
    timestamp_ms: u64,
    /// The plain body, shown when there is no rich one.
    body: String,
    /// The formatted body, parsed when the answer arrives.
    rich: Option<Doc>,
    /// Whether this is the first version of the message.
    original: bool,
}

/// Messages of the dialog.
#[derive(Debug, Clone)]
pub enum Message {
    /// Asks the core for the versions again.
    Retry,
    /// A link of a version was clicked. The dialog does not follow links.
    Link(Target),
}

impl State {
    /// Opens the dialog for `message` and asks the core for its versions. `twelve_hour` is the
    /// account's clock setting for the times of the versions.
    pub fn open(&mut self, message: MessageRef, twelve_hour: bool) {
        self.message = Some(message);
        self.twelve_hour = twelve_hour;
        self.request_versions();
    }

    /// Asks the core for the versions of the shown message, and waits for the answer.
    fn request_versions(&mut self) {
        let Some(message) = &self.message else {
            return;
        };
        let request = RequestId::next();
        self.outbox
            .push(Command::Timeline(TimelineCmd::FetchEditHistory {
                request,
                room: message.room.clone(),
                event: message.event.clone(),
            }));
        self.request = Some(request);
        self.history = History::Loading;
    }

    /// Closes the dialog. Commands already queued are still sent.
    pub fn close(&mut self) {
        self.message = None;
        self.request = None;
        self.history = History::Loading;
    }

    /// The clock format of the times of the versions.
    fn clock(&self) -> ClockFormat {
        if self.twelve_hour {
            ClockFormat::H12
        } else {
            ClockFormat::H24
        }
    }

    /// Whether the dialog is open.
    pub fn is_open(&self) -> bool {
        self.message.is_some()
    }

    /// Applies a message of the dialog.
    pub fn update(&mut self, message: Message) {
        match message {
            Message::Retry => self.request_versions(),
            // The dialog does not follow links: a click on one changes nothing.
            Message::Link(_) => {}
        }
    }

    /// Applies a core event: the answer to the versions request.
    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::Timeline(TimelineEvt::EditHistory {
                request, revisions, ..
            }) if self.request == Some(*request) => {
                self.request = None;
                self.history = versions(revisions);
            }
            Event::Error {
                request: Some(request),
                ..
            } if self.request == Some(*request) => {
                self.request = None;
                self.history = History::Failed;
            }
            _ => {}
        }
    }

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Renders the dialog body: the versions (or the loading line, or the error with Retry)
    /// in a box that scrolls past [`HISTORY_HEIGHT`].
    pub fn view(&self) -> Element<'_, Message> {
        if self.message.is_none() {
            return text("").into();
        }
        let tokens = theme::active();
        let colors = &tokens.colors;
        let body: Element<'_, Message> = match &self.history {
            History::Loading => row![
                spinner::spinner_static(SPINNER_SIZE),
                text(t!("w11-edit-history-loading")).color(colors.text_secondary),
            ]
            .spacing(tokens.space.x2)
            .align_y(Vertical::Center)
            .into(),
            History::Failed => column![
                text(t!("w11-edit-history-error")).color(colors.text_critical_primary),
                button::secondary(&t!("w11-edit-history-retry"), Some(Message::Retry)),
            ]
            .spacing(tokens.space.x2)
            .into(),
            History::Loaded(versions) => versions_view(versions, self.clock()),
        };
        container(scrollable(body).width(Length::Fill))
            .width(Length::Fill)
            .max_height(HISTORY_HEIGHT)
            .into()
    }
}

/// The versions of an answer, newest first. The core lists them oldest first, so the first one
/// is the original. An answer with no version is a failure.
fn versions(revisions: &[EditRevision]) -> History {
    if revisions.is_empty() {
        return History::Failed;
    }
    let mut versions: Vec<Version> = revisions
        .iter()
        .enumerate()
        .map(|(index, revision)| Version {
            timestamp_ms: revision.timestamp_ms,
            body: revision.body.clone(),
            rich: revision.formatted_html.as_deref().map(parse),
            original: index == 0,
        })
        .collect();
    versions.reverse();
    History::Loaded(versions)
}

/// The versions, newest first, each day under its own header. Each version shows its time, a
/// label on the original, and its body.
fn versions_view<'a>(versions: &'a [Version], clock: ClockFormat) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let now = now_ms();
    let zone = local_zone();
    let mut list = column![].spacing(tokens.space.x3);
    let mut day: Option<String> = None;
    for version in versions {
        let label = date_separator(version.timestamp_ms, now, &zone);
        if day.as_ref() != Some(&label) {
            list = list.push(
                text(label.clone())
                    .size(tokens.font.size_body_sm)
                    .color(colors.text_secondary),
            );
            day = Some(label);
        }
        let time = timeline_time(version.timestamp_ms, &zone, clock);
        let mut head = row![
            text(time)
                .size(tokens.font.size_body_sm)
                .color(colors.text_secondary)
        ]
        .spacing(tokens.space.x2)
        .align_y(Vertical::Center);
        if version.original {
            head = head.push(
                text(t!("w11-edit-history-original"))
                    .size(tokens.font.size_body_sm)
                    .color(colors.text_secondary),
            );
        }
        let content: Element<'a, Message> = match &version.rich {
            Some(doc) => rich_text(doc, |_| false, Message::Link),
            None => text(version.body.as_str())
                .size(tokens.font.size_root)
                .color(colors.text_primary)
                .into(),
        };
        list = list.push(column![head, content].spacing(tokens.space.x1));
    }
    list.into()
}

#[cfg(test)]
mod tests {
    use lattice_core::api::timeline::EditRevision;
    use lattice_core::api::{Area, ErrorKind, EventId, RoomId};

    use super::*;

    fn message() -> MessageRef {
        MessageRef {
            room: RoomId::from("!from:example.org"),
            event: EventId::from("$msg"),
            thread: None,
        }
    }

    fn revision(body: &str, timestamp_ms: u64) -> EditRevision {
        EditRevision {
            body: body.to_owned(),
            formatted_html: None,
            timestamp_ms,
        }
    }

    /// The request of the single command in `state`'s outbox.
    fn asked(state: &mut State) -> RequestId {
        let commands = state.take_outbox();
        assert_eq!(commands.len(), 1, "one command expected: {commands:?}");
        match &commands[0] {
            Command::Timeline(TimelineCmd::FetchEditHistory { request, .. }) => *request,
            other => panic!("unexpected command {other:?}"),
        }
    }

    fn answer(state: &mut State, request: RequestId, revisions: Vec<EditRevision>) {
        state.on_event(&Event::Timeline(TimelineEvt::EditHistory {
            request,
            event: EventId::from("$msg"),
            revisions,
        }));
    }

    /// The bodies of the loaded versions, newest first, with their original flag.
    fn loaded(state: &State) -> Vec<(String, bool)> {
        match &state.history {
            History::Loaded(versions) => versions
                .iter()
                .map(|version| (version.body.clone(), version.original))
                .collect(),
            other => panic!("loaded versions expected: {other:?}"),
        }
    }

    #[test]
    fn open_asks_for_the_history_and_loads_until_answered() {
        let mut state = State::default();
        state.open(message(), false);
        assert!(state.is_open());
        let commands = state.take_outbox();
        match &commands[..] {
            [Command::Timeline(TimelineCmd::FetchEditHistory { room, event, .. })] => {
                assert_eq!(room, &RoomId::from("!from:example.org"));
                assert_eq!(event, &EventId::from("$msg"));
            }
            other => panic!("one fetch expected: {other:?}"),
        }
        assert!(matches!(state.history, History::Loading));
    }

    #[test]
    fn the_clock_follows_the_account_setting() {
        let mut state = State::default();
        state.open(message(), true);
        assert!(matches!(state.clock(), ClockFormat::H12));
        state.close();
        state.open(message(), false);
        assert!(matches!(state.clock(), ClockFormat::H24));
    }

    #[test]
    fn versions_are_newest_first_and_the_oldest_is_the_original() {
        let mut state = State::default();
        state.open(message(), false);
        let request = asked(&mut state);
        answer(
            &mut state,
            request,
            vec![
                revision("first", 1_000),
                revision("second", 2_000),
                revision("third", 3_000),
            ],
        );
        assert_eq!(
            loaded(&state),
            vec![
                ("third".to_owned(), false),
                ("second".to_owned(), false),
                ("first".to_owned(), true),
            ]
        );
    }

    #[test]
    fn formatted_versions_are_parsed() {
        let mut state = State::default();
        state.open(message(), false);
        let request = asked(&mut state);
        answer(
            &mut state,
            request,
            vec![
                EditRevision {
                    formatted_html: Some("<b>bold</b>".to_owned()),
                    ..revision("bold", 1_000)
                },
                revision("plain", 2_000),
            ],
        );
        let History::Loaded(versions) = &state.history else {
            panic!("loaded versions expected");
        };
        assert!(versions[0].rich.is_none());
        assert!(versions[1].rich.is_some());
    }

    #[test]
    fn error_shows_failure_and_retry_asks_again() {
        let mut state = State::default();
        state.open(message(), false);
        let first = asked(&mut state);

        state.on_event(&Event::Error {
            area: Area::Timeline,
            request: Some(first),
            kind: ErrorKind::Network,
        });
        assert!(matches!(state.history, History::Failed));

        state.update(Message::Retry);
        let second = asked(&mut state);
        assert_ne!(first, second);
        assert!(matches!(state.history, History::Loading));

        answer(&mut state, second, vec![revision("only", 1_000)]);
        assert_eq!(loaded(&state), vec![("only".to_owned(), true)]);
    }

    #[test]
    fn empty_answer_is_a_failure() {
        let mut state = State::default();
        state.open(message(), false);
        let request = asked(&mut state);
        answer(&mut state, request, Vec::new());
        assert!(matches!(state.history, History::Failed));
    }

    #[test]
    fn answers_for_another_request_are_ignored() {
        let mut state = State::default();
        state.open(message(), false);
        let _ = asked(&mut state);

        answer(
            &mut state,
            RequestId::next(),
            vec![revision("stale", 1_000)],
        );
        assert!(matches!(state.history, History::Loading));
    }

    #[test]
    fn a_click_on_a_link_changes_nothing() {
        let mut state = State::default();
        state.open(message(), false);
        let request = asked(&mut state);
        answer(&mut state, request, vec![revision("plain", 1_000)]);
        state.update(Message::Link(Target::Href(
            "https://example.org".to_owned(),
        )));
        assert_eq!(loaded(&state), vec![("plain".to_owned(), true)]);
        assert!(state.take_outbox().is_empty());
    }
}
