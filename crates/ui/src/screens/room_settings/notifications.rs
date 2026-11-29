//! Room settings tab "Notifications" (6.11b): our notification mode for this room.
//!
//! Choosing a mode is optimistic: the radio moves at once, and the previous mode comes back
//! with an error line when the core answers with an error. [`RoomsEvt::ActionDone`] forgets
//! the change.

use std::collections::HashMap;
use std::sync::Arc;

use iced::widget::column;
use iced::{Color, Element};
use lattice_core::api::rooms::{NotifyMode, RoomsCmd, RoomsEvt};
use lattice_core::api::{Command, Event, RequestId, RoomId};

use crate::t;
use crate::theme::{self, Tokens};
use crate::widgets::radio::radio_group;

/// Tab state, for one room.
#[derive(Debug)]
pub struct State {
    /// The room.
    room: RoomId,
    /// Where the load stands.
    status: Status,
    /// The mode each change still waiting for the core replaces, by its request.
    undo: HashMap<RequestId, NotifyMode>,
    /// The last change failed.
    failed: bool,
}

/// The state of the load.
#[derive(Debug)]
enum Status {
    /// Not loaded yet.
    Idle,
    /// Waiting for the answer to `request`.
    Loading { request: RequestId },
    /// The mode in effect.
    Loaded(NotifyMode),
    /// The load failed.
    Failed,
}

/// Tab messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// The user picked a mode.
    Choose(NotifyMode),
}

impl State {
    /// A tab for `room`, nothing loaded yet.
    pub fn new(room: RoomId) -> Self {
        Self {
            room,
            status: Status::Idle,
            undo: HashMap::new(),
            failed: false,
        }
    }

    /// Queues the commands that load the tab.
    pub fn load(&mut self, out: &mut Vec<Command>) {
        let request = RequestId::next();
        self.status = Status::Loading { request };
        self.undo.clear();
        self.failed = false;
        out.push(Command::Rooms(RoomsCmd::GetRoomNotificationMode {
            request,
            room: self.room.clone(),
        }));
    }

    /// Applies a core event (answers to the tab's requests).
    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::Rooms(RoomsEvt::RoomNotificationMode { request, mode })
                if self.is_loading(*request) =>
            {
                self.status = Status::Loaded(*mode);
            }
            Event::Rooms(RoomsEvt::ActionDone { request }) => {
                self.undo.remove(request);
            }
            Event::Error {
                request: Some(request),
                ..
            } => self.on_error(*request),
            _ => {}
        }
    }

    /// Handles a message, queuing commands in `out`.
    pub fn update(&mut self, message: Message, out: &mut Vec<Command>) {
        match message {
            Message::Choose(mode) => self.choose(mode, out),
        }
    }

    /// Renders the tab.
    pub fn view(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        match &self.status {
            Status::Idle | Status::Loading { .. } => line(
                &tokens,
                tokens.colors.text_secondary,
                t!("w6-room-notif-loading"),
            ),
            Status::Failed => line(
                &tokens,
                tokens.colors.text_critical_primary,
                t!("w6-room-notif-load-failed"),
            ),
            Status::Loaded(mode) => loaded(*mode, self.failed, &tokens),
        }
    }

    /// Whether `request` is the pending load.
    fn is_loading(&self, request: RequestId) -> bool {
        matches!(self.status, Status::Loading { request: pending } if pending == request)
    }

    /// Sets the mode at once and queues the command, keeping the previous mode for an error.
    fn choose(&mut self, mode: NotifyMode, out: &mut Vec<Command>) {
        let Status::Loaded(current) = &mut self.status else {
            return;
        };
        if *current == mode {
            return;
        }
        let previous = std::mem::replace(current, mode);
        let request = RequestId::next();
        self.undo.insert(request, previous);
        self.failed = false;
        out.push(Command::Rooms(RoomsCmd::SetRoomNotificationMode {
            request,
            room: self.room.clone(),
            mode,
        }));
    }

    /// The answer to a request that failed: a load fails the tab, a change is reverted. When a
    /// newer change is still waiting, it now replaces our previous mode and the shown mode stays.
    fn on_error(&mut self, request: RequestId) {
        if self.is_loading(request) {
            self.status = Status::Failed;
            return;
        }
        let Some(previous) = self.undo.remove(&request) else {
            return;
        };
        let newer = self
            .undo
            .iter_mut()
            .filter(|(id, _)| id.0 > request.0)
            .min_by_key(|(id, _)| id.0);
        match newer {
            Some((_, next)) => *next = previous,
            None => {
                if let Status::Loaded(mode) = &mut self.status {
                    *mode = previous;
                }
            }
        }
        self.failed = true;
    }
}

/// One line of text in `color`, at the body size.
fn line<'a>(tokens: &Tokens, color: Color, content: String) -> Element<'a, Message> {
    crate::theme::fonts::text(content)
        .size(tokens.font.size_root)
        .color(color)
        .into()
}

/// The four modes as a radio group, and the error line when the last change failed.
fn loaded<'a>(mode: NotifyMode, failed: bool, tokens: &Arc<Tokens>) -> Element<'a, Message> {
    let default = t!("w6-room-notif-default");
    let all = t!("w6-room-notif-all");
    let mentions = t!("w6-room-notif-mentions");
    let off = t!("w6-room-notif-off");
    let options = [
        (NotifyMode::Default, default.as_str()),
        (NotifyMode::AllMessages, all.as_str()),
        (NotifyMode::MentionsOnly, mentions.as_str()),
        (NotifyMode::Mute, off.as_str()),
    ];
    let mut items: Vec<Element<'a, Message>> =
        vec![radio_group(&options, Some(mode), Message::Choose)];
    if failed {
        items.push(line(
            tokens,
            tokens.colors.text_critical_primary,
            t!("w6-room-notif-error"),
        ));
    }
    column(items).spacing(tokens.space.x2).into()
}

#[cfg(test)]
mod tests {
    use lattice_core::api::{Area, ErrorKind};

    use super::*;

    fn room() -> RoomId {
        RoomId::from("!room:lattice.test")
    }

    /// A tab whose load was answered with `mode`.
    fn loaded_state(mode: NotifyMode) -> State {
        let mut state = State::new(room());
        let mut out = Vec::new();
        state.load(&mut out);
        let request = match out.as_slice() {
            [Command::Rooms(RoomsCmd::GetRoomNotificationMode { request, .. })] => *request,
            other => panic!("expected one GetRoomNotificationMode, got {other:?}"),
        };
        state.on_event(&Event::Rooms(RoomsEvt::RoomNotificationMode {
            request,
            mode,
        }));
        state
    }

    /// The request of the single `SetRoomNotificationMode` in `out`, after checking its mode.
    fn sent_set(out: &[Command]) -> (RequestId, NotifyMode) {
        match out {
            [
                Command::Rooms(RoomsCmd::SetRoomNotificationMode {
                    request,
                    room: target,
                    mode,
                }),
            ] => {
                assert_eq!(target, &room());
                (*request, *mode)
            }
            other => panic!("expected one SetRoomNotificationMode, got {other:?}"),
        }
    }

    #[test]
    fn notif_load_queues_get() {
        let mut state = State::new(room());
        let mut out = Vec::new();
        state.load(&mut out);
        match out.as_slice() {
            [Command::Rooms(RoomsCmd::GetRoomNotificationMode { room: target, .. })] => {
                assert_eq!(target, &room());
            }
            other => panic!("expected one GetRoomNotificationMode, got {other:?}"),
        }
        assert!(matches!(state.status, Status::Loading { .. }));
    }

    #[test]
    fn notif_answer_for_other_request_ignored() {
        let mut state = State::new(room());
        let mut out = Vec::new();
        state.load(&mut out);
        state.on_event(&Event::Rooms(RoomsEvt::RoomNotificationMode {
            request: RequestId::next(),
            mode: NotifyMode::Mute,
        }));
        assert!(matches!(state.status, Status::Loading { .. }));
    }

    #[test]
    fn notif_load_error_fails_the_tab() {
        let mut state = State::new(room());
        let mut out = Vec::new();
        state.load(&mut out);
        let request = match out.as_slice() {
            [Command::Rooms(RoomsCmd::GetRoomNotificationMode { request, .. })] => *request,
            other => panic!("expected one GetRoomNotificationMode, got {other:?}"),
        };
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Network,
        });
        assert!(matches!(state.status, Status::Failed));
    }

    #[test]
    fn notif_choice_sends_set() {
        let mut state = loaded_state(NotifyMode::Default);
        let mut out = Vec::new();
        state.update(Message::Choose(NotifyMode::Mute), &mut out);
        let (_, mode) = sent_set(&out);
        assert_eq!(mode, NotifyMode::Mute);
        assert!(matches!(state.status, Status::Loaded(NotifyMode::Mute)));
    }

    #[test]
    fn notif_error_reverts() {
        let mut state = loaded_state(NotifyMode::Default);
        let mut out = Vec::new();
        state.update(Message::Choose(NotifyMode::Mute), &mut out);
        let (request, _) = sent_set(&out);
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Forbidden,
        });
        assert!(matches!(state.status, Status::Loaded(NotifyMode::Default)));
        assert!(state.failed);
    }

    #[test]
    fn notif_action_done_forgets_the_change() {
        let mut state = loaded_state(NotifyMode::Default);
        let mut out = Vec::new();
        state.update(Message::Choose(NotifyMode::AllMessages), &mut out);
        let (request, _) = sent_set(&out);
        state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request }));
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Forbidden,
        });
        assert!(matches!(
            state.status,
            Status::Loaded(NotifyMode::AllMessages)
        ));
        assert!(!state.failed);
    }

    #[test]
    fn notif_choice_before_load_sends_nothing() {
        let mut state = State::new(room());
        let mut out = Vec::new();
        state.update(Message::Choose(NotifyMode::Mute), &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn notif_two_changes_first_fails_keeps_second() {
        let mut state = loaded_state(NotifyMode::Default);
        let mut out = Vec::new();
        state.update(Message::Choose(NotifyMode::AllMessages), &mut out);
        let (first, _) = sent_set(&out);
        out.clear();
        state.update(Message::Choose(NotifyMode::Mute), &mut out);
        let (second, _) = sent_set(&out);

        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(first),
            kind: ErrorKind::Forbidden,
        });
        assert!(matches!(state.status, Status::Loaded(NotifyMode::Mute)));
        assert!(state.failed);

        // The second change failing now goes back to the mode before the first one.
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(second),
            kind: ErrorKind::Forbidden,
        });
        assert!(matches!(state.status, Status::Loaded(NotifyMode::Default)));
    }
}
