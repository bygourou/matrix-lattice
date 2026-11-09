//! Right panel: room info (6.7). The summary of the open room, its people list and the info of one
//! member, the pinned messages, the extensions (placeholder) and the link to the room settings.
//! The app gives it the open room ([`State::set_room`]) and the diffs of the room's member list
//! ([`State::on_members`]); the composer's autocomplete reads the same list through
//! [`State::members`]. Commands to the core go out through [`State::take_outbox`], requests to
//! the app through [`State::take_intents`].

mod member;
mod people;
mod pinned;
mod summary;

use std::collections::HashSet;

use iced::widget::{column, container, text};
use iced::{Element, Length, Task};
use lattice_core::api::rooms::{Member, MemberState, RoomSummary, RoomsCmd, RoomsEvt};
use lattice_core::api::{Command, Event, EventId, ListDiff, RequestId, RoomId, UserId};

use crate::t;
use crate::theme::{self, fonts};
use crate::widgets::button;
use crate::widgets::icon::{self, Icon};

/// Power level from which a member is a moderator.
const MODERATOR_POWER: i64 = 50;

/// Power level from which a member is an admin.
const ADMIN_POWER: i64 = 100;

/// Side of the chevrons and of the icons, in logical pixels.
const ICON_SIZE: f32 = 16.0;

/// Screen state.
#[derive(Debug, Default)]
pub struct State {
    /// The open room's id; `None` while no room is open.
    room_id: Option<RoomId>,
    /// The open room's summary, when the app has it.
    summary: Option<RoomSummary>,
    /// The members of the open room, in the core's order.
    members: Vec<Member>,
    /// Whether the member list got its first diff for the open room.
    members_loaded: bool,
    /// The page shown.
    page: Page,
    /// The text of the people filter.
    filter: String,
    /// The user we are. Until the app tells us, kick and ban stay hidden.
    own_user: Option<UserId>,
    /// Requests the panel sent and that are not answered yet. An error for one of them is shown.
    pending: HashSet<RequestId>,
    /// The last member action or unpin failed.
    failed: bool,
    /// The pinned messages of the open room, and the unpins in flight.
    pinned: pinned::Pinned,
    /// The kick or ban waiting for its confirmation.
    confirm: Option<Confirm>,
    /// The reason typed in the confirmation.
    reason: String,
    /// Commands to send to the core, taken by the app after each update.
    outbox: Vec<Command>,
    /// Requests to the app, taken by the app after each update.
    intents: Vec<Intent>,
}

/// The page of the panel.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Page {
    /// The room summary, the first page.
    #[default]
    Summary,
    /// The people list.
    People,
    /// The info of one member.
    Member(UserId),
    /// The pinned messages of the room.
    Pinned,
    /// The extensions (placeholder).
    Extensions,
}

/// A kick or a ban waiting for its confirmation, with the member it is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Confirm {
    /// Removes the member from the room.
    Kick(UserId),
    /// Bans the member from the room.
    Ban(UserId),
}

impl Confirm {
    /// The member the action is about.
    fn user(&self) -> &UserId {
        match self {
            Confirm::Kick(user) | Confirm::Ban(user) => user,
        }
    }
}

/// Screen messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// Opens the people list.
    OpenPeople,
    /// Opens the info of a member of the people list.
    OpenMember(UserId),
    /// Opens the pinned messages of the room.
    OpenPinned,
    /// Opens the extensions placeholder.
    OpenExtensions,
    /// Opens the room settings.
    OpenSettings,
    /// Goes back one page (member, people, pinned, extensions, summary).
    Back,
    /// The people filter changed.
    Filter(String),
    /// Invites a user to the open room.
    Invite,
    /// Opens a DM with a member.
    StartDm(UserId),
    /// Starts verifying a member.
    Verify(UserId),
    /// Asks to remove a member from the room; the reason and a confirmation come next.
    AskKick(UserId),
    /// Asks to ban a member from the room; the reason and a confirmation come next.
    AskBan(UserId),
    /// The reason of the kick or ban changed.
    Reason(String),
    /// Confirms the kick or ban asked for.
    ConfirmAction,
    /// Cancels the kick or ban asked for.
    CancelAction,
    /// Sets the power level of a member.
    SetPower(UserId, i64),
    /// Removes a pinned message.
    Unpin(EventId),
}

/// What the panel asks the app to do.
#[derive(Debug, Clone)]
pub enum Intent {
    /// Open the invite dialog for the room (6.10a).
    Invite(RoomId),
    /// Start verifying the user (6.6).
    Verify(UserId),
    /// Open the settings of the room.
    OpenSettings(RoomId),
}

impl State {
    /// Sets the open room and its summary, when the app has it. A new room id clears the member
    /// list, the filter, the pinned messages and the pending requests, and goes back to the
    /// summary. The same id keeps them, and takes the summary as it comes.
    pub fn set_room(&mut self, room: Option<RoomId>, summary: Option<RoomSummary>) {
        if self.room_id != room {
            self.members.clear();
            self.members_loaded = false;
            self.page = Page::Summary;
            self.filter.clear();
            self.pending.clear();
            self.failed = false;
            self.pinned.clear();
            self.cancel_confirm();
        }
        self.room_id = room;
        self.summary = summary;
    }

    /// The open room's id.
    pub fn room(&self) -> Option<&RoomId> {
        self.room_id.as_ref()
    }

    /// The open room's summary, when the app has it.
    pub fn summary(&self) -> Option<&RoomSummary> {
        self.summary.as_ref()
    }

    /// Sets the user we are, to know our power level: kick and ban need it. `None` hides them.
    pub fn set_own_user(&mut self, user: Option<UserId>) {
        self.own_user = user;
    }

    /// Applies a diff of the open room's member list. A diff that does not apply resets the
    /// list to empty (the core sends a `Reset` next).
    pub fn on_members(&mut self, diff: ListDiff<Member>) {
        if let Err(error) = diff.apply(&mut self.members) {
            tracing::warn!(%error, "member list diff did not apply");
            self.members.clear();
        }
        self.members_loaded = true;
        self.leave_departed_member();
    }

    /// The members of the open room, in the core's order.
    pub fn members(&self) -> &[Member] {
        &self.members
    }

    /// Applies a core event: the pinned list, and the answers of the member and unpin actions. An
    /// error of one of them is shown on its page.
    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::Rooms(RoomsEvt::ActionDone { request } | RoomsEvt::DmReady { request, .. }) => {
                self.pending.remove(request);
                self.pinned.unpin_done(*request);
            }
            Event::Rooms(RoomsEvt::PinnedEvents { request, events }) => {
                self.pinned.answer(*request, events.clone());
            }
            Event::Error {
                request: Some(request),
                ..
            } => {
                if self.pinned.fail(*request) {
                    return;
                }
                self.pinned.unpin_failed(*request);
                let ours = self.pending.remove(request);
                self.failed |= ours;
            }
            _ => {}
        }
    }

    /// The pinned messages of the open room, for the page and the tests.
    pub fn pinned(&self) -> &pinned::Pinned {
        &self.pinned
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::OpenPeople => self.set_page(Page::People),
            Message::OpenMember(user) => {
                if self.is_listed(&user) {
                    self.failed = false;
                    self.set_page(Page::Member(user));
                }
            }
            Message::OpenPinned => self.open_pinned(),
            Message::OpenExtensions => self.set_page(Page::Extensions),
            Message::OpenSettings => {
                self.cancel_confirm();
                if let Some(room) = self.room_id.clone() {
                    self.intents.push(Intent::OpenSettings(room));
                }
            }
            Message::Back => {
                if self.page == Page::Pinned {
                    self.pinned.clear();
                }
                let page = match self.page {
                    Page::Member(_) => Page::People,
                    Page::People | Page::Summary | Page::Pinned | Page::Extensions => Page::Summary,
                };
                self.failed = false;
                self.set_page(page);
            }
            Message::Filter(filter) => self.filter = filter,
            Message::Invite => {
                if let Some(room) = self.room_id.clone() {
                    self.intents.push(Intent::Invite(room));
                }
            }
            Message::StartDm(user) => {
                let request = self.track();
                self.outbox
                    .push(Command::Rooms(RoomsCmd::CreateDm { request, user }));
            }
            Message::Verify(user) => self.intents.push(Intent::Verify(user)),
            Message::AskKick(user) => self.ask(user, Confirm::Kick),
            Message::AskBan(user) => self.ask(user, Confirm::Ban),
            Message::Reason(reason) => self.reason = reason,
            Message::ConfirmAction => {
                let reason =
                    Some(self.reason.trim().to_owned()).filter(|reason| !reason.is_empty());
                match self.confirm.take() {
                    Some(Confirm::Kick(user)) => {
                        self.moderate(user, |request, room, user| RoomsCmd::KickUser {
                            request,
                            room,
                            user,
                            reason,
                        });
                    }
                    Some(Confirm::Ban(user)) => {
                        self.moderate(user, |request, room, user| RoomsCmd::BanUser {
                            request,
                            room,
                            user,
                            reason,
                        });
                    }
                    None => {}
                }
                self.reason.clear();
            }
            Message::CancelAction => self.cancel_confirm(),
            Message::SetPower(user, level) => self.set_power(user, level),
            Message::Unpin(event) => self.unpin(event),
        }
        Task::none()
    }

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Takes what the panel asks the app to do.
    pub fn take_intents(&mut self) -> Vec<Intent> {
        std::mem::take(&mut self.intents)
    }

    /// Renders the screen.
    pub fn view(&self) -> Element<'_, Message> {
        let Some(room) = self.room_id.as_ref() else {
            let tokens = theme::active();
            return container(text(t!("w6-room-no-room")).color(tokens.colors.text_secondary))
                .padding(tokens.space.x4)
                .into();
        };
        match &self.page {
            Page::Summary => {
                // The count waits for the first diff: before it, the list is empty, not zero.
                let joined = self.members_loaded.then(|| self.joined_count());
                summary::view(room, self.summary.as_ref(), joined)
            }
            Page::People => people::view(self.people(), self.filter.as_str()),
            Page::Pinned => pinned::view(&self.pinned, &self.members, self.failed),
            Page::Extensions => extensions_view(),
            Page::Member(user) => match self.members.iter().find(|m| &m.id == user) {
                Some(member) => {
                    let is_self = self.own_user.as_ref() == Some(&member.id);
                    let actions = member::Actions {
                        is_self,
                        can_moderate: self.can_moderate(member),
                        own_power: self.power_editor(member),
                        confirm: self.confirm.as_ref().filter(|c| c.user() == &member.id),
                        reason: self.reason.as_str(),
                        failed: self.failed,
                    };
                    member::view(member, actions)
                }
                None => people::view(self.people(), self.filter.as_str()),
            },
        }
    }

    /// Opens the pinned messages and queues the list of the room. A new open replaces the request
    /// of the previous one.
    fn open_pinned(&mut self) {
        let Some(room) = self.room_id.clone() else {
            return;
        };
        let request = RequestId::next();
        self.pinned.open(request);
        self.failed = false;
        self.set_page(Page::Pinned);
        self.outbox
            .push(Command::Rooms(RoomsCmd::GetPinnedEvents { request, room }));
    }

    /// Removes the row of a pinned message at once, and sends the unpin.
    fn unpin(&mut self, event: EventId) {
        let Some(room) = self.room_id.clone() else {
            return;
        };
        let request = RequestId::next();
        if !self.pinned.unpin(request, &event) {
            return;
        }
        self.track_as(request);
        self.outbox.push(Command::Rooms(RoomsCmd::UnpinEvent {
            request,
            room,
            event,
        }));
    }

    /// Asks for the confirmation of a kick or a ban of `user`, when the own power allows it. The
    /// reason starts empty.
    fn ask(&mut self, user: UserId, confirm: fn(UserId) -> Confirm) {
        let allowed = self
            .members
            .iter()
            .find(|member| member.id == user)
            .is_some_and(|target| self.can_moderate(target));
        if allowed {
            self.confirm = Some(confirm(user));
            self.reason.clear();
        }
    }

    /// Shows `page`. The kick or ban waiting for its confirmation belongs to the page it was asked
    /// on, so it is dropped.
    fn set_page(&mut self, page: Page) {
        self.cancel_confirm();
        self.page = page;
    }

    /// Drops the kick or ban waiting for its confirmation, and its reason.
    fn cancel_confirm(&mut self) {
        self.confirm = None;
        self.reason.clear();
    }

    /// Sends a kick or a ban of `user`, when the own power allows it.
    fn moderate(
        &mut self,
        user: UserId,
        command: impl FnOnce(RequestId, RoomId, UserId) -> RoomsCmd,
    ) {
        let Some(target) = self.members.iter().find(|m| m.id == user) else {
            return;
        };
        if !self.can_moderate(target) {
            return;
        }
        let Some(room) = self.room_id.clone() else {
            return;
        };
        let request = self.track();
        self.outbox
            .push(Command::Rooms(command(request, room, user)));
    }

    /// Sets the power level of `user` to `level`, when we may change it, the level is at most
    /// ours, and it differs from the current one.
    fn set_power(&mut self, user: UserId, level: i64) {
        let Some(target) = self.members.iter().find(|m| m.id == user) else {
            return;
        };
        let Some(own) = self.power_editor(target) else {
            return;
        };
        if level > own || target.power_level == level {
            return;
        }
        let Some(room) = self.room_id.clone() else {
            return;
        };
        let request = self.track();
        self.outbox
            .push(Command::Rooms(RoomsCmd::SetUserPowerLevel {
                request,
                room,
                user,
                level,
            }));
    }

    /// A fresh request, remembered so that its error is shown. Starting a request clears the
    /// previous error.
    fn track(&mut self) -> RequestId {
        let request = RequestId::next();
        self.track_as(request);
        request
    }

    /// Remembers `request` so that its error is shown, and clears the previous error.
    fn track_as(&mut self, request: RequestId) {
        self.pending.insert(request);
        self.failed = false;
    }

    /// Whether `user` is in the people list (joined or invited).
    fn is_listed(&self, user: &UserId) -> bool {
        self.members
            .iter()
            .any(|member| &member.id == user && listed(member.state))
    }

    /// Goes back to the people list when the member on the member page has left the list (left,
    /// banned, or removed from the room).
    fn leave_departed_member(&mut self) {
        let departed = match &self.page {
            Page::Member(user) => !self.is_listed(user),
            Page::Summary | Page::People | Page::Pinned | Page::Extensions => false,
        };
        if departed {
            self.page = Page::People;
            self.cancel_confirm();
        }
    }

    /// Whether the own user may kick or ban `target`: the target is still in the room (joined or
    /// invited), we are a moderator, our power is above theirs, and it is not us.
    fn can_moderate(&self, target: &Member) -> bool {
        let Some(own) = self.own_user.as_ref() else {
            return false;
        };
        if own == &target.id || !listed(target.state) {
            return false;
        }
        self.members
            .iter()
            .find(|member| &member.id == own)
            .is_some_and(|me| {
                me.power_level >= MODERATOR_POWER && me.power_level > target.power_level
            })
    }

    /// Our power level, when we may change the power level of `target`: it is not us, and our
    /// level is above theirs. `None` otherwise.
    fn power_editor(&self, target: &Member) -> Option<i64> {
        let own = self.own_user.as_ref()?;
        if own == &target.id {
            return None;
        }
        let me = self.members.iter().find(|member| &member.id == own)?;
        (me.power_level > target.power_level).then_some(me.power_level)
    }

    /// The number of joined members.
    fn joined_count(&self) -> usize {
        self.members
            .iter()
            .filter(|member| member.state == MemberState::Joined)
            .count()
    }

    /// The rows of the people list: the joined members, then the invited ones, the ones
    /// matching the filter only. The filter is lowercased once here, not per row.
    fn people(&self) -> Vec<&Member> {
        let needle = self.filter.to_lowercase();
        let mut rows: Vec<&Member> = self
            .members
            .iter()
            .filter(|member| member.state == MemberState::Joined && matches_filter(member, &needle))
            .collect();
        rows.extend(self.members.iter().filter(|member| {
            member.state == MemberState::Invited && matches_filter(member, &needle)
        }));
        rows
    }
}

/// Whether a member is in the people list.
fn listed(state: MemberState) -> bool {
    matches!(state, MemberState::Joined | MemberState::Invited)
}

/// Whether the member's display name or user ID contains `needle`, ignoring the case. `needle`
/// is already lowercase; an empty one matches everyone.
fn matches_filter(member: &Member, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    member.id.as_str().to_lowercase().contains(needle)
        || display_name(member).to_lowercase().contains(needle)
}

/// The name shown for a member: the display name, or the user ID when it has none.
fn display_name(member: &Member) -> &str {
    member
        .display_name
        .as_deref()
        .filter(|name| !name.is_empty())
        .unwrap_or(member.id.as_str())
}

/// The power label of a level: "Admin" from 100, "Moderator" from 50, none below.
fn power_label(level: i64) -> Option<String> {
    if level >= ADMIN_POWER {
        Some(t!("w6-panel-power-admin"))
    } else if level >= MODERATOR_POWER {
        Some(t!("w6-panel-power-moderator"))
    } else {
        None
    }
}

/// The extensions page: a placeholder until the extensions exist.
fn extensions_view<'a>() -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let title = text(t!("w6-panel-extensions"))
        .size(tokens.font.size_heading_sm)
        .font(fonts::weight(tokens.font.weight_semibold))
        .color(colors.text_primary);
    let page = column![
        back_button(),
        title,
        text(t!("w6-panel-extensions-placeholder"))
            .size(tokens.font.size_body_md)
            .color(colors.text_secondary),
    ]
    .spacing(tokens.space.x4)
    .width(Length::Fill);
    container(page)
        .padding(tokens.space.x4)
        .width(Length::Fill)
        .into()
}

/// The button back to the page before: a chevron and the word.
fn back_button<'a>() -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let content = iced::widget::row![
        icon::icon::<Message>(Icon::ChevronLeft, ICON_SIZE, colors.icon_primary),
        text(t!("w6-panel-back"))
            .size(tokens.font.size_body_md)
            .color(colors.text_primary),
    ]
    .spacing(tokens.space.x1)
    .align_y(iced::alignment::Vertical::Center);
    button::content(content, Some(Message::Back)).into()
}

#[cfg(test)]
mod tests {
    use lattice_core::api::rooms::{Membership, PinnedEvent};
    use lattice_core::api::{Area, ErrorKind};

    use super::*;

    fn room(id: &str) -> RoomSummary {
        RoomSummary {
            id: RoomId::from(id),
            name: "Design review".to_owned(),
            avatar: None,
            last_message: None,
            timestamp_ms: None,
            unread_count: 0,
            highlight_count: 0,
            marked_unread: false,
            is_dm: false,
            is_encrypted: true,
            is_favourite: false,
            is_low_priority: false,
            is_space: false,
            membership: Membership::Joined,
            topic: None,
        }
    }

    fn member(id: &str, name: Option<&str>, power_level: i64, state: MemberState) -> Member {
        Member {
            id: UserId::from(id),
            display_name: name.map(str::to_owned),
            avatar: None,
            power_level,
            state,
        }
    }

    /// Alice (admin), Bob (moderator), Carol (no name), and Dave (invited).
    fn sample() -> Vec<Member> {
        vec![
            member(
                "@alice:lattice.test",
                Some("Alice"),
                100,
                MemberState::Joined,
            ),
            member("@bob:lattice.test", Some("Bob"), 50, MemberState::Joined),
            member("@carol:lattice.test", None, 0, MemberState::Joined),
            member("@dave:lattice.test", Some("Dave"), 0, MemberState::Invited),
        ]
    }

    /// A panel with room `!a:lattice.test` and `members`.
    fn panel(members: Vec<Member>) -> State {
        let mut state = State::default();
        state.set_room(
            Some(RoomId::from("!a:lattice.test")),
            Some(room("!a:lattice.test")),
        );
        state.on_members(ListDiff::Reset(members));
        state
    }

    fn ids(rows: Vec<&Member>) -> Vec<&str> {
        rows.iter().map(|member| member.id.as_str()).collect()
    }

    fn pinned_event(event: &str, sender: &str, body: Option<&str>) -> PinnedEvent {
        PinnedEvent {
            event: EventId::from(event),
            sender: UserId::from(sender),
            body: body.map(str::to_owned),
            timestamp_ms: Some(1_700_000_000_000),
        }
    }

    /// The request of the `GetPinnedEvents` in the outbox.
    fn pinned_request(state: &mut State) -> RequestId {
        match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::GetPinnedEvents { request, .. })] => *request,
            other => panic!("expected one GetPinnedEvents, got {other:?}"),
        }
    }

    /// A panel on the pinned page, with two pinned events answered.
    fn pinned_panel() -> State {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenPinned);
        let request = pinned_request(&mut state);
        state.on_event(&Event::Rooms(RoomsEvt::PinnedEvents {
            request,
            events: vec![
                pinned_event("$one", "@bob:lattice.test", Some("First")),
                pinned_event("$two", "@carol:lattice.test", None),
            ],
        }));
        state
    }

    #[test]
    fn set_room_other_room_resets_page_and_members() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenPeople);
        let _ = state.update(Message::Filter("bo".to_owned()));
        let _ = state.update(Message::OpenMember(UserId::from("@bob:lattice.test")));
        assert_eq!(state.page, Page::Member(UserId::from("@bob:lattice.test")));

        state.set_room(
            Some(RoomId::from("!b:lattice.test")),
            Some(room("!b:lattice.test")),
        );

        assert_eq!(state.page, Page::Summary);
        assert!(state.filter.is_empty());
        assert!(state.members().is_empty());
    }

    #[test]
    fn set_room_same_id_keeps_page_and_filter_and_updates_summary() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenPeople);
        let _ = state.update(Message::Filter("bo".to_owned()));

        let mut renamed = room("!a:lattice.test");
        renamed.name = "Renamed".to_owned();
        state.set_room(Some(RoomId::from("!a:lattice.test")), Some(renamed));

        assert_eq!(state.page, Page::People);
        assert_eq!(state.filter, "bo");
        assert_eq!(state.members().len(), 4);
        assert_eq!(
            state.summary().map(|summary| summary.name.as_str()),
            Some("Renamed")
        );
    }

    #[test]
    fn set_room_without_summary_keeps_members_and_the_id() {
        let mut state = panel(sample());

        state.set_room(Some(RoomId::from("!a:lattice.test")), None);

        assert_eq!(state.members().len(), 4);
        assert!(state.summary().is_none());
        assert_eq!(state.room(), Some(&RoomId::from("!a:lattice.test")));
    }

    #[test]
    fn error_of_a_tracked_request_is_shown() {
        let mut state = panel(sample());
        state.set_own_user(Some(UserId::from("@bob:lattice.test")));
        let _ = state.update(Message::AskKick(UserId::from("@carol:lattice.test")));
        let _ = state.update(Message::ConfirmAction);
        let request = match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::KickUser { request, .. })] => *request,
            other => panic!("expected one KickUser, got {other:?}"),
        };

        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Network,
        });

        assert!(state.failed);
    }

    #[test]
    fn error_of_an_untracked_request_is_not_shown() {
        let mut state = panel(sample());
        state.set_own_user(Some(UserId::from("@bob:lattice.test")));
        let _ = state.update(Message::AskKick(UserId::from("@carol:lattice.test")));
        let _ = state.update(Message::ConfirmAction);
        let _ = state.take_outbox();

        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(RequestId::next()),
            kind: ErrorKind::Network,
        });
        assert!(!state.failed);

        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: None,
            kind: ErrorKind::Network,
        });
        assert!(!state.failed);
    }

    #[test]
    fn moderate_refuses_a_member_who_left() {
        let mut members = sample();
        members.push(member(
            "@dan:lattice.test",
            Some("Dan"),
            0,
            MemberState::Left,
        ));
        let mut state = panel(members);
        state.set_own_user(Some(UserId::from("@bob:lattice.test")));
        let dan = UserId::from("@dan:lattice.test");

        let _ = state.update(Message::AskKick(dan.clone()));
        let _ = state.update(Message::AskBan(dan));
        let _ = state.update(Message::ConfirmAction);

        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn filter_matches_name_and_id() {
        let mut state = panel(sample());

        let _ = state.update(Message::Filter("ALI".to_owned()));
        assert_eq!(ids(state.people()), ["@alice:lattice.test"]);

        let _ = state.update(Message::Filter("bob:latt".to_owned()));
        assert_eq!(ids(state.people()), ["@bob:lattice.test"]);

        // A member without a display name matches on the user ID.
        let _ = state.update(Message::Filter("CAROL".to_owned()));
        assert_eq!(ids(state.people()), ["@carol:lattice.test"]);

        let _ = state.update(Message::Filter(String::new()));
        assert_eq!(state.people().len(), 4);
    }

    #[test]
    fn people_hides_banned_and_left() {
        let state_members = vec![
            member("@zed:lattice.test", Some("Zed"), 0, MemberState::Invited),
            member("@bob:lattice.test", Some("Bob"), 50, MemberState::Joined),
            member("@carol:lattice.test", Some("Carol"), 0, MemberState::Banned),
            member("@dan:lattice.test", Some("Dan"), 0, MemberState::Left),
            member("@erin:lattice.test", Some("Erin"), 0, MemberState::Knocking),
            member(
                "@alice:lattice.test",
                Some("Alice"),
                100,
                MemberState::Joined,
            ),
        ];
        let state = panel(state_members);

        // Joined first, then invited; banned, left and knocking members are not listed.
        assert_eq!(
            ids(state.people()),
            [
                "@bob:lattice.test",
                "@alice:lattice.test",
                "@zed:lattice.test"
            ]
        );
    }

    #[test]
    fn start_dm_pushes_create_dm() {
        let mut state = panel(sample());
        let bob = UserId::from("@bob:lattice.test");

        let _ = state.update(Message::StartDm(bob.clone()));

        match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::CreateDm { user, .. })] => assert_eq!(user, &bob),
            other => panic!("expected one CreateDm, got {other:?}"),
        }
    }

    #[test]
    fn may_moderate_false_without_power() {
        let mut state = panel(sample());
        let bob = sample()[1].clone();

        // Carol has power 0: no kick or ban, and nothing is sent.
        state.set_own_user(Some(UserId::from("@carol:lattice.test")));
        assert!(!state.can_moderate(&bob));
        let _ = state.update(Message::AskKick(bob.id.clone()));
        let _ = state.update(Message::AskBan(bob.id.clone()));
        let _ = state.update(Message::ConfirmAction);
        assert!(state.take_outbox().is_empty());
        assert!(state.confirm.is_none());

        // Until the app tells us who we are, nothing is allowed either.
        state.set_own_user(None);
        assert!(!state.can_moderate(&sample()[2]));
    }

    #[test]
    fn may_moderate_true_with_higher_power() {
        let mut state = panel(sample());
        let alice = sample()[0].clone();
        let bob = sample()[1].clone();
        let carol = sample()[2].clone();
        state.set_own_user(Some(bob.id.clone()));

        // Bob (50) may act on Carol (0), not on Alice (100), nor on himself.
        assert!(state.can_moderate(&carol));
        assert!(!state.can_moderate(&alice));
        assert!(!state.can_moderate(&bob));

        let _ = state.update(Message::AskKick(carol.id.clone()));
        assert!(state.take_outbox().is_empty());
        let _ = state.update(Message::ConfirmAction);
        match state.take_outbox().as_slice() {
            [
                Command::Rooms(RoomsCmd::KickUser {
                    room, user, reason, ..
                }),
            ] => {
                assert_eq!(room, &RoomId::from("!a:lattice.test"));
                assert_eq!(user, &carol.id);
                assert!(reason.is_none());
            }
            other => panic!("expected one KickUser, got {other:?}"),
        }

        let _ = state.update(Message::AskBan(carol.id.clone()));
        let _ = state.update(Message::ConfirmAction);
        match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::BanUser { user, .. })] => assert_eq!(user, &carol.id),
            other => panic!("expected one BanUser, got {other:?}"),
        }
    }

    #[test]
    fn kick_asks_confirm_before_sending() {
        let mut state = panel(sample());
        state.set_own_user(Some(UserId::from("@bob:lattice.test")));
        let carol = UserId::from("@carol:lattice.test");

        let _ = state.update(Message::AskKick(carol.clone()));

        assert!(state.take_outbox().is_empty());
        assert_eq!(state.confirm, Some(Confirm::Kick(carol)));
    }

    #[test]
    fn kick_confirm_sends_trimmed_reason() {
        let mut state = panel(sample());
        state.set_own_user(Some(UserId::from("@bob:lattice.test")));
        let carol = UserId::from("@carol:lattice.test");

        let _ = state.update(Message::AskKick(carol.clone()));
        let _ = state.update(Message::Reason("  spam  ".to_owned()));
        let _ = state.update(Message::ConfirmAction);

        match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::KickUser { user, reason, .. })] => {
                assert_eq!(user, &carol);
                assert_eq!(reason.as_deref(), Some("spam"));
            }
            other => panic!("expected one KickUser, got {other:?}"),
        }
        assert!(state.confirm.is_none());
    }

    #[test]
    fn ban_confirm_empty_reason_is_none() {
        let mut state = panel(sample());
        state.set_own_user(Some(UserId::from("@bob:lattice.test")));
        let carol = UserId::from("@carol:lattice.test");

        let _ = state.update(Message::AskBan(carol.clone()));
        let _ = state.update(Message::Reason("   ".to_owned()));
        let _ = state.update(Message::ConfirmAction);

        match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::BanUser { user, reason, .. })] => {
                assert_eq!(user, &carol);
                assert!(reason.is_none());
            }
            other => panic!("expected one BanUser, got {other:?}"),
        }
    }

    #[test]
    fn back_cancels_confirm() {
        let mut state = panel(sample());
        state.set_own_user(Some(UserId::from("@bob:lattice.test")));
        let carol = UserId::from("@carol:lattice.test");
        let _ = state.update(Message::OpenPeople);
        let _ = state.update(Message::OpenMember(carol.clone()));
        let _ = state.update(Message::AskKick(carol));
        let _ = state.update(Message::Reason("spam".to_owned()));

        let _ = state.update(Message::Back);
        let _ = state.update(Message::ConfirmAction);

        assert_eq!(state.page, Page::People);
        assert!(state.confirm.is_none());
        assert!(state.reason.is_empty());
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn power_change_sends_set_user_power_level() {
        let mut state = panel(sample());
        state.set_own_user(Some(UserId::from("@alice:lattice.test")));
        let carol = UserId::from("@carol:lattice.test");
        let _ = state.update(Message::OpenPeople);
        let _ = state.update(Message::OpenMember(carol.clone()));

        let _ = state.update(Message::SetPower(carol.clone(), 50));

        match state.take_outbox().as_slice() {
            [
                Command::Rooms(RoomsCmd::SetUserPowerLevel {
                    room, user, level, ..
                }),
            ] => {
                assert_eq!(room, &RoomId::from("!a:lattice.test"));
                assert_eq!(user, &carol);
                assert_eq!(*level, 50);
            }
            other => panic!("expected one SetUserPowerLevel, got {other:?}"),
        }
    }

    #[test]
    fn power_editor_only_for_members_below_us() {
        let mut members = sample();
        members[2].power_level = 50;
        let mut state = panel(members.clone());
        state.set_own_user(Some(UserId::from("@bob:lattice.test")));
        let carol = members[2].clone();

        // Carol is at our level: no dropdown.
        assert!(state.power_editor(&carol).is_none());
        // We are not editing ourselves either.
        assert!(state.power_editor(&members[1]).is_none());

        // Below us: the dropdown is there, with our level as the ceiling.
        let mut low = carol.clone();
        low.power_level = 0;
        assert_eq!(state.power_editor(&low), Some(50));
    }

    #[test]
    fn room_change_clears_pinned() {
        let mut state = pinned_panel();
        assert!(state.pinned().pinned_events().is_some());
        // A request of the old room, still pending.
        let _ = state.update(Message::StartDm(UserId::from("@bob:lattice.test")));
        let old = match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::CreateDm { request, .. })] => *request,
            other => panic!("expected one CreateDm, got {other:?}"),
        };

        state.set_room(
            Some(RoomId::from("!b:lattice.test")),
            Some(room("!b:lattice.test")),
        );

        assert!(state.pinned().pinned_events().is_none());
        assert_eq!(state.page, Page::Summary);
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(old),
            kind: ErrorKind::Network,
        });
        assert!(!state.failed, "the pending requests were cleared");
    }

    #[test]
    fn open_pinned_queues_get_pinned_events() {
        let mut state = panel(sample());

        let _ = state.update(Message::OpenPinned);

        assert_eq!(state.page, Page::Pinned);
        match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::GetPinnedEvents { room, .. })] => {
                assert_eq!(room, &RoomId::from("!a:lattice.test"));
            }
            other => panic!("expected one GetPinnedEvents, got {other:?}"),
        }
    }

    #[test]
    fn pinned_answer_for_other_request_ignored() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenPinned);
        let request = pinned_request(&mut state);
        let events = vec![pinned_event("$one", "@bob:lattice.test", Some("First"))];

        state.on_event(&Event::Rooms(RoomsEvt::PinnedEvents {
            request: RequestId::next(),
            events: events.clone(),
        }));
        assert!(state.pinned().pinned_events().is_none());

        state.on_event(&Event::Rooms(RoomsEvt::PinnedEvents { request, events }));
        assert_eq!(
            state.pinned().pinned_events().map(|rows| rows.len()),
            Some(1)
        );
    }

    #[test]
    fn pinned_reopen_ignores_first_answer() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenPinned);
        let first = pinned_request(&mut state);
        let _ = state.update(Message::OpenPinned);
        let second = pinned_request(&mut state);

        state.on_event(&Event::Rooms(RoomsEvt::PinnedEvents {
            request: first,
            events: vec![pinned_event("$one", "@bob:lattice.test", Some("First"))],
        }));
        assert!(state.pinned().pinned_events().is_none());

        state.on_event(&Event::Rooms(RoomsEvt::PinnedEvents {
            request: second,
            events: vec![
                pinned_event("$one", "@bob:lattice.test", Some("First")),
                pinned_event("$two", "@carol:lattice.test", None),
            ],
        }));
        assert_eq!(
            state.pinned().pinned_events().map(|rows| rows.len()),
            Some(2)
        );
    }

    #[test]
    fn pinned_answer_after_room_switch_ignored() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenPinned);
        let old = pinned_request(&mut state);

        // A, then B, then A again: the request of the first visit to A is stale.
        state.set_room(
            Some(RoomId::from("!b:lattice.test")),
            Some(room("!b:lattice.test")),
        );
        state.set_room(
            Some(RoomId::from("!a:lattice.test")),
            Some(room("!a:lattice.test")),
        );
        state.on_event(&Event::Rooms(RoomsEvt::PinnedEvents {
            request: old,
            events: vec![pinned_event("$one", "@bob:lattice.test", Some("First"))],
        }));

        assert!(state.pinned().pinned_events().is_none());
    }

    #[test]
    fn unpin_removes_row_and_sends_unpin() {
        let mut state = pinned_panel();

        let _ = state.update(Message::Unpin(EventId::from("$one")));

        let events = state.pinned().pinned_events().expect("the list is loaded");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].event, EventId::from("$two"));
        match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::UnpinEvent { event, .. })] => {
                assert_eq!(event, &EventId::from("$one"));
            }
            other => panic!("expected one UnpinEvent, got {other:?}"),
        }
    }

    #[test]
    fn unpin_error_restores_row() {
        let mut state = pinned_panel();
        let _ = state.update(Message::Unpin(EventId::from("$one")));
        let request = match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::UnpinEvent { request, .. })] => *request,
            other => panic!("expected one UnpinEvent, got {other:?}"),
        };

        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Network,
        });

        let events = state.pinned().pinned_events().expect("the list is loaded");
        let ids: Vec<EventId> = events.iter().map(|row| row.event.clone()).collect();
        assert_eq!(ids, [EventId::from("$one"), EventId::from("$two")]);
        assert!(state.failed);
    }

    #[test]
    fn unpin_errors_out_of_order_restore_pin_order() {
        let mut state = pinned_panel();
        let _ = state.update(Message::Unpin(EventId::from("$one")));
        let first = match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::UnpinEvent { request, .. })] => *request,
            other => panic!("expected one UnpinEvent, got {other:?}"),
        };
        let _ = state.update(Message::Unpin(EventId::from("$two")));
        let second = match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::UnpinEvent { request, .. })] => *request,
            other => panic!("expected one UnpinEvent, got {other:?}"),
        };

        // The second unpin fails first: $two comes back, $one is still hidden.
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(second),
            kind: ErrorKind::Network,
        });
        let ids: Vec<EventId> = state
            .pinned()
            .pinned_events()
            .expect("the list is loaded")
            .iter()
            .map(|row| row.event.clone())
            .collect();
        assert_eq!(ids, [EventId::from("$two")]);

        // Then the first one fails: both rows are back, in pin order.
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(first),
            kind: ErrorKind::Network,
        });
        let ids: Vec<EventId> = state
            .pinned()
            .pinned_events()
            .expect("the list is loaded")
            .iter()
            .map(|row| row.event.clone())
            .collect();
        assert_eq!(ids, [EventId::from("$one"), EventId::from("$two")]);
    }

    #[test]
    fn unpin_error_after_room_switch_does_not_fail() {
        let mut state = pinned_panel();
        let _ = state.update(Message::Unpin(EventId::from("$one")));
        let request = match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::UnpinEvent { request, .. })] => *request,
            other => panic!("expected one UnpinEvent, got {other:?}"),
        };
        state.set_room(
            Some(RoomId::from("!b:lattice.test")),
            Some(room("!b:lattice.test")),
        );

        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Network,
        });

        assert!(!state.failed);
    }

    #[test]
    fn settings_row_emits_open_settings() {
        let mut state = panel(sample());

        let _ = state.update(Message::OpenSettings);

        match state.take_intents().as_slice() {
            [Intent::OpenSettings(room)] => assert_eq!(room, &RoomId::from("!a:lattice.test")),
            other => panic!("expected one OpenSettings, got {other:?}"),
        }
    }

    #[test]
    fn invite_pushes_intent() {
        let mut state = panel(sample());

        let _ = state.update(Message::Invite);

        match state.take_intents().as_slice() {
            [Intent::Invite(room)] => assert_eq!(room, &RoomId::from("!a:lattice.test")),
            other => panic!("expected one Invite, got {other:?}"),
        }
    }

    #[test]
    fn member_removed_falls_back_to_people() {
        let mut state = panel(sample());
        let _ = state.update(Message::OpenPeople);
        let bob = UserId::from("@bob:lattice.test");
        let _ = state.update(Message::OpenMember(bob.clone()));
        assert_eq!(state.page, Page::Member(bob.clone()));

        // Bob is at index 1 of the member list.
        state.on_members(ListDiff::Remove { index: 1 });
        assert_eq!(state.page, Page::People);

        // A member who leaves (state change, still in the list) also falls back.
        let mut state = panel(sample());
        let _ = state.update(Message::OpenPeople);
        let _ = state.update(Message::OpenMember(bob.clone()));
        state.on_members(ListDiff::Set {
            index: 1,
            value: member("@bob:lattice.test", Some("Bob"), 50, MemberState::Left),
        });
        assert_eq!(state.page, Page::People);
    }
}
