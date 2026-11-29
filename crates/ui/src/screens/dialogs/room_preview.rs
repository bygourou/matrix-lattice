//! Room preview dialog (F41a): the room an alias link names, when we are not in it. It shows
//! what the core could see of the room (name, alias, topic, members) and joins it with Join, when
//! anyone can join it. A room that needs an invite, or takes knock requests only, gets its line
//! and only Close. The room's picture is not shown: [`Avatar`] takes decoded images, not MXC URIs,
//! and no dialog loads them yet.
//!
//! The dialog never talks to the core. `update` queues a [`Command`], the app sends what
//! [`State::take_outbox`] returns, and the core's answer comes back to [`State::on_event`]. Only
//! the answer to our own join counts. The app builds the dialog with [`State::dialog`] and closes
//! it on the [`Outcome`] it takes.

use crate::theme::fonts::text;
use iced::widget::Column;
use iced::{Element, Length};
use lattice_core::api::rooms::{RoomPreviewInfo, RoomsCmd, RoomsEvt};
use lattice_core::api::{Command, ErrorKind, Event, RequestId, RoomId};

use crate::screens::extras::streamer;
use crate::t;
use crate::theme::{self, fonts};
use crate::widgets::avatar::{self, Avatar};
use crate::widgets::modal::Dialog;

/// Width of the dialog, in logical pixels.
const DIALOG_WIDTH: f32 = 480.0;

/// The room preview the dialog shows, and the join asked for it.
#[derive(Debug, Default)]
pub struct State {
    /// Whether the dialog is open.
    open: bool,
    /// What the core could see of the room.
    preview: Option<RoomPreviewInfo>,
    /// The alias the link named.
    alias: String,
    /// The servers the link named, to join through.
    via: Vec<String>,
    /// The request of the join being asked (answered by `Joined` or by an error).
    joining: Option<RequestId>,
    /// Why the last join failed.
    error: Option<ErrorKind>,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
    /// How the dialog ended, once it did.
    outcome: Option<Outcome>,
}

/// Dialog messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// Join the room.
    Join,
    /// Close the dialog.
    Close,
}

/// How the dialog ended; the app closes it on any outcome.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// The room is joined: open it.
    OpenRoom(RoomId),
    /// Closed without a room.
    Closed,
}

impl State {
    /// Opens the dialog on `preview`, the room `alias` names, joined through `via`.
    pub fn open(&mut self, preview: RoomPreviewInfo, alias: String, via: Vec<String>) {
        self.reset();
        self.preview = Some(preview);
        self.alias = alias;
        self.via = via;
        self.open = true;
        self.outcome = None;
    }

    /// Closes the dialog without an outcome (the app's session ended). A join still running is
    /// forgotten: its late answer is ignored.
    pub fn close(&mut self) {
        self.reset();
        self.outcome = None;
    }

    /// Cancels the dialog, unless a join runs: the request cannot be stopped, and its answer is
    /// the one that opens the room. The app closes the dialog on the [`Outcome::Closed`] it takes.
    pub fn cancel(&mut self) {
        if !self.open || self.busy() {
            return;
        }
        self.reset();
        self.outcome = Some(Outcome::Closed);
    }

    /// Whether the dialog is open.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Whether a join is running. The buttons are off meanwhile.
    pub fn busy(&self) -> bool {
        self.joining.is_some()
    }

    /// Takes the commands the app must send.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Takes how the dialog ended, if it did.
    pub fn take_outcome(&mut self) -> Option<Outcome> {
        self.outcome.take()
    }

    /// The core is not connected, so the join was not sent: the dialog stops waiting and shows
    /// the failure.
    pub fn send_failed(&mut self) {
        if self.joining.take().is_some() {
            self.error = Some(ErrorKind::Network);
        }
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) {
        if !self.open {
            return;
        }
        match message {
            Message::Join => self.join(),
            Message::Close => self.cancel(),
        }
    }

    /// Applies a core event: the answer to our join opens the room, and a failure shows its
    /// line and makes the dialog idle again.
    pub fn on_event(&mut self, event: &Event) {
        if !self.open {
            return;
        }
        match event {
            Event::Rooms(RoomsEvt::Joined { request, room }) if self.is_joining(*request) => {
                self.reset();
                self.outcome = Some(Outcome::OpenRoom(room.clone()));
            }
            Event::Error {
                request: Some(request),
                kind,
                ..
            } if self.is_joining(*request) => {
                self.joining = None;
                self.error = Some(kind.clone());
            }
            _ => {}
        }
    }

    /// The preview, with Join when anyone can join the room, and Close. `wrap` turns the
    /// dialog's messages into the app's.
    pub fn dialog<'a, M: Clone + 'a>(
        &'a self,
        wrap: impl Fn(Message) -> M + Copy + 'a,
    ) -> Dialog<'a, M> {
        let busy = self.busy();
        let title = t!("w11-room-preview-title");
        let mut dialog = Dialog::new(title, self.body().map(wrap))
            .secondary(t!("w5-action-close"), (!busy).then(|| wrap(Message::Close)))
            .close_button(true)
            .width(DIALOG_WIDTH);
        if self
            .preview
            .as_ref()
            .is_some_and(|preview| preview.can_join)
        {
            let label = if busy {
                t!("w11-room-preview-joining")
            } else {
                t!("w11-room-preview-join")
            };
            dialog = dialog.primary(label, (!busy).then(|| wrap(Message::Join)));
        }
        dialog
    }

    /// Whether `request` is the join being asked.
    fn is_joining(&self, request: RequestId) -> bool {
        self.joining == Some(request)
    }

    /// Queues the join of the room, through the servers of the link. Nothing when the room
    /// cannot be joined or a join runs.
    fn join(&mut self) {
        let Some(preview) = self.preview.as_ref() else {
            return;
        };
        if !preview.can_join || self.busy() {
            return;
        }
        let request = RequestId::next();
        self.joining = Some(request);
        self.error = None;
        self.outbox.push(Command::Rooms(RoomsCmd::JoinRoom {
            request,
            target: self.alias.clone(),
            via: self.via.clone(),
        }));
    }

    /// Clears the dialog and closes it. The outcome is left alone.
    fn reset(&mut self) {
        self.open = false;
        self.preview = None;
        self.alias.clear();
        self.via.clear();
        self.joining = None;
        self.error = None;
    }

    /// The initials, name, alias, topic and members of the room, the line for a room that cannot
    /// be joined from here, and the line of a failed join.
    fn body(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let colors = &tokens.colors;
        let Some(preview) = self.preview.as_ref() else {
            return Column::new().into();
        };
        let alias = preview.alias.clone().unwrap_or_else(|| self.alias.clone());
        let name = preview.name.clone().unwrap_or_else(|| alias.clone());

        let avatar: Element<'_, Message> = Avatar::new(preview.room.as_str(), Some(name.as_str()))
            .mxc(preview.avatar.as_ref())
            .size(avatar::XL)
            .view();
        let mut column = Column::new()
            .spacing(tokens.space.x2)
            .width(Length::Fill)
            .push(avatar)
            .push(
                text(streamer::name(&name).into_owned())
                    .size(tokens.font.size_heading_sm)
                    .font(fonts::weight(tokens.font.weight_semibold))
                    .color(colors.text_primary),
            )
            .push(
                text(alias)
                    .size(tokens.font.size_body_sm)
                    .color(colors.text_secondary),
            );
        if let Some(topic) = preview.topic.as_ref().filter(|topic| !topic.is_empty()) {
            column = column.push(
                text(topic.clone())
                    .size(tokens.font.size_body_md)
                    .color(colors.text_primary),
            );
        }
        if let Some(count) = preview.member_count {
            column = column.push(
                text(t!("w11-room-preview-members", count = count))
                    .size(tokens.font.size_body_xs)
                    .color(colors.text_secondary),
            );
        }
        if let Some(notice) = join_notice(preview) {
            column = column.push(
                text(notice)
                    .size(tokens.font.size_body_sm)
                    .color(colors.text_secondary),
            );
        }
        if let Some(kind) = &self.error {
            column = column.push(crate::widgets::error_text::error_text(error_text(kind)));
        }
        column.into()
    }
}

/// The line that says why the room cannot be joined from here: a room that takes knock requests
/// only (Lattice does not send them yet), or one that needs an invite. `None` when anyone can
/// join it.
fn join_notice(preview: &RoomPreviewInfo) -> Option<String> {
    if preview.can_join {
        None
    } else if preview.can_knock {
        Some(t!("w11-room-preview-knock-only"))
    } else {
        Some(t!("w11-room-preview-cannot-join"))
    }
}

/// The line of a failed join: a network failure gets its own message.
fn error_text(kind: &ErrorKind) -> String {
    match kind {
        ErrorKind::Network => t!("w11-room-preview-network-failed"),
        _ => t!("w11-room-preview-join-failed"),
    }
}

#[cfg(test)]
mod tests {
    use lattice_core::api::Area;
    use lattice_core::api::rooms::Membership;

    use super::*;

    fn preview(can_join: bool) -> RoomPreviewInfo {
        RoomPreviewInfo {
            room: RoomId::from("!design:lattice.test"),
            name: Some("Design review".to_owned()),
            topic: Some("Weekly design sync".to_owned()),
            alias: Some("#design:lattice.test".to_owned()),
            avatar: None,
            member_count: Some(3),
            membership: None::<Membership>,
            can_join,
            can_knock: false,
        }
    }

    /// The dialog open on a joinable room, asked through `via`.
    fn opened(can_join: bool) -> State {
        let mut state = State::default();
        state.open(
            preview(can_join),
            "#design:lattice.test".to_owned(),
            vec!["lattice.test".to_owned()],
        );
        state
    }

    /// The join requests queued so far.
    fn joins(state: &mut State) -> Vec<(RequestId, String, Vec<String>)> {
        state
            .take_outbox()
            .into_iter()
            .filter_map(|command| match command {
                Command::Rooms(RoomsCmd::JoinRoom {
                    request,
                    target,
                    via,
                }) => Some((request, target, via)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn preview_join_sends_join_with_via() {
        let mut state = opened(true);
        state.update(Message::Join);
        let sent = joins(&mut state);
        let [(request, target, via)] = sent.as_slice() else {
            panic!("one join is asked, got {sent:?}");
        };
        assert_eq!(target, "#design:lattice.test");
        assert_eq!(via, &vec!["lattice.test".to_owned()]);
        assert!(state.busy());

        // A second press while the join runs sends nothing.
        state.update(Message::Join);
        assert!(joins(&mut state).is_empty());

        state.on_event(&Event::Rooms(RoomsEvt::Joined {
            request: *request,
            room: RoomId::from("!design:lattice.test"),
        }));
        assert_eq!(
            state.take_outcome(),
            Some(Outcome::OpenRoom(RoomId::from("!design:lattice.test")))
        );
        assert!(!state.is_open());
    }

    #[test]
    fn preview_join_error_is_shown() {
        let mut state = opened(true);
        state.update(Message::Join);
        let [(request, _, _)] = joins(&mut state).try_into().expect("one join");
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Network,
        });
        assert!(!state.busy(), "the dialog is idle again");
        assert!(state.is_open(), "the dialog stays open");
        assert_eq!(state.take_outcome(), None);
        assert_eq!(state.error, Some(ErrorKind::Network));

        // Trying again clears the line and asks once more.
        state.update(Message::Join);
        assert_eq!(state.error, None);
        assert_eq!(joins(&mut state).len(), 1);
    }

    #[test]
    fn preview_without_join_offers_close_only() {
        let mut state = opened(false);
        state.update(Message::Join);
        assert!(joins(&mut state).is_empty(), "nothing is asked");
        assert!(!state.busy());
        state.update(Message::Close);
        assert!(!state.is_open());
        assert_eq!(state.take_outcome(), Some(Outcome::Closed));
    }

    #[test]
    fn cancel_is_refused_while_the_join_runs() {
        let mut state = opened(true);
        state.update(Message::Join);
        state.cancel();
        assert!(state.is_open());
        assert_eq!(state.take_outcome(), None);
    }

    #[test]
    fn send_failed_stops_the_join_and_shows_its_line() {
        let mut state = opened(true);
        state.update(Message::Join);
        let _ = joins(&mut state);
        state.send_failed();
        assert!(!state.busy());
        assert_eq!(state.error, Some(ErrorKind::Network));
    }

    #[test]
    fn knock_only_room_gets_the_knock_line_not_the_invite_line() {
        let mut knock = preview(false);
        knock.can_knock = true;
        assert_eq!(
            join_notice(&knock).as_deref(),
            Some("This room only accepts requests to join, which Lattice can't send yet")
        );
        assert_eq!(
            join_notice(&preview(false)).as_deref(),
            Some("You need an invite to join this room.")
        );
        assert_eq!(join_notice(&preview(true)), None);
    }
}
