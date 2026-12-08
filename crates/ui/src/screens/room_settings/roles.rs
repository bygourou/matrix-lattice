//! Room settings tab "Roles & Permissions" (6.11b): the privileged users, the room-wide default
//! levels and the level needed for each event type.
//!
//! Changes are optimistic: the stored permissions change at once and the change is kept with
//! its request. An error of that request puts the previous level back and shows an error line;
//! the answer [`RoomsEvt::ActionDone`] forgets it. The tab never asks for the permissions again.
//!
//! The banned users come with the permissions and are listed under them, when there are any.
//! Unban lifts a ban; its row goes when the core confirms it, without reading the list again.

use std::collections::HashMap;
use std::fmt;

use crate::theme::fonts::text;
use iced::alignment::Vertical;
use iced::widget::{column, row};
use iced::{Color, Element, Length};
use lattice_core::api::rooms::{
    BannedMember, Permissions, PowerDefaults, RoomsCmd, RoomsEvt, UserPowerLevel,
};
use lattice_core::api::{Command, Event, RequestId, RoomId, UserId};

use super::Load;
use crate::screens::extras::streamer;
use crate::t;
use crate::theme::{self, Tokens, fonts};
use crate::widgets::button;
use crate::widgets::dropdown::dropdown;

/// Level of an admin.
const ADMIN: i64 = 100;
/// Level of a moderator.
const MODERATOR: i64 = 50;
/// Level of a user with no role.
const DEFAULT: i64 = 0;
/// The roles offered in the dropdowns, lowest first.
const ROLE_LEVELS: [i64; 3] = [DEFAULT, MODERATOR, ADMIN];
/// The event type whose level sets who may change the power levels.
const POWER_LEVELS_EVENT: &str = "m.room.power_levels";

/// Tab state, for one room.
#[derive(Debug)]
pub struct State {
    /// The room.
    room: RoomId,
    /// Where the load stands.
    status: Status,
    /// The level each change still waiting for the core replaces, by its request.
    undo: HashMap<RequestId, Undo>,
    /// The last change failed.
    failed: bool,
    /// The room-wide defaults the core confirmed. A defaults change is sent from these with
    /// its one field changed, so only one defaults change is in flight at a time.
    confirmed_defaults: Option<PowerDefaults>,
    /// The banned users, as the core answered them. A reload keeps the previous list shown.
    banned: Load<BannedUsers>,
    /// The read of the banned users waiting for the core.
    banned_request: Option<RequestId>,
    /// The unbans waiting for the core, by request, with the user each one lifts.
    unbans: HashMap<RequestId, UserId>,
    /// The last unban failed.
    unban_failed: bool,
}

/// The banned users of the room, and whether we may lift their bans.
#[derive(Debug)]
struct BannedUsers {
    /// The banned users, in the order the core gave them.
    members: Vec<BannedMember>,
    /// Our level lets us unban.
    can_unban: bool,
}

/// The state of the load.
#[derive(Debug)]
enum Status {
    /// Not loaded yet.
    Idle,
    /// Waiting for the answer to `request`.
    Loading { request: RequestId },
    /// The power levels, with the changes not yet confirmed applied.
    Loaded(Permissions),
    /// The load failed.
    Failed,
}

/// Tab messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// A privileged user's role was picked.
    User(UserId, i64),
    /// The level needed for an event type was picked.
    Event(String, i64),
    /// A room-wide default level was picked.
    Defaults(DefaultField, i64),
    /// Lifts the ban of a banned user.
    Unban(UserId),
}

/// A room-wide default level, one field of [`PowerDefaults`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DefaultField {
    /// Level of users with no entry.
    UsersDefault,
    /// Level needed to send message events.
    EventsDefault,
    /// Level needed to send state events.
    StateDefault,
    /// Level needed to ban.
    Ban,
    /// Level needed to kick.
    Kick,
    /// Level needed to invite.
    Invite,
    /// Level needed to redact others' events.
    Redact,
}

impl DefaultField {
    /// The rows of the Permissions section, in order.
    const ALL: [DefaultField; 7] = [
        DefaultField::UsersDefault,
        DefaultField::EventsDefault,
        DefaultField::StateDefault,
        DefaultField::Ban,
        DefaultField::Kick,
        DefaultField::Invite,
        DefaultField::Redact,
    ];

    /// The level of this field.
    fn level(self, defaults: &PowerDefaults) -> i64 {
        match self {
            DefaultField::UsersDefault => defaults.users_default,
            DefaultField::EventsDefault => defaults.events_default,
            DefaultField::StateDefault => defaults.state_default,
            DefaultField::Ban => defaults.ban,
            DefaultField::Kick => defaults.kick,
            DefaultField::Invite => defaults.invite,
            DefaultField::Redact => defaults.redact,
        }
    }

    /// The level of this field, to change in place.
    fn level_mut(self, defaults: &mut PowerDefaults) -> &mut i64 {
        match self {
            DefaultField::UsersDefault => &mut defaults.users_default,
            DefaultField::EventsDefault => &mut defaults.events_default,
            DefaultField::StateDefault => &mut defaults.state_default,
            DefaultField::Ban => &mut defaults.ban,
            DefaultField::Kick => &mut defaults.kick,
            DefaultField::Invite => &mut defaults.invite,
            DefaultField::Redact => &mut defaults.redact,
        }
    }

    /// The row label, as Element writes it.
    fn label(self) -> String {
        match self {
            DefaultField::UsersDefault => t!("w6-room-roles-default-users"),
            DefaultField::EventsDefault => t!("w6-room-roles-default-events"),
            DefaultField::StateDefault => t!("w6-room-roles-default-state"),
            DefaultField::Ban => t!("w6-room-roles-default-ban"),
            DefaultField::Kick => t!("w6-room-roles-default-kick"),
            DefaultField::Invite => t!("w6-room-roles-default-invite"),
            DefaultField::Redact => t!("w6-room-roles-default-redact"),
        }
    }
}

/// The level a change is about.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Slot {
    /// A privileged user.
    User(UserId),
    /// An event type.
    Event(String),
    /// A room-wide default.
    Default(DefaultField),
}

/// A change waiting for the core: the slot and the level it replaced.
#[derive(Debug)]
struct Undo {
    slot: Slot,
    level: i64,
}

/// A level as a dropdown entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Role(i64);

impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&role_label(self.0))
    }
}

impl State {
    /// A tab for `room`, nothing loaded yet.
    pub fn new(room: RoomId) -> Self {
        Self {
            room,
            status: Status::Idle,
            undo: HashMap::new(),
            failed: false,
            confirmed_defaults: None,
            banned: Load::Idle,
            banned_request: None,
            unbans: HashMap::new(),
            unban_failed: false,
        }
    }

    /// Queues the commands that load the tab: the power levels and the banned users.
    pub fn load(&mut self, out: &mut Vec<Command>) {
        let request = RequestId::next();
        self.status = Status::Loading { request };
        self.undo.clear();
        self.failed = false;
        self.confirmed_defaults = None;
        out.push(Command::Rooms(RoomsCmd::GetPermissions {
            request,
            room: self.room.clone(),
        }));
        self.load_banned(out);
    }

    /// Queues the read of the banned users.
    fn load_banned(&mut self, out: &mut Vec<Command>) {
        let request = RequestId::next();
        self.banned_request = Some(request);
        self.unban_failed = false;
        out.push(Command::Rooms(RoomsCmd::GetBanned {
            request,
            room: self.room.clone(),
        }));
    }

    /// Applies a core event (answers to the tab's requests).
    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::Rooms(RoomsEvt::Permissions {
                request,
                permissions,
            }) if self.is_loading(*request) => {
                self.confirmed_defaults = Some(permissions.defaults);
                self.status = Status::Loaded(permissions.clone());
            }
            Event::Rooms(RoomsEvt::Banned {
                request,
                banned,
                can_unban,
                ..
            }) if self.banned_request == Some(*request) => {
                self.banned_request = None;
                self.banned = Load::Loaded(BannedUsers {
                    members: banned.clone(),
                    can_unban: *can_unban,
                });
            }
            Event::Rooms(RoomsEvt::ActionDone { request }) => self.on_done(*request),
            Event::Error {
                request: Some(request),
                ..
            } => self.on_error(*request),
            _ => {}
        }
    }

    /// Handles a message, queuing commands in `out`.
    pub fn update(&mut self, message: Message, out: &mut Vec<Command>) {
        let (slot, level) = match message {
            Message::Unban(user) => return self.unban(user, out),
            Message::User(user, level) => (Slot::User(user), level),
            Message::Event(event_type, level) => (Slot::Event(event_type), level),
            Message::Defaults(field, level) => (Slot::Default(field), level),
        };
        self.change(slot, level, out);
    }

    /// Queues the lift of the ban of `user`, when the list says we may unban, `user` is in it, and
    /// no unban of `user` is already waiting for the core.
    fn unban(&mut self, user: UserId, out: &mut Vec<Command>) {
        let may = self.banned.loaded().is_some_and(|banned| {
            banned.can_unban && banned.members.iter().any(|member| member.user == user)
        });
        if !may || self.unbans.values().any(|pending| *pending == user) {
            return;
        }
        let request = RequestId::next();
        self.unbans.insert(request, user.clone());
        self.unban_failed = false;
        out.push(Command::Rooms(RoomsCmd::UnbanUser {
            request,
            room: self.room.clone(),
            user,
            reason: None,
        }));
    }

    /// The power levels, once loaded. Other tabs read it to know what we may change.
    pub fn permissions(&self) -> Option<&Permissions> {
        match &self.status {
            Status::Loaded(permissions) => Some(permissions),
            _ => None,
        }
    }

    /// Renders the tab. `is_space` says the copy of a space ("this space") rather than a room.
    pub fn view(&self, is_space: bool) -> Element<'_, Message> {
        let tokens = theme::active();
        match &self.status {
            Status::Idle | Status::Loading { .. } => line(
                &tokens,
                tokens.colors.text_secondary,
                t!("w6-room-roles-loading"),
            ),
            Status::Failed => line(
                &tokens,
                tokens.colors.text_critical_primary,
                t!("w6-room-roles-load-failed"),
            ),
            Status::Loaded(permissions) => {
                let banned = if matches!(self.banned, Load::Failed) {
                    Some(line(
                        &tokens,
                        tokens.colors.text_critical_primary,
                        t!("w11-roles-banned-load-failed"),
                    ))
                } else if self.shows_banned()
                    && let Some(banned) = self.banned.loaded()
                {
                    Some(banned_section(
                        banned,
                        &self.unbans,
                        self.unban_failed,
                        &tokens,
                    ))
                } else {
                    None
                };
                column![loaded(
                    permissions,
                    self.failed,
                    self.defaults_pending(),
                    is_space,
                    banned,
                    &tokens,
                )]
                .spacing(tokens.space.x3)
                .into()
            }
        }
    }

    /// Whether `request` is the pending load.
    fn is_loading(&self, request: RequestId) -> bool {
        matches!(self.status, Status::Loading { request: pending } if pending == request)
    }

    /// Whether the banned users are listed: they are loaded and there are some.
    fn shows_banned(&self) -> bool {
        self.banned
            .loaded()
            .is_some_and(|banned| !banned.members.is_empty())
    }

    /// Whether a defaults change is waiting for the core.
    fn defaults_pending(&self) -> bool {
        self.undo
            .values()
            .any(|undo| matches!(undo.slot, Slot::Default(_)))
    }

    /// Applies a change at once and queues its command. Nothing happens when the row is not
    /// editable by us, the new level is above ours, or it is a defaults change while another
    /// one is waiting for the core.
    fn change(&mut self, slot: Slot, level: i64, out: &mut Vec<Command>) {
        if matches!(slot, Slot::Default(_)) && self.defaults_pending() {
            return;
        }
        let Some(confirmed) = self.confirmed_defaults else {
            return;
        };
        let Status::Loaded(permissions) = &mut self.status else {
            return;
        };
        if !may_change(permissions, &slot, level) {
            return;
        }
        let Some(current) = level_mut(permissions, &slot) else {
            return;
        };
        let previous = std::mem::replace(current, level);
        let request = RequestId::next();
        self.undo.insert(
            request,
            Undo {
                slot: slot.clone(),
                level: previous,
            },
        );
        self.failed = false;
        out.push(command(request, &self.room, confirmed, &slot, level));
    }

    /// The answer to a request that succeeded: a defaults change becomes the confirmed value, and
    /// a confirmed unban removes its user from the list shown, without reading the list again.
    fn on_done(&mut self, request: RequestId) {
        if let Some(user) = self.unbans.remove(&request) {
            if let Load::Loaded(banned) = &mut self.banned {
                banned.members.retain(|member| member.user != user);
            }
            return;
        }
        let Some(undo) = self.undo.remove(&request) else {
            return;
        };
        if let (Slot::Default(_), Status::Loaded(permissions)) = (&undo.slot, &self.status) {
            self.confirmed_defaults = Some(permissions.defaults);
        }
    }

    /// The answer to a request that failed: a load fails the tab, a change is undone. When a
    /// newer change to the same row is still waiting, it now replaces our previous level and
    /// the shown value stays as it is.
    fn on_error(&mut self, request: RequestId) {
        if self.is_loading(request) {
            self.status = Status::Failed;
            return;
        }
        if self.banned_request == Some(request) {
            self.banned_request = None;
            self.banned = Load::Failed;
            return;
        }
        if self.unbans.remove(&request).is_some() {
            self.unban_failed = true;
            return;
        }
        let Some(undo) = self.undo.remove(&request) else {
            return;
        };
        let newer = self
            .undo
            .iter_mut()
            .filter(|(id, pending)| id.0 > request.0 && pending.slot == undo.slot)
            .min_by_key(|(id, _)| id.0);
        match newer {
            Some((_, next)) => next.level = undo.level,
            None => {
                if let Status::Loaded(permissions) = &mut self.status
                    && let Some(level) = level_mut(permissions, &undo.slot)
                {
                    *level = undo.level;
                }
            }
        }
        self.failed = true;
    }
}

/// The command that sends a change. A defaults change is sent from the confirmed defaults with
/// its one field changed.
fn command(
    request: RequestId,
    room: &RoomId,
    confirmed: PowerDefaults,
    slot: &Slot,
    level: i64,
) -> Command {
    let room = room.clone();
    Command::Rooms(match slot {
        Slot::User(user) => RoomsCmd::SetUserPowerLevel {
            request,
            room,
            user: user.clone(),
            level,
        },
        Slot::Event(event_type) => RoomsCmd::SetEventPowerLevel {
            request,
            room,
            event_type: event_type.clone(),
            level,
        },
        Slot::Default(field) => {
            let mut defaults = confirmed;
            *field.level_mut(&mut defaults) = level;
            RoomsCmd::SetPowerDefaults {
                request,
                room,
                defaults,
            }
        }
    })
}

/// The level of the slot now, `None` when the slot is not in the permissions.
fn current_level(permissions: &Permissions, slot: &Slot) -> Option<i64> {
    match slot {
        Slot::User(user) => permissions
            .users
            .iter()
            .find(|entry| entry.user == *user)
            .map(|entry| entry.level),
        Slot::Event(event_type) => permissions
            .events
            .iter()
            .find(|entry| entry.event_type == *event_type)
            .map(|entry| entry.level),
        Slot::Default(field) => Some(field.level(&permissions.defaults)),
    }
}

/// The level of the slot, to change in place.
fn level_mut<'a>(permissions: &'a mut Permissions, slot: &Slot) -> Option<&'a mut i64> {
    match slot {
        Slot::User(user) => permissions
            .users
            .iter_mut()
            .find(|entry| entry.user == *user)
            .map(|entry| &mut entry.level),
        Slot::Event(event_type) => permissions
            .events
            .iter_mut()
            .find(|entry| entry.event_type == *event_type)
            .map(|entry| &mut entry.level),
        Slot::Default(field) => Some(field.level_mut(&mut permissions.defaults)),
    }
}

/// Whether we may set `slot` to `level`: the row is editable and the level is not above ours.
fn may_change(permissions: &Permissions, slot: &Slot, level: i64) -> bool {
    let Some(current) = current_level(permissions, slot) else {
        return false;
    };
    let editable = match slot {
        Slot::User(_) => user_editable(permissions, current),
        Slot::Event(_) | Slot::Default(_) => level_editable(permissions, current),
    };
    editable && level <= permissions.own_level
}

/// The level needed to change the power levels: its event entry, else the state default.
fn power_levels_level(permissions: &Permissions) -> i64 {
    permissions
        .events
        .iter()
        .find(|entry| entry.event_type == POWER_LEVELS_EVENT)
        .map_or(permissions.defaults.state_default, |entry| entry.level)
}

/// A privileged user's row: we may change a user only below our own level.
fn user_editable(permissions: &Permissions, user_level: i64) -> bool {
    user_level < permissions.own_level && permissions.own_level >= power_levels_level(permissions)
}

/// An event or default row: we may change it while its level is not above ours.
fn level_editable(permissions: &Permissions, level: i64) -> bool {
    level <= permissions.own_level && permissions.own_level >= power_levels_level(permissions)
}

/// The role of a level: Admin, Moderator, Default, or the number.
fn role_label(level: i64) -> String {
    match level {
        ADMIN => t!("w6-room-roles-admin"),
        MODERATOR => t!("w6-room-roles-moderator"),
        DEFAULT => t!("w6-room-roles-default"),
        _ => t!("w6-room-roles-custom", level = level),
    }
}

/// The roles offered for a row at `current`: the standard roles up to our level, plus the
/// current level even when it is custom.
fn role_options(own_level: i64, current: i64) -> Vec<Role> {
    let mut levels: Vec<i64> = ROLE_LEVELS
        .iter()
        .copied()
        .filter(|level| *level <= own_level)
        .collect();
    if !levels.contains(&current) {
        levels.push(current);
        levels.sort_unstable();
    }
    levels.into_iter().map(Role).collect()
}

/// The friendly name of an event type, or the type itself when it has none.
fn event_label(event_type: &str) -> String {
    match event_type {
        "m.room.name" => t!("w6-room-roles-event-name"),
        "m.room.avatar" => t!("w6-room-roles-event-avatar"),
        "m.room.topic" => t!("w6-room-roles-event-topic"),
        "m.room.canonical_alias" => t!("w6-room-roles-event-canonical-alias"),
        "m.room.history_visibility" => t!("w6-room-roles-event-history-visibility"),
        "m.room.power_levels" => t!("w6-room-roles-event-power-levels"),
        "m.room.encryption" => t!("w6-room-roles-event-encryption"),
        "m.room.tombstone" => t!("w6-room-roles-event-tombstone"),
        "m.room.server_acl" => t!("w6-room-roles-event-server-acl"),
        "m.room.pinned_events" => t!("w6-room-roles-event-pinned-events"),
        "m.reaction" => t!("w6-room-roles-event-reaction"),
        "m.room.redaction" => t!("w6-room-roles-event-redaction"),
        other => other.to_owned(),
    }
}

/// One line of text in `color`, at the body size.
fn line<'a>(tokens: &Tokens, color: Color, content: String) -> Element<'a, Message> {
    text(content)
        .size(tokens.font.size_body_md)
        .color(color)
        .into()
}

/// A section heading: semibold, in the primary text colour.
/// The line shown when no user has a power level of their own: "this space" for a space.
fn no_privileged_copy(is_space: bool) -> String {
    if is_space {
        t!("w6-room-roles-no-privileged-space")
    } else {
        t!("w6-room-roles-no-privileged")
    }
}

fn heading<'a>(tokens: &Tokens, content: String) -> Element<'a, Message> {
    text(content)
        .size(tokens.font.size_heading_sm)
        .font(fonts::weight(tokens.font.weight_semibold))
        .color(tokens.colors.text_primary)
        .into()
}

/// A label on the left, its control on the right.
fn labelled<'a>(
    tokens: &Tokens,
    label: String,
    control: Element<'a, Message>,
) -> Element<'a, Message> {
    row![
        text(label)
            .size(tokens.font.size_body_md)
            .color(tokens.colors.text_primary)
            .width(Length::Fill),
        control,
    ]
    .spacing(tokens.space.x4)
    .align_y(Vertical::Center)
    .into()
}

/// A role dropdown when `editable`, else the role as text.
fn role_control<'a>(
    editable: bool,
    level: i64,
    own_level: i64,
    on_select: impl Fn(Role) -> Message + 'a,
) -> Element<'a, Message> {
    if editable {
        dropdown(
            role_options(own_level, level),
            Some(Role(level)),
            "",
            on_select,
        )
    } else {
        text(role_label(level)).into()
    }
}

/// The loaded tab: privileged users, then the banned users (`banned`, when listed), then the
/// permissions. The banned users sit above the permissions, as in Element, so a long permissions
/// list does not hide them. The defaults are text while a defaults change is waiting for the core.
fn loaded<'a>(
    permissions: &'a Permissions,
    failed: bool,
    defaults_pending: bool,
    is_space: bool,
    banned: Option<Element<'a, Message>>,
    tokens: &Tokens,
) -> Element<'a, Message> {
    let own = permissions.own_level;
    let mut items: Vec<Element<'a, Message>> = Vec::new();
    if failed {
        items.push(line(
            tokens,
            tokens.colors.text_critical_primary,
            t!("w6-room-roles-error-change"),
        ));
    }
    items.push(heading(tokens, t!("w6-room-roles-privileged")));
    if permissions.users.is_empty() {
        items.push(line(
            tokens,
            tokens.colors.text_secondary,
            no_privileged_copy(is_space),
        ));
    }
    items.extend(
        permissions
            .users
            .iter()
            .map(|entry| user_row(permissions, entry, tokens)),
    );
    items.extend(banned);

    items.push(heading(tokens, t!("w6-room-roles-permissions")));
    items.extend(DefaultField::ALL.iter().map(|&field| {
        let level = field.level(&permissions.defaults);
        let control = role_control(
            !defaults_pending && level_editable(permissions, level),
            level,
            own,
            move |role| Message::Defaults(field, role.0),
        );
        labelled(tokens, field.label(), control)
    }));
    items.extend(permissions.events.iter().map(|entry| {
        let event_type = entry.event_type.clone();
        let control = role_control(
            level_editable(permissions, entry.level),
            entry.level,
            own,
            move |role| Message::Event(event_type.clone(), role.0),
        );
        labelled(tokens, event_label(&entry.event_type), control)
    }));
    column(items).spacing(tokens.space.x2).into()
}

/// The banned users, under the permissions: one row each, with an Unban button when we may lift
/// the bans, and an error line when the last unban failed. `unbans` are the unbans waiting for
/// the core.
fn banned_section<'a>(
    banned: &'a BannedUsers,
    unbans: &HashMap<RequestId, UserId>,
    unban_failed: bool,
    tokens: &Tokens,
) -> Element<'a, Message> {
    let mut items: Vec<Element<'a, Message>> = vec![heading(tokens, t!("w11-roles-banned-title"))];
    if unban_failed {
        items.push(line(
            tokens,
            tokens.colors.text_critical_primary,
            t!("w11-roles-unban-failed"),
        ));
    }
    items.extend(banned.members.iter().map(|member| {
        let in_flight = unbans.values().any(|user| *user == member.user);
        banned_row(member, banned.can_unban, in_flight, tokens)
    }));
    column(items).spacing(tokens.space.x2).into()
}

/// A banned user: the name (or the user ID), the reason and who banned them, and the Unban
/// button when `can_unban`. The button is disabled while its unban is in flight.
fn banned_row<'a>(
    member: &'a BannedMember,
    can_unban: bool,
    in_flight: bool,
    tokens: &Tokens,
) -> Element<'a, Message> {
    let name = member
        .display_name
        .clone()
        .unwrap_or_else(|| member.user.to_string());
    let reason = member
        .reason
        .clone()
        .unwrap_or_else(|| t!("w11-roles-banned-no-reason"));
    let details = column![
        text(shown_name(&name))
            .size(tokens.font.size_root)
            .color(tokens.colors.text_primary),
        text(t!(
            "w11-roles-banned-reason",
            reason = shown_reason(&reason)
        ))
        .size(tokens.font.size_body_sm)
        .color(tokens.colors.text_secondary),
        text(t!(
            "w11-roles-banned-by",
            name = shown_name(&member.banned_by.to_string())
        ))
        .size(tokens.font.size_body_sm)
        .color(tokens.colors.text_secondary),
    ]
    .width(Length::Fill);
    let mut items = row![details]
        .spacing(tokens.space.x4)
        .align_y(Vertical::Center);
    if can_unban {
        let on_press = (!in_flight).then(|| Message::Unban(member.user.clone()));
        items = items.push(button::secondary(&t!("w11-roles-unban"), on_press));
    }
    items.into()
}

/// A banned user's name as the tab shows it: masked in the streamer mode.
fn shown_name(name: &str) -> String {
    streamer::name(name).into_owned()
}

/// A ban reason as the tab shows it: hidden in the streamer mode, since it can quote the banned
/// user's messages.
fn shown_reason(reason: &str) -> String {
    streamer::preview(reason).into_owned()
}

/// A privileged user: the user ID and the role, the role a dropdown only when we may change it.
fn user_row<'a>(
    permissions: &Permissions,
    entry: &UserPowerLevel,
    tokens: &Tokens,
) -> Element<'a, Message> {
    let user = entry.user.clone();
    let control = role_control(
        user_editable(permissions, entry.level),
        entry.level,
        permissions.own_level,
        move |role| Message::User(user.clone(), role.0),
    );
    labelled(tokens, entry.user.to_string(), control)
}

#[cfg(test)]
mod tests;
