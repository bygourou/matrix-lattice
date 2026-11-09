//! Source dialog (W11, F15b): shows the original JSON of a message, as element-web's view
//! source dialog does. The core answers with the pretty-printed JSON, or with nothing when the
//! event has none (a local echo, or an event that left the open timeline).

use iced::alignment::Vertical;
use iced::widget::{column, row, scrollable, text};
use iced::{Element, Font, Length};
use lattice_core::api::timeline::{TimelineCmd, TimelineEvt};
use lattice_core::api::{Command, Event, RequestId};

use super::MessageRef;
use crate::t;
use crate::theme;
use crate::widgets::spinner;

/// Side of the spinner shown while the JSON is awaited, in logical pixels.
const SPINNER_SIZE: f32 = 16.0;

/// Height of the box the JSON scrolls in, in logical pixels.
const JSON_HEIGHT: f32 = 480.0;

/// Dialog state.
#[derive(Debug, Default)]
pub struct State {
    /// The message shown, `None` while the dialog is closed.
    message: Option<MessageRef>,
    /// The request whose answer is awaited.
    request: Option<RequestId>,
    /// What the dialog shows.
    source: Source,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
}

/// What the dialog shows for the message.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
enum Source {
    /// The core's answer is awaited.
    #[default]
    Loading,
    /// The pretty-printed JSON.
    Json(String),
    /// The core has no JSON for the event, or the request failed.
    Unavailable,
}

impl State {
    /// Opens the dialog for `message` and asks the core for its JSON.
    pub fn open(&mut self, message: MessageRef) {
        let request = RequestId::next();
        self.outbox
            .push(Command::Timeline(TimelineCmd::GetEventSource {
                request,
                room: message.room.clone(),
                event: message.event.clone(),
            }));
        self.message = Some(message);
        self.request = Some(request);
        self.source = Source::Loading;
    }

    /// Closes the dialog. Commands already queued are still sent.
    pub fn close(&mut self) {
        self.message = None;
        self.request = None;
        self.source = Source::Loading;
    }

    /// Whether the dialog is open.
    pub fn is_open(&self) -> bool {
        self.message.is_some()
    }

    /// Applies a core event: the answer to the JSON request.
    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::Timeline(TimelineEvt::EventSource { request, json })
                if self.request == Some(*request) =>
            {
                self.request = None;
                self.source = json.clone().map_or(Source::Unavailable, Source::Json);
            }
            Event::Error {
                request: Some(request),
                ..
            } if self.request == Some(*request) => {
                self.request = None;
                self.source = Source::Unavailable;
            }
            _ => {}
        }
    }

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Renders the dialog body: the room and event IDs, then the JSON (or its state).
    pub fn view<'a, M: 'a>(&'a self) -> Element<'a, M> {
        let Some(message) = &self.message else {
            return text("").into();
        };
        let tokens = theme::active();
        let colors = &tokens.colors;

        let room = t!("w11-source-room-id", id = message.room.as_str());
        let event = t!("w11-source-event-id", id = message.event.as_str());
        let ids = column![
            text(room)
                .size(tokens.font.size_body_sm)
                .color(colors.text_secondary),
            text(event)
                .size(tokens.font.size_body_sm)
                .color(colors.text_secondary),
        ]
        .spacing(tokens.space.x1);

        let body: Element<'a, M> = match &self.source {
            Source::Loading => row![
                spinner::spinner_static(SPINNER_SIZE),
                text(t!("w11-source-loading")).color(colors.text_secondary),
            ]
            .spacing(tokens.space.x2)
            .align_y(Vertical::Center)
            .into(),
            Source::Json(json) => scrollable(
                text(json.as_str())
                    .font(Font::MONOSPACE)
                    .size(tokens.font.size_root)
                    .color(colors.text_primary),
            )
            .width(Length::Fill)
            .height(Length::Fixed(JSON_HEIGHT))
            .into(),
            Source::Unavailable => text(t!("w11-source-unavailable"))
                .color(colors.text_secondary)
                .into(),
        };

        column![ids, body].spacing(tokens.space.x3).into()
    }
}

#[cfg(test)]
mod tests {
    use lattice_core::api::{Area, ErrorKind, EventId, RoomId};

    use super::*;

    fn message() -> MessageRef {
        MessageRef {
            room: RoomId::from("!from:example.org"),
            event: EventId::from("$msg"),
        }
    }

    /// The request of the single command in `state`'s outbox.
    fn asked(state: &mut State) -> RequestId {
        let commands = state.take_outbox();
        assert_eq!(commands.len(), 1, "one command expected: {commands:?}");
        match &commands[0] {
            Command::Timeline(TimelineCmd::GetEventSource { request, .. }) => *request,
            other => panic!("unexpected command {other:?}"),
        }
    }

    #[test]
    fn source_shows_json_when_answered() {
        let mut state = State::default();
        state.open(message());
        let request = asked(&mut state);

        state.on_event(&Event::Timeline(TimelineEvt::EventSource {
            request,
            json: Some("{\n  \"type\": \"m.room.message\"\n}".to_owned()),
        }));

        assert_eq!(
            state.source,
            Source::Json("{\n  \"type\": \"m.room.message\"\n}".to_owned())
        );
    }

    #[test]
    fn source_unavailable_when_none() {
        let mut state = State::default();
        state.open(message());
        let request = asked(&mut state);

        state.on_event(&Event::Timeline(TimelineEvt::EventSource {
            request,
            json: None,
        }));

        assert_eq!(state.source, Source::Unavailable);
    }

    #[test]
    fn source_unavailable_when_the_request_fails() {
        let mut state = State::default();
        state.open(message());
        let request = asked(&mut state);

        state.on_event(&Event::Error {
            area: Area::Timeline,
            request: Some(request),
            kind: ErrorKind::NotFound,
        });

        assert_eq!(state.source, Source::Unavailable);
    }

    #[test]
    fn source_loads_until_answered() {
        let mut state = State::default();
        state.open(message());
        let _ = asked(&mut state);
        assert_eq!(state.source, Source::Loading);
        assert!(state.is_open());
    }

    #[test]
    fn answers_for_another_request_are_ignored() {
        let mut state = State::default();
        state.open(message());
        let _ = asked(&mut state);

        state.on_event(&Event::Timeline(TimelineEvt::EventSource {
            request: RequestId::next(),
            json: Some("{}".to_owned()),
        }));

        assert_eq!(state.source, Source::Loading);
    }
}
