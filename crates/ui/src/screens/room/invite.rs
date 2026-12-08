//! The invite and join screen, shown in place of the timeline for a room we are not in: the
//! preview of an invite with Accept and Decline, a Join button for a room we left, and a line
//! for a knock or a ban. Requests are tracked by ID, so their answers and errors find this
//! screen. Colours and sizes come from the active tokens ([`theme::active`]).

use crate::theme::fonts::text;
use iced::alignment::Horizontal;
use iced::widget::text::Wrapping;
use iced::widget::{Column, Row, container};
use iced::{Element, Length};
use lattice_core::api::rooms::{InvitePreview, Membership, Removal, RoomSummary};
use lattice_core::api::{Command, Event, RequestId, RoomId, RoomsCmd, RoomsEvt};

use crate::screens::extras::streamer;
use crate::t;
use crate::theme::{self, fonts};
use crate::widgets::avatar::Avatar;
use crate::widgets::button;
use crate::widgets::ellipsis::ellipsis;
use crate::widgets::spinner::spinner_static;

/// Side of the room avatar on the screen, in logical pixels.
const ROOM_AVATAR_SIZE: f32 = 64.0;

/// Side of the inviter's avatar, in logical pixels.
const INVITER_AVATAR_SIZE: f32 = 32.0;

/// Side of the spinner while the invite loads, in logical pixels.
const SPINNER_SIZE: f32 = 16.0;

/// The Forget button of a left or banned room. Disabled while another request is in flight.
fn forget_button<'a>(busy: bool) -> Element<'a, Message> {
    button::secondary(&t!("w6-room-forget"), (!busy).then_some(Message::Forget)).into()
}

/// Messages of the screen: the buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Message {
    /// Accept the invite.
    Accept,
    /// Decline the invite.
    Decline,
    /// Join the room (left rooms).
    Join,
    /// Forget the room (left or banned rooms): it leaves our list and the core drops its state.
    Forget,
}

/// What the screen knows: the invite preview and the requests in flight.
#[derive(Debug, Default)]
pub struct State {
    /// The preview of the invite, once it has arrived.
    preview: Option<InvitePreview>,
    /// The preview request in flight.
    preview_request: Option<RequestId>,
    /// The preview could not be loaded.
    preview_failed: bool,
    /// The accept, decline or join request in flight.
    action_request: Option<RequestId>,
    /// The last accept, decline or join failed.
    action_failed: bool,
    /// A decline sent from this screen was answered: the invite is gone.
    declined: bool,
    /// The action in flight is a decline.
    action_declines: bool,
    /// The action in flight is a forget.
    action_forgets: bool,
    /// A forget sent from this screen was answered: the room is gone from our list.
    forgotten: bool,
    /// Who removed us from the room (a kick or a ban), once answered; `None` when we left.
    removal: Option<Removal>,
    /// The removal request in flight.
    removal_request: Option<RequestId>,
}

impl State {
    /// Whether a decline sent from this screen succeeded.
    pub fn declined(&self) -> bool {
        self.declined
    }

    /// Whether a forget sent from this screen succeeded: the open room must close.
    pub fn forgotten(&self) -> bool {
        self.forgotten
    }

    /// Forgets the preview and the requests: the room view opened another room.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Asks who removed us from `room`, and why. The answer comes as an event.
    pub fn request_removal(&mut self, room: RoomId) -> Command {
        let request = RequestId::next();
        self.removal = None;
        self.removal_request = Some(request);
        Command::Rooms(RoomsCmd::GetRemoval { request, room })
    }

    /// Asks for the preview of the invite to `room`. The answer comes as an event.
    pub fn request_preview(&mut self, room: RoomId) -> Command {
        let request = RequestId::next();
        self.preview = None;
        self.preview_failed = false;
        self.preview_request = Some(request);
        Command::Rooms(RoomsCmd::GetInvitePreview { request, room })
    }

    /// The command of a button press on `room`. `None` while a request is in flight, or for a
    /// message that does not apply to the room's membership.
    pub fn command(&mut self, message: Message, room: &RoomSummary) -> Option<Command> {
        let applies = matches!(
            (message, room.membership),
            (Message::Accept | Message::Decline, Membership::Invited)
                | (Message::Join, Membership::Left)
                | (Message::Forget, Membership::Left | Membership::Banned)
        );
        if self.action_request.is_some() || !applies {
            return None;
        }
        let request = RequestId::next();
        let room_id = room.id.clone();
        let command = match message {
            Message::Accept => RoomsCmd::AcceptInvite {
                request,
                room: room_id,
            },
            Message::Decline => RoomsCmd::DeclineInvite {
                request,
                room: room_id,
                ignore_inviter: false,
            },
            Message::Join => RoomsCmd::JoinRoom {
                request,
                target: room.id.as_str().to_owned(),
                via: via(&room.id),
            },
            Message::Forget => RoomsCmd::Forget {
                request,
                room: room_id,
            },
        };
        self.action_request = Some(request);
        self.action_declines = matches!(message, Message::Decline);
        self.action_forgets = matches!(message, Message::Forget);
        self.action_failed = false;
        Some(Command::Rooms(command))
    }

    /// Applies a core event: the preview and the answers of the requests in flight.
    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::Rooms(RoomsEvt::InvitePreview { request, preview })
                if Some(*request) == self.preview_request =>
            {
                self.preview = Some(preview.clone());
                self.preview_request = None;
            }
            Event::Rooms(RoomsEvt::ActionDone { request })
            | Event::Rooms(RoomsEvt::Joined { request, .. })
                if Some(*request) == self.action_request =>
            {
                self.action_request = None;
                self.declined = self.action_declines;
                self.forgotten = self.action_forgets;
            }
            Event::Rooms(RoomsEvt::Removal {
                request, removal, ..
            }) if Some(*request) == self.removal_request => {
                self.removal = removal.clone();
                self.removal_request = None;
            }
            Event::Error {
                request: Some(request),
                ..
            } if Some(*request) == self.preview_request => {
                self.preview_request = None;
                self.preview_failed = true;
            }
            Event::Error {
                request: Some(request),
                ..
            } if Some(*request) == self.action_request => {
                self.action_request = None;
                self.action_failed = true;
            }
            _ => {}
        }
    }
}

/// The servers to join through: the one in the room ID (`!opaque:server`).
fn via(room: &RoomId) -> Vec<String> {
    room.as_str()
        .split_once(':')
        .map(|(_, server)| vec![server.to_owned()])
        .unwrap_or_default()
}

/// Renders the screen for `room`, which is not joined. `state` holds the preview and the
/// requests.
pub fn view<'a>(room: &'a RoomSummary, state: &'a State) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let busy = state.action_request.is_some();

    let avatar: Element<'a, Message> = Avatar::new(room.id.as_str(), Some(&room.name))
        .mxc(room.avatar.as_ref())
        .size(ROOM_AVATAR_SIZE)
        .view();
    let name = text(streamer::name(&room.name).into_owned())
        .size(tokens.font.size_heading_md)
        .font(fonts::weight(tokens.font.weight_semibold))
        .color(colors.text_primary)
        .wrapping(Wrapping::Word)
        .align_x(Horizontal::Center);

    let mut content = Column::new()
        .spacing(tokens.space.x3)
        .width(Length::Fill)
        .align_x(Horizontal::Center)
        .push(avatar)
        .push(name);

    match room.membership {
        Membership::Invited => {
            content = content.push(invite_details(state));
            if state.preview.is_some() || state.preview_failed {
                let accept =
                    button::primary(&t!("w6-room-accept"), (!busy).then_some(Message::Accept));
                let decline =
                    button::secondary(&t!("w6-room-decline"), (!busy).then_some(Message::Decline));
                content = content.push(
                    Row::new()
                        .spacing(tokens.space.x2)
                        .push(accept)
                        .push(decline),
                );
            }
        }
        Membership::Left => {
            if let Some(removal) = &state.removal {
                content = content.push(note(&removed_line(&name_of(room), removal)));
                if let Some(reason) = &removal.reason {
                    content = content.push(note(&t!(
                        "w6-room-removal-reason",
                        reason = reason.as_str()
                    )));
                }
            }
            let join = button::primary(&t!("w6-room-join"), (!busy).then_some(Message::Join));
            let forget = forget_button(busy);
            content = content.push(Row::new().spacing(tokens.space.x2).push(join).push(forget));
        }
        Membership::Knocked => {
            content = content.push(note(&t!("w6-room-requested")));
        }
        Membership::Banned => {
            let line = match &state.removal {
                Some(removal) => removed_line(&name_of(room), removal),
                None => t!("w6-room-banned"),
            };
            content = content.push(note(&line));
            if let Some(reason) = state
                .removal
                .as_ref()
                .and_then(|removal| removal.reason.as_ref())
            {
                content = content.push(note(&t!(
                    "w6-room-removal-reason",
                    reason = reason.as_str()
                )));
            }
            content = content.push(forget_button(busy));
        }
        Membership::Joined => {}
    }

    if state.action_failed {
        content = content.push(error(&t!("w6-room-error-action")));
    }

    container(content)
        .padding(tokens.space.x6)
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .into()
}

/// The name of `room` as the screen shows it (hidden in streamer mode).
fn name_of(room: &RoomSummary) -> String {
    streamer::name(&room.name).into_owned()
}

/// The line for a kick (`Left`) or a ban we did not choose, with the actor's name.
fn removed_line(room: &str, removal: &Removal) -> String {
    if removal.banned {
        t!(
            "w6-room-banned-by",
            room = room,
            actor = removal.actor_name.as_str()
        )
    } else {
        t!(
            "w6-room-removed-by",
            room = room,
            actor = removal.actor_name.as_str()
        )
    }
}

/// The inviter and the topic of the invite, or the loading line, or the error.
fn invite_details<'a>(state: &'a State) -> Element<'a, Message> {
    let tokens = theme::active();
    let mut details = Column::new()
        .spacing(tokens.space.x2)
        .width(Length::Fill)
        .align_x(Horizontal::Center);
    if state.preview_failed {
        return error(&t!("w6-room-error-invite"));
    }
    let Some(preview) = state.preview.as_ref() else {
        let loading = Row::new()
            .spacing(tokens.space.x2)
            .push(spinner_static::<Message>(SPINNER_SIZE))
            .push(text(t!("w6-room-loading-invite")).color(tokens.colors.text_secondary));
        return loading.into();
    };
    if let Some(inviter) = preview.inviter.as_ref() {
        let avatar: Element<'a, Message> =
            Avatar::new(inviter.id.as_str(), inviter.display_name.as_deref())
                .mxc(inviter.avatar.as_ref())
                .size(INVITER_AVATAR_SIZE)
                .view();
        let who = streamer::name(
            inviter
                .display_name
                .as_deref()
                .unwrap_or(inviter.id.as_str()),
        )
        .into_owned();
        let line = Row::new()
            .spacing(tokens.space.x2)
            .push(avatar)
            .push(text(t!("w6-room-invited-by")).color(tokens.colors.text_secondary))
            .push(text(who).color(tokens.colors.text_primary));
        details = details.push(line);
    }
    if let Some(topic) = preview.topic.as_deref().filter(|topic| !topic.is_empty()) {
        // One line that ends with an ellipsis when it does not fit: a long topic must not run past
        // the window edge, and an unbroken one has no word break to wrap at.
        details = details.push(
            ellipsis(topic.to_owned())
                .size(tokens.font.size_body_md)
                .color(tokens.colors.text_secondary),
        );
    }
    details.into()
}

/// A secondary line of the screen.
fn note<'a>(label: &str) -> Element<'a, Message> {
    let tokens = theme::active();
    text(label.to_owned())
        .size(tokens.font.size_body_md)
        .color(tokens.colors.text_secondary)
        .align_x(Horizontal::Center)
        .into()
}

/// An error line of the screen.
fn error<'a>(label: &str) -> Element<'a, Message> {
    let tokens = theme::active();
    text(label.to_owned())
        .size(tokens.font.size_body_md)
        .color(tokens.colors.text_critical_primary)
        .align_x(Horizontal::Center)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use lattice_core::api::UserId;
    use lattice_core::api::rooms::Inviter;

    #[test]
    fn via_is_the_server_of_the_room_id() {
        assert_eq!(via(&RoomId::from("!room:example.org")), ["example.org"]);
        assert!(via(&RoomId::from("!room")).is_empty());
    }

    fn room_with(membership: Membership) -> RoomSummary {
        RoomSummary {
            id: RoomId::from("!room:example.org"),
            name: "Room".to_owned(),
            avatar: None,
            last_message: None,
            timestamp_ms: None,
            unread_count: 0,
            highlight_count: 0,
            marked_unread: false,
            topic: None,
            is_dm: false,
            is_encrypted: true,
            is_favourite: false,
            is_low_priority: false,
            is_space: false,
            member_count: 2,
            membership,
        }
    }

    #[test]
    fn long_topic_stays_inside_a_narrow_screen() {
        let topic = "x".repeat(300);
        let state = State {
            preview: Some(InvitePreview {
                room: RoomId::from("!room:example.org"),
                name: "Room".to_owned(),
                topic: Some(topic.clone()),
                avatar: None,
                alias: None,
                is_dm: false,
                member_count: None,
                inviter: None,
            }),
            ..State::default()
        };
        let room = room_with(Membership::Invited);
        let mut sim = iced_test::simulator(container(view(&room, &state)).width(400.0));
        let width = sim
            .find(topic.as_str())
            .expect("the topic is on screen")
            .bounds()
            .width;
        assert!(
            width <= 400.0,
            "the topic is {width} px wide in a 400 px screen"
        );
    }

    #[test]
    fn accept_is_refused_for_a_left_room() {
        let mut state = State::default();
        let left = room_with(Membership::Left);
        assert!(state.command(Message::Accept, &left).is_none());
        assert!(state.command(Message::Decline, &left).is_none());
        assert!(state.action_request.is_none(), "no request is in flight");
    }

    #[test]
    fn join_is_refused_for_an_invite() {
        let mut state = State::default();
        let invite = room_with(Membership::Invited);
        assert!(state.command(Message::Join, &invite).is_none());
        assert!(state.action_request.is_none(), "no request is in flight");
    }

    #[test]
    fn join_is_sent_for_a_left_room() {
        let mut state = State::default();
        let left = room_with(Membership::Left);
        let command = state.command(Message::Join, &left);
        assert!(matches!(
            command,
            Some(Command::Rooms(RoomsCmd::JoinRoom { target, via, .. }))
                if target == "!room:example.org" && via == ["example.org"]
        ));
    }

    #[test]
    fn forget_is_sent_for_a_left_or_banned_room() {
        for membership in [Membership::Left, Membership::Banned] {
            let mut state = State::default();
            let command = state.command(Message::Forget, &room_with(membership));
            assert!(matches!(
                command,
                Some(Command::Rooms(RoomsCmd::Forget { room, .. }))
                    if room == RoomId::from("!room:example.org")
            ));
        }
    }

    #[test]
    fn forget_is_refused_for_a_joined_or_invited_room() {
        let mut state = State::default();
        assert!(
            state
                .command(Message::Forget, &room_with(Membership::Joined))
                .is_none()
        );
        assert!(
            state
                .command(Message::Forget, &room_with(Membership::Invited))
                .is_none()
        );
    }

    #[test]
    fn forget_answer_marks_the_room_forgotten() {
        let mut state = State::default();
        let Some(Command::Rooms(RoomsCmd::Forget { request, .. })) =
            state.command(Message::Forget, &room_with(Membership::Left))
        else {
            panic!("expected a forget command");
        };
        assert!(!state.forgotten());
        state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request }));
        assert!(state.forgotten());
        assert!(!state.declined());
    }

    #[test]
    fn preview_answer_for_the_request_in_flight_is_kept() {
        let mut state = State::default();
        let Command::Rooms(RoomsCmd::GetInvitePreview { request, room }) =
            state.request_preview(RoomId::from("!room:example.org"))
        else {
            panic!("expected a preview request");
        };
        let preview = InvitePreview {
            room,
            name: "Room".to_owned(),
            topic: None,
            avatar: None,
            alias: None,
            is_dm: false,
            member_count: None,
            inviter: Some(Inviter {
                id: UserId::from("@alice:example.org"),
                display_name: None,
                avatar: None,
            }),
        };
        state.on_event(&Event::Rooms(RoomsEvt::InvitePreview {
            request: RequestId::next(),
            preview: preview.clone(),
        }));
        assert!(
            state.preview.is_none(),
            "an answer to another request is ignored"
        );
        state.on_event(&Event::Rooms(RoomsEvt::InvitePreview { request, preview }));
        assert!(state.preview.is_some());
        assert!(state.preview_request.is_none());
    }
}
