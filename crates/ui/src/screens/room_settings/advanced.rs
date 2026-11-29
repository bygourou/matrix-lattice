//! Room settings tab "Advanced" (6.11a, F32b): the internal room ID with a button that copies it,
//! the room version, the upgrade to the version the server recommends (behind a warning panel
//! that also says whether the members are invited to the new room), and the links to the room
//! this one replaces and to the room that replaced it.
//!
//! The room is read with [`RoomsCmd::GetAdvanced`] when the dialog opens. A failed upgrade keeps
//! the panel open and re-enables its buttons.

use crate::theme::fonts::text;
use iced::widget::text::Wrapping;
use iced::widget::{column, container, row};
use iced::{Color, Element, Length};
use lattice_core::api::rooms::{RoomAdvanced, RoomsCmd, RoomsEvt, ServerAcl};
use lattice_core::api::{Area, Command, Event, RequestId, RoomId};

use super::{Intent, Load, heading, labelled, line};
use crate::t;
use crate::theme::{self, Tokens};
use crate::widgets::{button, checkbox::checkbox};

/// Tab messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// Copy this text (the room ID) to the clipboard. Handled by the screen.
    Copy(String),
    /// Opens the warning panel of the upgrade.
    ShowUpgrade,
    /// Closes the warning panel without upgrading.
    CancelUpgrade,
    /// Whether the joined members are invited to the new room.
    SetInviteMembers(bool),
    /// Upgrades the room to the recommended version.
    Upgrade,
    /// Reads the room details again after a failed load.
    Retry,
    /// Opens another room (the one this room replaces, or the one that replaced it).
    OpenRoom(RoomId),
}

/// The Advanced tab: the room, its version data and the state of the upgrade.
#[derive(Debug)]
pub struct State {
    /// The room.
    room: RoomId,
    /// The version and upgrade state, as the core answered them.
    info: Load<RoomAdvanced>,
    /// The warning panel of the upgrade is open.
    confirming: bool,
    /// Invite the joined members to the new room. On by default.
    invite_members: bool,
    /// The upgrade request in flight.
    upgrading: Option<RequestId>,
    /// The last upgrade failed.
    upgrade_failed: bool,
}

impl State {
    /// A tab for `room`, not loaded yet.
    pub fn new(room: RoomId) -> Self {
        Self {
            room,
            info: Load::Idle,
            confirming: false,
            invite_members: true,
            upgrading: None,
            upgrade_failed: false,
        }
    }

    /// Queues the load of the room's version data.
    pub fn load(&mut self, out: &mut Vec<Command>) {
        let request = RequestId::next();
        self.info = Load::Loading(request);
        out.push(Command::Rooms(RoomsCmd::GetAdvanced {
            request,
            room: self.room.clone(),
        }));
    }

    /// Keeps the answers to this tab's requests. A finished upgrade asks the app to open the new
    /// room; a failed one re-enables the buttons.
    pub fn on_event(&mut self, event: &Event, intents: &mut Vec<Intent>) {
        match event {
            Event::Rooms(RoomsEvt::Advanced { request, info })
                if self.info.is_loading(*request) =>
            {
                self.info = Load::Loaded(info.clone());
            }
            Event::Rooms(RoomsEvt::RoomUpgraded { request, new, .. })
                if self.upgrading == Some(*request) =>
            {
                self.upgrading = None;
                self.confirming = false;
                intents.push(Intent::OpenRoom(new.clone()));
            }
            Event::Error {
                area: Area::Rooms,
                request: Some(request),
                ..
            } => {
                if self.info.is_loading(*request) {
                    self.info = Load::Failed;
                } else if self.upgrading == Some(*request) {
                    self.upgrading = None;
                    self.upgrade_failed = true;
                }
            }
            _ => {}
        }
    }

    /// Handles a message: copies and links become intents, the upgrade becomes a command.
    pub fn update(&mut self, message: Message, out: &mut Vec<Command>, intents: &mut Vec<Intent>) {
        match message {
            Message::Copy(text) => intents.push(Intent::Copy(text)),
            Message::OpenRoom(room) => intents.push(Intent::OpenRoom(room)),
            Message::ShowUpgrade => {
                if self.target().is_some() {
                    self.confirming = true;
                    self.upgrade_failed = false;
                }
            }
            Message::CancelUpgrade => {
                if self.upgrading.is_none() {
                    self.confirming = false;
                }
            }
            Message::SetInviteMembers(value) => self.invite_members = value,
            Message::Upgrade => self.start_upgrade(out),
            Message::Retry => {
                if matches!(self.info, Load::Failed) {
                    self.load(out);
                }
            }
        }
    }

    /// The version the upgrade goes to, when the room can be upgraded.
    fn target(&self) -> Option<&str> {
        self.info.loaded().and_then(upgrade_target)
    }

    /// Sends the upgrade, when its panel is open, the room can be upgraded and none is running.
    fn start_upgrade(&mut self, out: &mut Vec<Command>) {
        if !self.confirming || self.upgrading.is_some() {
            return;
        }
        let Some(version) = self.target().map(str::to_owned) else {
            return;
        };
        let request = RequestId::next();
        self.upgrading = Some(request);
        self.upgrade_failed = false;
        out.push(Command::Rooms(RoomsCmd::UpgradeRoom {
            request,
            room: self.room.clone(),
            version,
            invite_members: self.invite_members,
        }));
    }

    /// Renders the tab. `acl` is the room's server ACL, from the Bridges tab's answer; the Server
    /// ACL section is shown only when there is one.
    pub fn view<'a>(&'a self, acl: Option<&'a ServerAcl>) -> Element<'a, Message> {
        let tokens = theme::active();
        let mut items: Vec<Element<'_, Message>> = vec![
            heading(&tokens, t!("w6-room-settings-advanced-title")),
            line(
                &tokens,
                tokens.colors.text_secondary,
                t!("w6-room-settings-room-id"),
            ),
            row![
                text(self.room.as_str().to_owned())
                    .size(tokens.font.size_root)
                    .color(tokens.colors.text_primary)
                    .width(Length::Fill)
                    .wrapping(Wrapping::Glyph),
                button::secondary(&t!("w6-room-settings-copy"), Some(copy_message(&self.room))),
            ]
            .spacing(tokens.space.x2)
            .into(),
        ];

        match &self.info {
            Load::Idle | Load::Loading(_) => {
                items.push(line(
                    &tokens,
                    tokens.colors.text_secondary,
                    t!("w11-advanced-loading"),
                ));
            }
            Load::Failed => {
                items.push(line(
                    &tokens,
                    tokens.colors.text_critical_primary,
                    t!("w11-advanced-load-failed"),
                ));
                items.push(
                    button::secondary(&t!("w11-advanced-retry"), Some(Message::Retry)).into(),
                );
            }
            Load::Loaded(info) => {
                items.extend(self.loaded_view(&tokens, info));
            }
        }

        let mut acl_lines = acl_text(acl).into_iter();
        if let Some(title) = acl_lines.next() {
            items.push(heading(&tokens, title));
            items.extend(
                acl_lines.map(|content| line(&tokens, tokens.colors.text_primary, content)),
            );
        }

        column(items).spacing(tokens.space.x3).into()
    }

    /// The part of the tab that needs the loaded room: version, upgrade and links.
    fn loaded_view<'a>(
        &'a self,
        tokens: &Tokens,
        info: &'a RoomAdvanced,
    ) -> Vec<Element<'a, Message>> {
        let mut items: Vec<Element<'a, Message>> = Vec::new();
        let version = info
            .version
            .clone()
            .unwrap_or_else(|| t!("w11-advanced-version-unknown"));
        items.push(labelled(
            tokens,
            t!("w11-advanced-version-label"),
            text(version)
                .size(tokens.font.size_root)
                .color(tokens.colors.text_primary)
                .into(),
        ));

        if let Some(target) = upgrade_target(info) {
            if self.confirming {
                items.push(self.upgrade_panel(tokens, target));
            } else {
                items.push(
                    button::primary(
                        &t!("w11-advanced-upgrade-to", version = target),
                        Some(Message::ShowUpgrade),
                    )
                    .into(),
                );
            }
            if self.upgrade_failed {
                items.push(line(
                    tokens,
                    tokens.colors.text_critical_primary,
                    t!("w11-advanced-upgrade-failed"),
                ));
            }
        }

        if let Some(predecessor) = &info.predecessor {
            items.push(line(
                tokens,
                tokens.colors.text_secondary,
                t!("w11-advanced-predecessor"),
            ));
            items.push(
                button::link(
                    &t!("w11-advanced-predecessor-link"),
                    Some(Message::OpenRoom(predecessor.clone())),
                )
                .into(),
            );
        }
        if let Some(successor) = &info.successor {
            items.push(line(
                tokens,
                tokens.colors.text_secondary,
                t!("w11-advanced-successor"),
            ));
            if let Some(reason) = &successor.reason {
                items.push(line(
                    tokens,
                    tokens.colors.text_secondary,
                    t!("w11-advanced-successor-reason", reason = reason),
                ));
            }
            items.push(
                button::link(
                    &t!("w11-advanced-successor-link"),
                    Some(Message::OpenRoom(successor.room.clone())),
                )
                .into(),
            );
        }
        items
    }

    /// The warning panel of the upgrade to `version`.
    fn upgrade_panel(&self, tokens: &Tokens, version: &str) -> Element<'_, Message> {
        let idle = self.upgrading.is_none();
        let background: Color = tokens.colors.bg_subtle_secondary;
        let on_toggle = idle.then_some(Message::SetInviteMembers as fn(bool) -> Message);
        let panel = column![
            text(t!("w11-advanced-upgrade-title"))
                .size(tokens.font.size_heading_md)
                .color(tokens.colors.text_warning_primary),
            text(t!("w11-advanced-upgrade-warning", version = version))
                .size(tokens.font.size_body_sm)
                .color(tokens.colors.text_secondary),
            checkbox(
                t!("w11-advanced-invite-members"),
                self.invite_members,
                on_toggle,
            ),
            row![
                button::secondary(
                    &t!("w11-advanced-cancel"),
                    idle.then_some(Message::CancelUpgrade),
                ),
                button::primary(
                    &t!("w11-advanced-upgrade"),
                    idle.then_some(Message::Upgrade)
                ),
            ]
            .spacing(tokens.space.x2),
        ]
        .spacing(tokens.space.x3);
        container(panel)
            .width(Length::Fill)
            .padding(tokens.space.x4)
            .style(move |_| container::Style {
                background: Some(background.into()),
                ..container::Style::default()
            })
            .into()
    }
}

/// The message of the copy button of `room`.
fn copy_message(room: &RoomId) -> Message {
    Message::Copy(room.as_str().to_owned())
}

/// The version an upgrade goes to: the server's recommended one, when the room can be upgraded
/// and the server says which version it recommends.
fn upgrade_target(info: &RoomAdvanced) -> Option<&str> {
    if !info.can_upgrade {
        return None;
    }
    info.recommended_version.as_deref()
}

/// The lines of the Server ACL section, heading first: the allowed servers, the blocked ones, and
/// whether servers given as IP literals are allowed. Empty when the room has no server ACL.
fn acl_text(acl: Option<&ServerAcl>) -> Vec<String> {
    let Some(acl) = acl else {
        return Vec::new();
    };
    let mut lines = vec![t!("w11-room-acl-title"), t!("w11-room-acl-allow")];
    lines.extend(server_lines(&acl.allow));
    lines.push(t!("w11-room-acl-deny"));
    lines.extend(server_lines(&acl.deny));
    lines.push(if acl.allow_ip_literals {
        t!("w11-room-acl-ip-yes")
    } else {
        t!("w11-room-acl-ip-no")
    });
    lines
}

/// One line per server of a list, or the line "None" for an empty list.
fn server_lines(servers: &[String]) -> Vec<String> {
    if servers.is_empty() {
        vec![t!("w11-room-acl-none")]
    } else {
        servers.to_vec()
    }
}

#[cfg(test)]
mod tests {
    use lattice_core::api::ErrorKind;

    use super::super::{Message as ScreenMessage, State as ScreenState};
    use super::*;

    fn room() -> RoomId {
        RoomId::from("!room:lattice.test")
    }

    fn info(can_upgrade: bool, recommended: Option<&str>) -> RoomAdvanced {
        RoomAdvanced {
            room: room(),
            version: Some("10".to_owned()),
            recommended_version: recommended.map(str::to_owned),
            can_upgrade,
            predecessor: None,
            successor: None,
        }
    }

    /// A tab for the room whose load is answered with `info`.
    fn loaded(info: RoomAdvanced) -> State {
        let mut state = State::new(room());
        let mut out = Vec::new();
        state.load(&mut out);
        let request = match out.as_slice() {
            [Command::Rooms(RoomsCmd::GetAdvanced { request, .. })] => *request,
            other => panic!("expected GetAdvanced, got {other:?}"),
        };
        state.on_event(
            &Event::Rooms(RoomsEvt::Advanced { request, info }),
            &mut Vec::new(),
        );
        state
    }

    /// The request of the single command in `out`.
    fn request_of(out: &[Command]) -> RequestId {
        match out {
            [Command::Rooms(RoomsCmd::UpgradeRoom { request, .. })] => *request,
            other => panic!("expected one UpgradeRoom, got {other:?}"),
        }
    }

    /// Height of the room ID's text in a 220 px wide tab.
    fn id_height(id: &str) -> f32 {
        let state = State::new(RoomId::from(id));
        let mut sim = iced_test::simulator(container(state.view(None)).width(220.0));
        sim.find(id)
            .expect("the room ID is on screen")
            .bounds()
            .height
    }

    #[test]
    fn long_room_id_wraps_inside_a_narrow_tab() {
        // Without glyph wrapping the ID is one line, so it runs under the Copy button.
        let short = id_height("!room:lattice.test");
        let long =
            id_height("!d3GggCyS35yi3d3C3mtkskyPdjwpvrquah6S10c2gVYxxxxxxxxxxx:lattice.test");
        assert!(
            long > 1.5 * short,
            "long ID is {long} px high, one line is {short} px"
        );
    }

    #[test]
    fn copy_sends_the_room_id_as_an_intent() {
        let room = RoomId::from("!room:lattice.test");
        let mut state = ScreenState::default();
        state.open(room.clone(), None, false);

        let _ = state.update(ScreenMessage::Advanced(copy_message(&room)));

        assert_eq!(
            state.take_intents(),
            [Intent::Copy("!room:lattice.test".to_owned())]
        );
    }

    #[test]
    fn load_asks_for_the_room() {
        let mut state = State::new(room());
        let mut out = Vec::new();

        state.load(&mut out);

        assert!(matches!(
            out.as_slice(),
            [Command::Rooms(RoomsCmd::GetAdvanced { room: target, .. })] if *target == room()
        ));
        assert!(matches!(state.info, Load::Loading(_)));
    }

    #[test]
    fn answer_loads_the_info() {
        let state = loaded(info(false, None));

        assert_eq!(state.info.loaded(), Some(&info(false, None)));
    }

    #[test]
    fn failed_load_is_a_failed_tab() {
        let mut state = State::new(room());
        let mut out = Vec::new();
        state.load(&mut out);
        let request = match out.as_slice() {
            [Command::Rooms(RoomsCmd::GetAdvanced { request, .. })] => *request,
            other => panic!("expected GetAdvanced, got {other:?}"),
        };

        state.on_event(
            &Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::Forbidden,
            },
            &mut Vec::new(),
        );

        assert!(matches!(state.info, Load::Failed));
    }

    #[test]
    fn upgrade_needs_can_upgrade_and_a_recommended_version() {
        assert_eq!(upgrade_target(&info(true, Some("11"))), Some("11"));
        assert_eq!(upgrade_target(&info(false, Some("11"))), None);
        assert_eq!(upgrade_target(&info(true, None)), None);
    }

    #[test]
    fn upgrade_is_offered_only_when_loaded() {
        let state = State::new(room());

        assert_eq!(state.target(), None);
        assert_eq!(loaded(info(true, Some("11"))).target(), Some("11"));
    }

    #[test]
    fn show_then_upgrade_sends_upgrade_room_with_the_recommended_version() {
        let mut state = loaded(info(true, Some("11")));
        let mut out = Vec::new();
        let mut intents = Vec::new();

        state.update(Message::ShowUpgrade, &mut out, &mut intents);
        assert!(out.is_empty());
        assert!(state.confirming);

        state.update(Message::Upgrade, &mut out, &mut intents);
        assert!(matches!(
            out.as_slice(),
            [Command::Rooms(RoomsCmd::UpgradeRoom {
                room: target,
                version,
                invite_members: true,
                ..
            })] if *target == room() && version == "11"
        ));
        assert!(intents.is_empty());
    }

    #[test]
    fn unticked_invite_members_is_sent() {
        let mut state = loaded(info(true, Some("11")));
        let mut out = Vec::new();
        let mut intents = Vec::new();

        state.update(Message::SetInviteMembers(false), &mut out, &mut intents);
        state.update(Message::ShowUpgrade, &mut out, &mut intents);
        state.update(Message::Upgrade, &mut out, &mut intents);

        assert!(matches!(
            out.as_slice(),
            [Command::Rooms(RoomsCmd::UpgradeRoom {
                invite_members: false,
                ..
            })]
        ));
    }

    #[test]
    fn upgrade_without_the_panel_or_not_offered_sends_nothing() {
        let mut out = Vec::new();
        let mut intents = Vec::new();

        let mut offered = loaded(info(true, Some("11")));
        offered.update(Message::Upgrade, &mut out, &mut intents);
        assert!(out.is_empty());

        let mut refused = loaded(info(false, Some("11")));
        refused.update(Message::ShowUpgrade, &mut out, &mut intents);
        refused.update(Message::Upgrade, &mut out, &mut intents);
        assert!(out.is_empty());
        assert!(!refused.confirming);
    }

    #[test]
    fn cancel_closes_the_panel() {
        let mut state = loaded(info(true, Some("11")));
        let mut out = Vec::new();
        let mut intents = Vec::new();

        state.update(Message::ShowUpgrade, &mut out, &mut intents);
        state.update(Message::CancelUpgrade, &mut out, &mut intents);

        assert!(!state.confirming);
        assert!(out.is_empty());
    }

    #[test]
    fn upgrade_error_reenables_the_upgrade() {
        let mut state = loaded(info(true, Some("11")));
        let mut out = Vec::new();
        let mut intents = Vec::new();
        state.update(Message::ShowUpgrade, &mut out, &mut intents);
        state.update(Message::Upgrade, &mut out, &mut intents);
        let request = request_of(&out);
        out.clear();

        state.on_event(
            &Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::Forbidden,
            },
            &mut intents,
        );
        assert!(state.upgrading.is_none());
        assert!(state.upgrade_failed);
        assert!(state.confirming);

        state.update(Message::Upgrade, &mut out, &mut intents);
        assert!(matches!(
            out.as_slice(),
            [Command::Rooms(RoomsCmd::UpgradeRoom { .. })]
        ));
    }

    #[test]
    fn other_request_errors_are_ignored() {
        let mut state = loaded(info(true, Some("11")));
        let mut out = Vec::new();
        let mut intents = Vec::new();
        state.update(Message::ShowUpgrade, &mut out, &mut intents);
        state.update(Message::Upgrade, &mut out, &mut intents);
        let request = request_of(&out);

        let other = RequestId::next();
        assert_ne!(other, request);
        state.on_event(
            &Event::Error {
                area: Area::Rooms,
                request: Some(other),
                kind: ErrorKind::Forbidden,
            },
            &mut intents,
        );

        assert_eq!(state.upgrading, Some(request));
        assert!(!state.upgrade_failed);
    }

    #[test]
    fn upgraded_room_opens_the_new_room() {
        let mut state = loaded(info(true, Some("11")));
        let mut out = Vec::new();
        let mut intents = Vec::new();
        state.update(Message::ShowUpgrade, &mut out, &mut intents);
        state.update(Message::Upgrade, &mut out, &mut intents);
        let request = request_of(&out);
        let new = RoomId::from("!new:lattice.test");

        state.on_event(
            &Event::Rooms(RoomsEvt::RoomUpgraded {
                request,
                old: room(),
                new: new.clone(),
            }),
            &mut intents,
        );

        assert_eq!(intents, [Intent::OpenRoom(new)]);
        assert!(!state.confirming);
        assert!(state.upgrading.is_none());
    }

    #[test]
    fn links_are_intents() {
        let mut state = loaded(info(false, None));
        let mut out = Vec::new();
        let mut intents = Vec::new();
        let other = RoomId::from("!old:lattice.test");

        state.update(Message::OpenRoom(other.clone()), &mut out, &mut intents);

        assert_eq!(intents, [Intent::OpenRoom(other)]);
        assert!(out.is_empty());
    }

    #[test]
    fn second_upgrade_while_in_flight_is_refused() {
        let mut state = loaded(info(true, Some("11")));
        let mut out = Vec::new();
        let mut intents = Vec::new();
        state.update(Message::ShowUpgrade, &mut out, &mut intents);
        state.update(Message::Upgrade, &mut out, &mut intents);
        let first = request_of(&out);
        out.clear();

        state.update(Message::Upgrade, &mut out, &mut intents);

        assert!(out.is_empty());
        assert_eq!(state.upgrading, Some(first));
    }

    #[test]
    fn cancel_while_in_flight_is_refused() {
        let mut state = loaded(info(true, Some("11")));
        let mut out = Vec::new();
        let mut intents = Vec::new();
        state.update(Message::ShowUpgrade, &mut out, &mut intents);
        state.update(Message::Upgrade, &mut out, &mut intents);

        state.update(Message::CancelUpgrade, &mut out, &mut intents);

        assert!(state.confirming);
        assert!(state.upgrading.is_some());
    }

    #[test]
    fn advanced_shows_acl_when_present() {
        let acl = ServerAcl {
            allow: vec!["*".to_owned()],
            deny: vec!["evil.example".to_owned(), "*.spam.example".to_owned()],
            allow_ip_literals: false,
        };

        assert!(acl_text(None).is_empty());
        let lines = acl_text(Some(&acl));
        assert_eq!(lines.first().map(String::as_str), Some("Server ACL"));
        assert!(lines.contains(&"*".to_owned()), "{lines:?}");
        assert!(lines.contains(&"evil.example".to_owned()), "{lines:?}");
        assert!(lines.contains(&"*.spam.example".to_owned()), "{lines:?}");
        assert!(
            lines.contains(&"Servers given by IP address are blocked.".to_owned()),
            "{lines:?}"
        );
    }

    #[test]
    fn empty_acl_lists_say_none() {
        let acl = ServerAcl {
            allow: Vec::new(),
            deny: Vec::new(),
            allow_ip_literals: true,
        };

        let lines = acl_text(Some(&acl));

        assert_eq!(
            lines.iter().filter(|line| *line == "None").count(),
            2,
            "{lines:?}"
        );
        assert!(lines.contains(&"Servers given by IP address are allowed.".to_owned()));
    }

    #[test]
    fn retry_reads_the_room_again_after_a_failed_load() {
        let mut state = State::new(room());
        let mut out = Vec::new();
        state.load(&mut out);
        let request = match out.as_slice() {
            [Command::Rooms(RoomsCmd::GetAdvanced { request, .. })] => *request,
            other => panic!("expected GetAdvanced, got {other:?}"),
        };
        state.on_event(
            &Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::Forbidden,
            },
            &mut Vec::new(),
        );
        out.clear();

        state.update(Message::Retry, &mut out, &mut Vec::new());

        assert!(matches!(
            out.as_slice(),
            [Command::Rooms(RoomsCmd::GetAdvanced { .. })]
        ));
        assert!(matches!(state.info, Load::Loading(_)));
    }
}
