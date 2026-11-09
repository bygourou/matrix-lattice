//! Right panel: room info (6.7). The summary of the open room and its people list, with the
//! info of one member. The app gives it the open room ([`State::set_room`]) and the diffs of the
//! room's member list ([`State::on_members`]); the composer's autocomplete reads the same list
//! through [`State::members`]. Commands to the core go out through [`State::take_outbox`],
//! requests to the app through [`State::take_intents`].

mod member;
mod people;
mod summary;

use std::collections::HashSet;

use iced::alignment::Vertical;
use iced::widget::{container, row, text};
use iced::{Element, Task};
use lattice_core::api::rooms::{Member, MemberState, RoomSummary, RoomsCmd, RoomsEvt};
use lattice_core::api::{Command, Event, ListDiff, RequestId, RoomId, UserId};

use crate::t;
use crate::theme;
use crate::widgets::button;
use crate::widgets::icon::{self, Icon};

/// Power level from which a member is a moderator.
const MODERATOR_POWER: i64 = 50;

/// Power level from which a member is an admin.
const ADMIN_POWER: i64 = 100;

/// Side of the chevrons, in logical pixels.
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
    /// The last member action failed.
    failed: bool,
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
}

/// Screen messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// Opens the people list.
    OpenPeople,
    /// Opens the info of a member of the people list.
    OpenMember(UserId),
    /// Goes back one page (member, people, summary).
    Back,
    /// The people filter changed.
    Filter(String),
    /// Invites a user to the open room.
    Invite,
    /// Opens a DM with a member.
    StartDm(UserId),
    /// Starts verifying a member.
    Verify(UserId),
    /// Removes a member from the room.
    Kick(UserId),
    /// Bans a member from the room.
    Ban(UserId),
}

/// What the panel asks the app to do.
#[derive(Debug, Clone)]
pub enum Intent {
    /// Open the invite dialog for the room (6.10a).
    Invite(RoomId),
    /// Start verifying the user (6.6).
    Verify(UserId),
}

impl State {
    /// Sets the open room and its summary, when the app has it. A new room id clears the member
    /// list, the filter and the pending requests, and goes back to the summary. The same id keeps
    /// them, and takes the summary as it comes.
    pub fn set_room(&mut self, room: Option<RoomId>, summary: Option<RoomSummary>) {
        if self.room_id != room {
            self.members.clear();
            self.members_loaded = false;
            self.page = Page::Summary;
            self.filter.clear();
            self.pending.clear();
            self.failed = false;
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

    /// Applies a core event: the answers of the member actions. An error of one of them is shown
    /// on the member's page.
    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::Rooms(RoomsEvt::ActionDone { request } | RoomsEvt::DmReady { request, .. }) => {
                self.pending.remove(request);
            }
            Event::Error { request, .. } => {
                let ours = request
                    .as_ref()
                    .is_some_and(|request| self.pending.remove(request));
                self.failed |= ours;
            }
            _ => {}
        }
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::OpenPeople => self.page = Page::People,
            Message::OpenMember(user) => {
                if self.is_listed(&user) {
                    self.failed = false;
                    self.page = Page::Member(user);
                }
            }
            Message::Back => {
                self.page = match self.page {
                    Page::Member(_) => Page::People,
                    Page::People | Page::Summary => Page::Summary,
                };
                self.failed = false;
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
            Message::Kick(user) => self.moderate(user, |request, room, user| RoomsCmd::KickUser {
                request,
                room,
                user,
                reason: None,
            }),
            Message::Ban(user) => self.moderate(user, |request, room, user| RoomsCmd::BanUser {
                request,
                room,
                user,
                reason: None,
            }),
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
            Page::Member(user) => match self.members.iter().find(|m| &m.id == user) {
                Some(member) => {
                    let is_self = self.own_user.as_ref() == Some(&member.id);
                    member::view(member, is_self, self.can_moderate(member), self.failed)
                }
                None => people::view(self.people(), self.filter.as_str()),
            },
        }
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

    /// A fresh request, remembered so that its error is shown. Starting a request clears the
    /// previous error.
    fn track(&mut self) -> RequestId {
        let request = RequestId::next();
        self.pending.insert(request);
        self.failed = false;
        request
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
            Page::Summary | Page::People => false,
        };
        if departed {
            self.page = Page::People;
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

/// The button back to the page before: a chevron and the word.
fn back_button<'a>() -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let content = row![
        icon::icon::<Message>(Icon::ChevronLeft, ICON_SIZE, colors.icon_primary),
        text(t!("w6-panel-back"))
            .size(tokens.font.size_body_md)
            .color(colors.text_primary),
    ]
    .spacing(tokens.space.x1)
    .align_y(Vertical::Center);
    button::content(content, Some(Message::Back)).into()
}

#[cfg(test)]
mod tests {
    use lattice_core::api::rooms::Membership;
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
        let _ = state.update(Message::Kick(UserId::from("@carol:lattice.test")));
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
        let _ = state.update(Message::Kick(UserId::from("@carol:lattice.test")));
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

        let _ = state.update(Message::Kick(dan.clone()));
        let _ = state.update(Message::Ban(dan));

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
    fn kick_hidden_without_power() {
        let mut state = panel(sample());
        let bob = sample()[1].clone();

        // Carol has power 0: no kick or ban, and nothing is sent.
        state.set_own_user(Some(UserId::from("@carol:lattice.test")));
        assert!(!state.can_moderate(&bob));
        let _ = state.update(Message::Kick(bob.id.clone()));
        let _ = state.update(Message::Ban(bob.id.clone()));
        assert!(state.take_outbox().is_empty());

        // Until the app tells us who we are, nothing is allowed either.
        state.set_own_user(None);
        assert!(!state.can_moderate(&sample()[2]));
    }

    #[test]
    fn kick_shown_with_higher_power() {
        let mut state = panel(sample());
        let alice = sample()[0].clone();
        let bob = sample()[1].clone();
        let carol = sample()[2].clone();
        state.set_own_user(Some(bob.id.clone()));

        // Bob (50) may act on Carol (0), not on Alice (100), nor on himself.
        assert!(state.can_moderate(&carol));
        assert!(!state.can_moderate(&alice));
        assert!(!state.can_moderate(&bob));

        let _ = state.update(Message::Kick(carol.id.clone()));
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

        let _ = state.update(Message::Ban(carol.id.clone()));
        match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::BanUser { user, .. })] => assert_eq!(user, &carol.id),
            other => panic!("expected one BanUser, got {other:?}"),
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
