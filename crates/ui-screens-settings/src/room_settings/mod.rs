//! Room settings (W6, task 6.11a): the body of the dialog. A vertical tab list (General, Security
//! & Privacy, Roles & Permissions, Notifications, Bridges, Advanced, and Extensions when an
//! extension has a view) beside the tab. Commands to the core go out through
//! [`State::take_outbox`]; what the app does for the dialog (file picker, clipboard) through
//! [`State::take_intents`].
//!
//! Radio groups cannot be disabled, so the changes the power levels do not allow are refused
//! here (see [`State::update`]); the views disable the other controls with the same rule.

pub mod advanced;
mod bridges;
pub mod general;
mod notifications;
pub mod roles;
pub mod security;

use crate::theme::fonts::text;
use core_api::rooms::Permissions;
use core_api::{Command, Event, RequestId, RoomId, UserId};
use iced::alignment::Vertical;
use iced::widget::{column, container, row};
use iced::{Color, Element, Length, Padding, Task};

use crate::model::extensions::{ExtCtx, ExtMessage, Extensions, SettingsScope, SettingsTarget};
use crate::screens::room_settings;
use crate::t;
use crate::theme::{self, Tokens, fonts};
use crate::widgets::icon::Icon;
use crate::widgets::scroll;
use crate::widgets::tabs::{self, Tab};

/// Width of the tab list, in logical pixels (Element's settings dialogs).
const SIDEBAR_WIDTH: f32 = 220.0;

/// Screen state. Empty while the dialog is closed.
#[derive(Debug, Default)]
pub struct State {
    /// The open room, with its tabs. `None` while the dialog is closed.
    session: Option<Session>,
    /// Commands to send to the core, taken by the app after each update.
    outbox: Vec<Command>,
    /// Requests to the app, taken by the app after each update.
    intents: Vec<Intent>,
}

/// What is open: the room, the tab shown, and the state of each tab.
#[derive(Debug)]
struct Session {
    /// The room.
    room: RoomId,
    /// The room is a space: its tabs are General, Visibility and Roles.
    is_space: bool,
    /// The tab shown.
    section: Section,
    /// The General tab.
    general: general::State,
    /// The Security & Privacy tab.
    security: security::State,
    /// The Roles & Permissions tab.
    roles: roles::State,
    /// The Notifications tab.
    notifications: notifications::State,
    /// The Advanced tab.
    advanced: advanced::State,
    /// The Bridges tab. Its answer also carries the server ACL the Advanced tab shows.
    bridges: bridges::State,
}

/// The tabs of the dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    /// Name, topic, avatar, URL previews and addresses.
    General,
    /// Who may join, guest access, history, encryption.
    Security,
    /// Who may join a space, and whether it can be previewed (spaces only).
    Visibility,
    /// Privileged users and the power levels.
    Roles,
    /// Our notification mode for the room.
    Notifications,
    /// The bridges to other networks.
    Bridges,
    /// The room ID.
    Advanced,
    /// The views the extensions add to the dialog.
    Extensions,
}

impl Section {
    /// The label of the tab.
    fn label(self) -> String {
        match self {
            Section::General => t!("w6-room-settings-tab-general"),
            Section::Security => t!("w6-room-settings-tab-security"),
            Section::Visibility => t!("w11-room-settings-tab-visibility"),
            Section::Roles => t!("w6-room-settings-tab-roles"),
            Section::Notifications => t!("w6-room-settings-tab-notifications"),
            Section::Bridges => t!("w6-room-settings-tab-bridges"),
            Section::Advanced => t!("w6-room-settings-tab-advanced"),
            Section::Extensions => t!("w6-room-settings-tab-extensions"),
        }
    }

    /// The icon of the tab, `None` when no icon of the set fits it.
    fn icon(self) -> Option<Icon> {
        match self {
            Section::General => Some(Icon::Settings),
            Section::Security => Some(Icon::Shield),
            Section::Visibility => Some(Icon::Public),
            Section::Roles => Some(Icon::User),
            Section::Notifications => Some(Icon::Notifications),
            Section::Bridges => Some(Icon::Link),
            Section::Advanced => Some(Icon::InlineCode),
            Section::Extensions => None,
        }
    }
}

/// Screen messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// A message of an extension's settings view, for the app.
    Ext(ExtMessage),
    /// Shows another tab.
    Select(Section),
    /// A message of the General tab.
    General(general::Message),
    /// A message of the Security & Privacy tab.
    Security(security::Message),
    /// A message of the Roles & Permissions tab.
    Roles(roles::Message),
    /// A message of the Notifications tab.
    Notifications(notifications::Message),
    /// A message of the Advanced tab.
    Advanced(advanced::Message),
}

/// What the dialog asks the app to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Intent {
    /// Open the file picker, then give the picture back with [`State::set_avatar`].
    PickAvatar(RoomId),
    /// Copy this text to the clipboard.
    Copy(String),
    /// Open this room (the one the room replaces, or the one that replaced it). The app closes
    /// the dialog first.
    OpenRoom(RoomId),
}

/// The title of the dialog for a room, or for a space (`is_space`), called `name`.
pub fn title(name: &str, is_space: bool) -> String {
    if is_space {
        t!("w11-space-settings-title", name = name)
    } else {
        t!("w6-room-settings-title", name = name)
    }
}

/// The data of one load: waiting for the answer, loaded, or failed. Shared by the tabs.
#[derive(Debug)]
enum Load<T> {
    /// Not loaded yet.
    Idle,
    /// Waiting for the answer to `request`.
    Loading(RequestId),
    /// The data as the core answered it, with the changes the tab made since.
    Loaded(T),
    /// The load failed.
    Failed,
}

impl<T> Load<T> {
    /// Whether `request` is the pending load.
    fn is_loading(&self, request: RequestId) -> bool {
        matches!(self, Load::Loading(pending) if *pending == request)
    }

    /// The loaded data, if any.
    fn loaded(&self) -> Option<&T> {
        match self {
            Load::Loaded(value) => Some(value),
            _ => None,
        }
    }

    /// The loaded data, to change in place.
    fn loaded_mut(&mut self) -> Option<&mut T> {
        match self {
            Load::Loaded(value) => Some(value),
            _ => None,
        }
    }
}

impl State {
    /// Opens the dialog for `room`, as `own_user` (for the server of new addresses), and queues
    /// the loads of the tabs it shows. `is_space` gives the tabs of a space, which has no
    /// notifications to load.
    pub fn open(&mut self, room: RoomId, own_user: Option<UserId>, is_space: bool) {
        let mut session = Session {
            general: general::State::new(room.clone(), own_user, is_space),
            security: security::State::new(room.clone()),
            roles: roles::State::new(room.clone()),
            notifications: notifications::State::new(room.clone()),
            advanced: advanced::State::new(room.clone()),
            bridges: bridges::State::new(room.clone()),
            room,
            is_space,
            section: Section::General,
        };
        session.general.load(&mut self.outbox);
        session.security.load(&mut self.outbox);
        session.roles.load(&mut self.outbox);
        session.bridges.load(&mut self.outbox);
        if !is_space {
            session.notifications.load(&mut self.outbox);
            session.advanced.load(&mut self.outbox);
        }
        self.session = Some(session);
    }

    /// Whether the open dialog is the settings of a space. False while closed.
    pub fn is_space(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|session| session.is_space)
    }

    /// Closes the dialog. Answers that come later are ignored.
    pub fn close(&mut self) {
        self.session = None;
    }

    /// The open room, if the dialog is open.
    pub fn room(&self) -> Option<&RoomId> {
        self.session.as_ref().map(|session| &session.room)
    }

    /// Applies a core event to every tab: each one keeps the answers to its own requests.
    pub fn on_event(&mut self, event: &Event) {
        if let Some(session) = self.session.as_mut() {
            session.general.on_event(event, &mut self.outbox);
            if let Event::Rooms(core_api::RoomsEvt::ActionDone { request }) = event {
                session.general.refresh_avatar(*request, &mut self.outbox);
            }
            session.security.on_event(event);
            session.roles.on_event(event);
            session.notifications.on_event(event);
            session.bridges.on_event(event);
            session.advanced.on_event(event, &mut self.intents);
        }
    }

    /// Gives the app the picture the file picker chose for `room`. Ignored unless `room` is the
    /// open room, and refused without the power to change the avatar.
    pub fn set_avatar(&mut self, room: &RoomId, mime: String, data: Vec<u8>) {
        if !self.may("m.room.avatar") {
            return;
        }
        if let Some(session) = self
            .session
            .as_mut()
            .filter(|session| &session.room == room)
        {
            session.general.set_avatar(mime, data, &mut self.outbox);
        }
    }

    /// Handles a message. Changes the own user may not make are dropped here.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        // The app takes these before the screen (see `app::lift`).
        if let Message::Ext(_) = message {
            return Task::none();
        }
        if !self.allowed(&message) {
            return Task::none();
        }
        let Some(session) = self.session.as_mut() else {
            return Task::none();
        };
        match message {
            Message::Ext(_) => {}
            Message::Select(section) => session.section = section,
            Message::General(general::Message::PickAvatar) => {
                self.intents.push(Intent::PickAvatar(session.room.clone()));
            }
            Message::General(message) => session.general.update(message, &mut self.outbox),
            Message::Security(message) => session.security.update(message, &mut self.outbox),
            Message::Roles(message) => session.roles.update(message, &mut self.outbox),
            Message::Notifications(message) => {
                session.notifications.update(message, &mut self.outbox);
            }
            Message::Advanced(message) => {
                session
                    .advanced
                    .update(message, &mut self.outbox, &mut self.intents);
            }
        }
        Task::none()
    }

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Takes what the dialog asks the app to do.
    pub fn take_intents(&mut self) -> Vec<Intent> {
        std::mem::take(&mut self.intents)
    }

    /// Renders the dialog body: the tab list and the tab shown. `extensions` and `ctx` give the
    /// Extensions tab its views. Empty while the dialog is closed.
    pub fn view<'a>(
        &'a self,
        extensions: &'a Extensions,
        ctx: &ExtCtx<'a>,
    ) -> Element<'a, room_settings::Message> {
        let Some(session) = self.session.as_ref() else {
            return column(Vec::<Element<'a, room_settings::Message>>::new()).into();
        };
        let tokens = theme::active();
        let settings_target = SettingsTarget {
            scope: SettingsScope::Room(session.room.clone()),
        };
        let extension_views: Vec<Element<'a, room_settings::Message>> = extensions
            .settings_tabs
            .views(ctx, &settings_target)
            .into_iter()
            .map(|view| view.map(room_settings::Message::Ext))
            .collect();
        let notification_views: Vec<Element<'a, room_settings::Message>> = extensions
            .room_notifications
            .views(ctx, &settings_target)
            .into_iter()
            .map(|view| view.map(room_settings::Message::Ext))
            .collect();
        let sections = sections(session.is_space, !extension_views.is_empty());
        let labels: Vec<(Section, String)> = sections
            .iter()
            .map(|section| (*section, section.label()))
            .collect();
        let items: Vec<Tab<'_, Section>> = labels
            .iter()
            .map(|(section, label)| Tab::new(*section, label.as_str(), section.icon()))
            .collect();
        let sidebar: Element<'a, room_settings::Message> =
            scroll::vertical(tabs::vertical(&items, &session.section, Message::Select))
                .height(Length::Fill)
                .into();

        let can = |event: &str| self.may(event);
        let body: Element<'a, room_settings::Message> = match session.section {
            Section::General => session.general.view(can).map(Message::General),
            Section::Security => session.security.view(can).map(Message::Security),
            Section::Visibility => session.security.view_visibility(can).map(Message::Security),
            Section::Roles => session.roles.view(session.is_space).map(Message::Roles),
            Section::Notifications => {
                let mut items: Vec<Element<'a, room_settings::Message>> = vec![session
                    .notifications
                    .view()
                    .map(Message::Notifications)];
                items.extend(notification_views);
                column(items)
                    .spacing(tokens.space.x4)
                    .width(Length::Fill)
                    .into()
            }
            Section::Bridges => session.bridges.view(),
            Section::Advanced => session
                .advanced
                .view(session.bridges.server_acl())
                .map(Message::Advanced),
            Section::Extensions => column(extension_views)
                .spacing(tokens.space.x4)
                .width(Length::Fill)
                .into(),
        };

        row![
            container(sidebar).width(Length::Fixed(SIDEBAR_WIDTH)),
            scroll::vertical(
                container(body)
                    .padding(Padding {
                        top: tokens.space.x2,
                        right: tokens.space.x4,
                        ..Padding::ZERO
                    })
                    .width(Length::Fill)
            )
            .width(Length::Fill)
            .height(Length::Fill),
        ]
        .spacing(tokens.space.x15)
        .into()
    }

    /// Whether the own user may change the state event `event_type` of the room.
    fn may(&self, event_type: &str) -> bool {
        let permissions = self
            .session
            .as_ref()
            .and_then(|session| session.roles.permissions());
        may_send_state(permissions, event_type)
    }

    /// Whether `message` may go through. The messages that change a state event need the power
    /// to send it; typing in a field and choosing a tab always go through.
    fn allowed(&self, message: &Message) -> bool {
        let event = match message {
            Message::General(message) => general_event(message),
            Message::Security(message) => security_event(message),
            _ => None,
        };
        event.is_none_or(|event| self.may(event))
    }
}

/// The tabs of the dialog, in order: those of a space, or those of a room, and the Extensions
/// tab when an extension has a view.
fn sections(is_space: bool, has_extensions: bool) -> Vec<Section> {
    let mut sections = if is_space {
        vec![Section::General, Section::Visibility, Section::Roles]
    } else {
        vec![
            Section::General,
            Section::Security,
            Section::Roles,
            Section::Notifications,
            Section::Bridges,
            Section::Advanced,
        ]
    };
    if has_extensions {
        sections.push(Section::Extensions);
    }
    sections
}

/// The state event a General tab message changes, if it changes one.
fn general_event(message: &general::Message) -> Option<&'static str> {
    match message {
        general::Message::SaveName => Some("m.room.name"),
        general::Message::SaveTopic => Some("m.room.topic"),
        general::Message::PickAvatar | general::Message::RemoveAvatar => Some("m.room.avatar"),
        general::Message::UrlPreviews(_) => None,
        general::Message::AddAlias
        | general::Message::RemoveAlias(_)
        | general::Message::Publish(..)
        | general::Message::SetMain(_) => Some("m.room.canonical_alias"),
        general::Message::Name(_)
        | general::Message::Topic(_)
        | general::Message::AliasDraft(_) => None,
    }
}

/// The state event a Security & Privacy tab message changes.
fn security_event(message: &security::Message) -> Option<&'static str> {
    match message {
        security::Message::Join(_) => Some("m.room.join_rules"),
        security::Message::Guest(_) => Some("m.room.guest_access"),
        security::Message::History(_) | security::Message::Preview(_) => {
            Some("m.room.history_visibility")
        }
        security::Message::AskEncryption | security::Message::ConfirmEncryption => {
            Some("m.room.encryption")
        }
        security::Message::CancelEncryption => None,
    }
}

/// Whether a user with the power levels `permissions` may send the state event `event_type`: its
/// own level must reach the level the event needs, which is its own entry or else the state
/// default. Until the power levels are known, false: the changes wait for them.
fn may_send_state(permissions: Option<&Permissions>, event_type: &str) -> bool {
    let Some(permissions) = permissions else {
        return false;
    };
    let level = permissions
        .events
        .iter()
        .find(|entry| entry.event_type == event_type)
        .map_or(permissions.defaults.state_default, |entry| entry.level);
    permissions.own_level >= level
}

/// One line of text in `color`, at the body size.
fn line<'a, M: 'a>(tokens: &Tokens, color: Color, content: String) -> Element<'a, M> {
    text(content)
        .size(tokens.font.size_body_md)
        .color(color)
        .into()
}

/// A section heading: semibold, in the primary text colour.
fn heading<'a, M: 'a>(tokens: &Tokens, content: String) -> Element<'a, M> {
    text(content)
        .size(tokens.font.size_heading_sm)
        .font(fonts::weight(tokens.font.weight_semibold))
        .color(tokens.colors.text_primary)
        .into()
}

/// A label on the left, its control on the right.
fn labelled<'a, M: 'a>(tokens: &Tokens, label: String, control: Element<'a, M>) -> Element<'a, M> {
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

#[cfg(test)]
mod tests {
    use core_api::rooms::{
        HistoryVisibilitySetting, JoinRuleSetting, NotifyMode, PowerDefaults, RoomAdvanced,
        RoomAliases, RoomModeration, RoomSettings, RoomsCmd, RoomsEvt, SecuritySettings,
    };
    use core_api::{Area, ErrorKind};

    use super::*;

    fn room() -> RoomId {
        RoomId::from("!room:lattice.test")
    }

    fn alice() -> UserId {
        UserId::from("@alice:lattice.test")
    }

    /// Power levels where the state events need 50 and we have `own_level`.
    fn permissions(own_level: i64) -> Permissions {
        Permissions {
            room: room(),
            defaults: PowerDefaults {
                users_default: 0,
                events_default: 0,
                state_default: 50,
                ban: 50,
                kick: 50,
                invite: 0,
                redact: 50,
            },
            events: Vec::new(),
            users: Vec::new(),
            own_level,
        }
    }

    /// A dialog open on the room, every load answered, with our power level `own_level`.
    fn opened(own_level: i64) -> State {
        let mut state = State::default();
        state.open(room(), Some(alice()), false);
        for command in state.take_outbox() {
            let event = match command {
                Command::Rooms(RoomsCmd::GetRoomSettings { request, room }) => {
                    RoomsEvt::RoomSettings {
                        request,
                        settings: RoomSettings {
                            room,
                            name: Some("Design review".to_owned()),
                            topic: None,
                            avatar: None,
                            url_previews: false,
                        },
                    }
                }
                Command::Rooms(RoomsCmd::GetAliases { request, room }) => RoomsEvt::Aliases {
                    request,
                    aliases: RoomAliases {
                        room,
                        canonical: None,
                        published: Vec::new(),
                        local: Vec::new(),
                    },
                },
                Command::Rooms(RoomsCmd::GetSecuritySettings { request, room }) => {
                    RoomsEvt::SecuritySettings {
                        request,
                        settings: SecuritySettings {
                            room,
                            join_rule: Some(JoinRuleSetting::Invite),
                            guest_access: false,
                            history_visibility: Some(HistoryVisibilitySetting::Shared),
                            encrypted: false,
                        },
                    }
                }
                Command::Rooms(RoomsCmd::GetPermissions { request, .. }) => RoomsEvt::Permissions {
                    request,
                    permissions: permissions(own_level),
                },
                Command::Rooms(RoomsCmd::GetRoomNotificationMode { request, .. }) => {
                    RoomsEvt::RoomNotificationMode {
                        request,
                        mode: NotifyMode::Default,
                    }
                }
                Command::Rooms(RoomsCmd::GetAdvanced { request, room }) => RoomsEvt::Advanced {
                    request,
                    info: RoomAdvanced {
                        room,
                        version: Some("10".to_owned()),
                        recommended_version: Some("10".to_owned()),
                        can_upgrade: false,
                        predecessor: None,
                        successor: None,
                    },
                },
                Command::Rooms(RoomsCmd::GetBanned { request, room }) => RoomsEvt::Banned {
                    request,
                    room,
                    banned: Vec::new(),
                    can_unban: false,
                },
                Command::Rooms(RoomsCmd::GetModeration { request, room }) => RoomsEvt::Moderation {
                    request,
                    info: RoomModeration {
                        room,
                        server_acl: None,
                        bridges: Vec::new(),
                    },
                },
                other => panic!("unexpected {other:?}"),
            };
            state.on_event(&Event::Rooms(event));
        }
        state
    }

    #[test]
    fn open_queues_every_get() {
        let mut state = State::default();

        state.open(room(), Some(alice()), false);

        let commands = state.take_outbox();
        assert_eq!(commands.len(), 8, "{commands:?}");
        assert!(commands.iter().all(|command| matches!(
            command,
            Command::Rooms(
                RoomsCmd::GetRoomSettings { .. }
                    | RoomsCmd::GetAliases { .. }
                    | RoomsCmd::GetSecuritySettings { .. }
                    | RoomsCmd::GetPermissions { .. }
                    | RoomsCmd::GetRoomNotificationMode { .. }
                    | RoomsCmd::GetAdvanced { .. }
                    | RoomsCmd::GetBanned { .. }
                    | RoomsCmd::GetModeration { .. }
            )
        )));
    }

    #[test]
    fn open_loads_bridges() {
        let mut state = State::default();

        state.open(room(), Some(alice()), false);

        let commands = state.take_outbox();
        assert_eq!(
            commands
                .iter()
                .filter(|command| matches!(
                    command,
                    Command::Rooms(RoomsCmd::GetModeration { room: target, .. }) if *target == room()
                ))
                .count(),
            1,
            "{commands:?}"
        );
    }

    #[test]
    fn select_tab_switches() {
        let mut state = opened(100);

        let _ = state.update(Message::Select(Section::Security));

        assert_eq!(
            state.session.as_ref().map(|session| session.section),
            Some(Section::Security)
        );
    }

    #[test]
    fn avatar_pick_is_an_intent_then_upload_is_a_command() {
        let mut state = opened(100);

        let _ = state.update(Message::General(general::Message::PickAvatar));
        assert_eq!(state.take_intents(), [Intent::PickAvatar(room())]);

        state.set_avatar(&room(), "image/png".to_owned(), vec![1, 2, 3]);
        match state.take_outbox().as_slice() {
            [
                Command::Rooms(RoomsCmd::SetRoomAvatar {
                    room: target,
                    mime,
                    data,
                    ..
                }),
            ] => {
                assert_eq!(target, &room());
                assert_eq!(mime, "image/png");
                assert_eq!(data, &[1, 2, 3]);
            }
            other => panic!("expected one SetRoomAvatar, got {other:?}"),
        }
    }

    #[test]
    fn changes_without_power_are_refused() {
        let mut state = opened(0);

        let _ = state.update(Message::General(general::Message::Name(
            "Renamed".to_owned(),
        )));
        let _ = state.update(Message::General(general::Message::SaveName));
        state.set_avatar(&room(), "image/png".to_owned(), vec![1]);
        let _ = state.update(Message::Security(security::Message::Guest(true)));
        let _ = state.update(Message::Security(security::Message::AskEncryption));
        let _ = state.update(Message::Security(security::Message::ConfirmEncryption));

        assert!(state.take_outbox().is_empty());
        assert!(!state.may("m.room.name"));
    }

    #[test]
    fn url_previews_not_gated() {
        let mut state = opened(0);

        let _ = state.update(Message::General(general::Message::UrlPreviews(true)));

        assert!(matches!(
            state.take_outbox().as_slice(),
            [Command::Rooms(RoomsCmd::SetUrlPreviews {
                enabled: true,
                ..
            })]
        ));
    }

    #[test]
    fn may_is_false_until_permissions() {
        let mut state = State::default();
        state.open(room(), Some(alice()), false);
        state.take_outbox();

        assert!(!state.may("m.room.name"));
        assert!(!state.may("m.room.guest_access"));
    }

    #[test]
    fn set_avatar_for_other_room_ignored() {
        let mut state = opened(100);
        let other = RoomId::from("!other:lattice.test");

        state.set_avatar(&other, "image/png".to_owned(), vec![1]);

        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn copy_room_id_is_an_intent() {
        let mut state = opened(100);

        let _ = state.update(Message::Advanced(advanced::Message::Copy(
            "!room:lattice.test".to_owned(),
        )));

        assert_eq!(
            state.take_intents(),
            [Intent::Copy("!room:lattice.test".to_owned())]
        );
    }

    #[test]
    fn closed_dialog_ignores_answers() {
        let mut state = opened(100);
        let _ = state.update(Message::General(general::Message::Name(
            "Renamed".to_owned(),
        )));
        let _ = state.update(Message::General(general::Message::SaveName));
        let request = match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::SetRoomName { request, .. })] => *request,
            other => panic!("expected SetRoomName, got {other:?}"),
        };
        state.close();

        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Forbidden,
        });
        state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request }));

        assert!(state.room().is_none());
        assert!(state.take_outbox().is_empty());
        assert!(state.take_intents().is_empty());
    }

    #[test]
    fn power_levels_gate_state_events() {
        assert!(!may_send_state(None, "m.room.name"));
        assert!(may_send_state(Some(&permissions(50)), "m.room.name"));
        assert!(!may_send_state(Some(&permissions(0)), "m.room.name"));
    }

    #[test]
    fn title_uses_room_name() {
        assert_eq!(
            title("Design review", false),
            "Room Settings - Design review"
        );
        assert_eq!(title("Lattice team", true), "Settings - Lattice team");
    }

    #[test]
    fn space_shows_general_visibility_roles_only() {
        assert_eq!(
            sections(true, false),
            [Section::General, Section::Visibility, Section::Roles]
        );
        assert_eq!(
            sections(true, true),
            [
                Section::General,
                Section::Visibility,
                Section::Roles,
                Section::Extensions
            ]
        );
    }

    #[test]
    fn room_keeps_all_tabs() {
        assert_eq!(
            sections(false, false),
            [
                Section::General,
                Section::Security,
                Section::Roles,
                Section::Notifications,
                Section::Bridges,
                Section::Advanced,
            ]
        );
        assert_eq!(sections(false, true).last(), Some(&Section::Extensions));
    }

    #[test]
    fn space_open_skips_notifications_load() {
        let mut state = State::default();
        state.open(room(), Some(alice()), true);
        assert!(state.is_space());

        let commands = state.take_outbox();
        assert_eq!(commands.len(), 6, "{commands:?}");
        assert!(!commands.iter().any(|command| matches!(
            command,
            Command::Rooms(RoomsCmd::GetRoomNotificationMode { .. } | RoomsCmd::GetAdvanced { .. })
        )));
        assert!(
            commands
                .iter()
                .any(|command| matches!(command, Command::Rooms(RoomsCmd::GetModeration { .. })))
        );

        state.open(room(), Some(alice()), false);
        assert!(!state.is_space());
    }
}
