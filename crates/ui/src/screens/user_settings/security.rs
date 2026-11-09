//! User settings tab "Security & Privacy" (F4): the users the account ignores, with a button to
//! stop ignoring each of them.
//!
//! The list is read when the tab is entered. Each "Unignore" goes out with its request, kept in
//! `pending` until its answer: when the core confirms it, the row goes and the list is read again;
//! when it fails, the row says so. An answer the tab does not wait for is ignored.

use std::collections::{HashMap, HashSet};

use iced::widget::{column, row, text};
use iced::{Element, Length};
use lattice_core::api::rooms::{RoomsCmd, RoomsEvt};
use lattice_core::api::{Command, Event, RequestId, UserId};

use super::{heading, line};
use crate::t;
use crate::theme::{self, Tokens};
use crate::widgets::button;

/// Tab state.
#[derive(Debug, Default)]
pub struct State {
    /// Where the read of the list stands.
    status: Status,
    /// The read sent after an unignore, while it is in flight.
    reload: Option<RequestId>,
    /// The unignores the core has not answered yet, by request.
    pending: HashMap<RequestId, UserId>,
    /// The users whose last unignore failed.
    failed: HashSet<UserId>,
}

/// The state of the read of the list.
#[derive(Debug, Default)]
enum Status {
    /// Not read yet.
    #[default]
    Idle,
    /// Waiting for the answer to `request`.
    Loading { request: RequestId },
    /// The ignored users, sorted by user ID.
    Loaded(Vec<UserId>),
    /// The read failed, or the read after an unignore did.
    Failed,
}

/// Tab messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// Reads the list again (after a failed read).
    Retry,
    /// Stops ignoring a user.
    Unignore(UserId),
}

impl State {
    /// Queues the read of the list. The unignores in flight are kept: their answers still land
    /// after the reload, and a reopened tab still removes their rows.
    pub fn load(&mut self, outbox: &mut Vec<Command>) {
        let request = RequestId::next();
        self.status = Status::Loading { request };
        self.reload = None;
        self.failed.clear();
        outbox.push(Command::Rooms(RoomsCmd::GetIgnoredUsers { request }));
    }

    /// Applies a core event: the list, the answers to the unignores, and their errors.
    pub fn on_event(&mut self, event: &Event, outbox: &mut Vec<Command>) {
        match event {
            Event::Rooms(RoomsEvt::IgnoredUsers { request, users })
                if self.is_loading(*request) || self.reload == Some(*request) =>
            {
                // A read sent before the latest reread may answer after it: only the reread's
                // answer clears the reread.
                if self.reload == Some(*request) {
                    self.reload = None;
                }
                self.status = Status::Loaded(users.clone());
            }
            Event::Rooms(RoomsEvt::ActionDone { request }) => {
                let Some(user) = self.pending.remove(request) else {
                    return;
                };
                self.failed.remove(&user);
                if let Status::Loaded(users) = &mut self.status {
                    users.retain(|known| *known != user);
                }
                let reread = RequestId::next();
                self.reload = Some(reread);
                outbox.push(Command::Rooms(RoomsCmd::GetIgnoredUsers {
                    request: reread,
                }));
            }
            Event::Error {
                request: Some(request),
                ..
            } => self.on_error(*request),
            _ => {}
        }
    }

    /// Handles a message, queuing commands in `outbox`.
    pub fn update(&mut self, message: Message, outbox: &mut Vec<Command>) {
        match message {
            Message::Retry => self.load(outbox),
            Message::Unignore(user) => self.unignore(user, outbox),
        }
    }

    /// Renders the tab.
    pub fn view(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let mut items: Vec<Element<'_, Message>> = vec![
            heading(&tokens, t!("w11-security-title")),
            line(
                &tokens,
                tokens.colors.text_secondary,
                t!("w11-security-explain"),
            ),
        ];
        match &self.status {
            Status::Idle | Status::Loading { .. } => items.push(line(
                &tokens,
                tokens.colors.text_secondary,
                t!("w11-security-loading"),
            )),
            Status::Failed => {
                items.push(line(
                    &tokens,
                    tokens.colors.text_critical_primary,
                    t!("w11-security-load-failed"),
                ));
                items.push(
                    button::secondary(&t!("w11-security-retry"), Some(Message::Retry)).into(),
                );
            }
            Status::Loaded(users) if users.is_empty() => items.push(line(
                &tokens,
                tokens.colors.text_secondary,
                t!("w11-security-empty"),
            )),
            Status::Loaded(users) => {
                for user in users {
                    items.push(self.user_row(user, &tokens));
                }
            }
        }
        column(items)
            .spacing(tokens.space.x2)
            .width(Length::Fill)
            .into()
    }

    /// One ignored user: the ID, the button to stop ignoring, and the error when the last
    /// unignore failed. The button is disabled while the unignore is in flight.
    fn user_row<'a>(&'a self, user: &'a UserId, tokens: &Tokens) -> Element<'a, Message> {
        let waiting = self.pending.values().any(|pending| pending == user);
        let label = if waiting {
            t!("w11-security-unignoring")
        } else {
            t!("w11-security-unignore")
        };
        let action = button::secondary(&label, (!waiting).then(|| Message::Unignore(user.clone())));
        let mut line_items: Vec<Element<'_, Message>> = vec![
            row![
                text(user.as_str())
                    .size(tokens.font.size_root)
                    .color(tokens.colors.text_primary)
                    .width(Length::Fill),
                action,
            ]
            .spacing(tokens.space.x2)
            .into(),
        ];
        if self.failed.contains(user) {
            line_items.push(line(
                tokens,
                tokens.colors.text_critical_primary,
                t!("w11-security-unignore-failed"),
            ));
        }
        column(line_items).spacing(tokens.space.x1).into()
    }

    /// Whether `request` is the pending read of the list.
    fn is_loading(&self, request: RequestId) -> bool {
        matches!(self.status, Status::Loading { request: pending } if pending == request)
    }

    /// Sends the unignore of `user`, unless one is already in flight for it.
    fn unignore(&mut self, user: UserId, outbox: &mut Vec<Command>) {
        if !matches!(self.status, Status::Loaded(_)) {
            return;
        }
        if self.pending.values().any(|pending| *pending == user) {
            return;
        }
        let request = RequestId::next();
        self.failed.remove(&user);
        self.pending.insert(request, user.clone());
        outbox.push(Command::Rooms(RoomsCmd::UnignoreUser { request, user }));
    }

    /// The answer to a request that failed: the read fails the tab, and an unignore marks its
    /// row.
    fn on_error(&mut self, request: RequestId) {
        if self.is_loading(request) || self.reload == Some(request) {
            self.reload = None;
            self.status = Status::Failed;
            return;
        }
        if let Some(user) = self.pending.remove(&request) {
            self.failed.insert(user);
        }
    }
}

#[cfg(test)]
mod tests {
    use lattice_core::api::{Area, ErrorKind};

    use super::*;

    fn alice() -> UserId {
        UserId::from("@alice:lattice.test")
    }

    fn bob() -> UserId {
        UserId::from("@bob:lattice.test")
    }

    /// The request of the single command of `out`, which must be a read of the list.
    fn get_request(out: &[Command]) -> RequestId {
        match out {
            [Command::Rooms(RoomsCmd::GetIgnoredUsers { request })] => *request,
            other => panic!("expected GetIgnoredUsers, got {other:?}"),
        }
    }

    /// The request of the single command of `out`, which must be an unignore.
    fn unignore_request(out: &[Command]) -> RequestId {
        match out {
            [Command::Rooms(RoomsCmd::UnignoreUser { request, .. })] => *request,
            other => panic!("expected UnignoreUser, got {other:?}"),
        }
    }

    /// A tab whose list was read with `alice` and `bob` ignored.
    fn listed_state() -> State {
        let mut state = State::default();
        let mut out = Vec::new();
        state.load(&mut out);
        let request = get_request(&out);
        state.on_event(
            &Event::Rooms(RoomsEvt::IgnoredUsers {
                request,
                users: vec![alice(), bob()],
            }),
            &mut out,
        );
        state
    }

    fn rooms_error(request: RequestId) -> Event {
        Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Network,
        }
    }

    #[test]
    fn security_requests_list_on_load() {
        let mut state = State::default();
        let mut out = Vec::new();

        state.load(&mut out);

        let request = get_request(&out);
        assert!(matches!(state.status, Status::Loading { request: pending } if pending == request));
    }

    #[test]
    fn security_lists_users_when_loaded() {
        let state = listed_state();

        assert!(matches!(&state.status, Status::Loaded(users) if users == &[alice(), bob()]));
    }

    #[test]
    fn security_shows_empty_state_without_users() {
        let mut state = State::default();
        let mut out = Vec::new();
        state.load(&mut out);
        let request = get_request(&out);

        state.on_event(
            &Event::Rooms(RoomsEvt::IgnoredUsers {
                request,
                users: Vec::new(),
            }),
            &mut out,
        );

        assert!(matches!(&state.status, Status::Loaded(users) if users.is_empty()));
    }

    #[test]
    fn unignore_sends_command_unless_in_flight() {
        let mut state = listed_state();
        let mut out = Vec::new();

        state.update(Message::Unignore(alice()), &mut out);

        let request = unignore_request(&out);
        assert_eq!(state.pending.get(&request), Some(&alice()));
        out.clear();

        state.update(Message::Unignore(alice()), &mut out);
        assert!(out.is_empty(), "a second unignore waits for the first");
    }

    #[test]
    fn unignore_removes_row_when_done() {
        let mut state = listed_state();
        let mut out = Vec::new();
        state.update(Message::Unignore(alice()), &mut out);
        let request = unignore_request(&out);
        out.clear();

        state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request }), &mut out);

        assert!(matches!(&state.status, Status::Loaded(users) if users == &[bob()]));
        let reread = get_request(&out);
        assert_eq!(state.reload, Some(reread));
        assert!(state.pending.is_empty());
    }

    #[test]
    fn unignore_marks_row_when_refused() {
        let mut state = listed_state();
        let mut out = Vec::new();
        state.update(Message::Unignore(alice()), &mut out);
        let request = unignore_request(&out);
        out.clear();

        state.on_event(&rooms_error(request), &mut out);

        assert!(state.failed.contains(&alice()));
        assert!(matches!(&state.status, Status::Loaded(users) if users.len() == 2));
        assert!(out.is_empty());
    }

    #[test]
    fn load_retries_when_failed() {
        let mut state = State::default();
        let mut out = Vec::new();
        state.load(&mut out);
        let request = get_request(&out);
        out.clear();

        state.on_event(&rooms_error(request), &mut out);
        assert!(matches!(state.status, Status::Failed));
        assert!(out.is_empty());

        state.update(Message::Retry, &mut out);

        let retry = get_request(&out);
        assert!(matches!(state.status, Status::Loading { request: pending } if pending == retry));
    }

    #[test]
    fn unignore_survives_reload_until_done() {
        let mut state = listed_state();
        let mut out = Vec::new();
        state.update(Message::Unignore(alice()), &mut out);
        let unignore = unignore_request(&out);
        out.clear();
        state.load(&mut out);
        let load = get_request(&out);
        out.clear();

        assert!(state.pending.contains_key(&unignore));
        state.on_event(
            &Event::Rooms(RoomsEvt::ActionDone { request: unignore }),
            &mut out,
        );

        assert!(state.pending.is_empty());
        let reread = get_request(&out);
        assert_eq!(state.reload, Some(reread));
        assert!(matches!(state.status, Status::Loading { request } if request == load));
    }

    #[test]
    fn security_ignores_foreign_answers() {
        let mut state = listed_state();
        let mut out = Vec::new();

        state.on_event(
            &Event::Rooms(RoomsEvt::IgnoredUsers {
                request: RequestId::next(),
                users: Vec::new(),
            }),
            &mut out,
        );
        state.on_event(&rooms_error(RequestId::next()), &mut out);
        state.on_event(
            &Event::Rooms(RoomsEvt::ActionDone {
                request: RequestId::next(),
            }),
            &mut out,
        );

        assert!(out.is_empty());
        assert!(matches!(&state.status, Status::Loaded(users) if users.len() == 2));
        assert!(state.failed.is_empty());
    }
}
