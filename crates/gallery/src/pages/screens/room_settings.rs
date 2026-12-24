//! Gallery page of the room settings dialog (W6, task 6.11a). The page keeps the dialog state: it
//! opens the fixture's room, answers the loads with the fixture's data, selects the tab the
//! fixture shows, and applies the messages of the view to it. The commands and intents the state
//! queues are logged. Fixtures are plain `core_api` data; no network.

use core_api::extras::{NotificationSound, NotificationSoundSettings, RoomNotificationSound};
use core_api::rooms::{
    BannedMember, RoomAdvanced, RoomModeration, RoomsCmd, RoomsEvt, SecuritySettings,
};
use core_api::{Area, Command, ErrorKind, Event, ExtrasEvt, FeatureId, RequestId};
use iced::Element;
use ui::app;
use ui::extensions::{ExtCtx, Extensions};
use ui::screens::extras;
use ui::screens::room_settings::{Intent, Message, Section, State, advanced, general};

use crate::fixtures::screens::room_settings as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `general` (the General tab, Alice may change the room), `general_loading`
/// (no answer yet), `general_no_power` (Carol, who may change nothing), `general_error` (a name
/// that could not be saved, restored), `general_load_failed` (the settings and the addresses could
/// not be loaded), `general_long` (a long name and topic, eight addresses), `security` (the
/// Security & Privacy tab), `roles` (the Roles & Permissions tab), `roles_banned` (the same, with
/// two banned users, Alice may unban them), `roles_banned_no_unban` (the same, the banned users
/// listed without the Unban button), `notifications` (the Notifications tab), `bridges` (the two
/// bridges of the room), `bridges_empty` (no bridge), `advanced` (the room ID, a room on the
/// recommended version), `advanced_acl` (the same, with a server ACL),
/// `advanced_upgradable` (a room on version 10, upgradable to 11), `advanced_upgrade_confirm`
/// (the same, with the upgrade warning open), `advanced_replaced` (a room that replaces an earlier
/// one, with the link to it), `closed` (no dialog open), and the settings of a space:
/// `space_general` (its General tab, without the URL previews), `space_visibility_public` (the
/// Visibility tab of a public space, its preview on) and `space_visibility_private` (invite only,
/// no preview).
pub fn page() -> Page {
    Page {
        name: "room_settings",
        fixtures: &[
            "general",
            "general_loading",
            "general_no_power",
            "general_error",
            "general_load_failed",
            "general_long",
            "security",
            "roles",
            "roles_banned",
            "roles_banned_no_unban",
            "notifications",
            "bridges",
            "bridges_empty",
            "advanced",
            "advanced_acl",
            "advanced_upgradable",
            "advanced_upgrade_confirm",
            "advanced_replaced",
            "closed",
            "space_general",
            "space_visibility_public",
            "space_visibility_private",
            "space_roles_none",
            "notifications_sound",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut state = State::default();
    let (own, own_level) = match fixture {
        "general_no_power" => (fixtures::CAROL, 0),
        _ => (fixtures::ALICE, 100),
    };
    let answers = match fixture {
        "general_load_failed" => Answers::Failed,
        "general_long" => Answers::Long,
        _ => Answers::Normal,
    };
    let is_space = fixture.starts_with("space_");
    let data = Data {
        security: match fixture {
            "space_visibility_public" => fixtures::space_security(true),
            "space_visibility_private" => fixtures::space_security(false),
            _ => fixtures::security(),
        },
        advanced: match fixture {
            "advanced_upgradable" | "advanced_upgrade_confirm" => fixtures::advanced_upgradable(),
            "advanced_replaced" => fixtures::advanced_replaced(),
            _ => fixtures::advanced_current(),
        },
        banned: fixtures::banned(),
        can_unban: fixture != "roles_banned_no_unban",
        no_privileged: fixture == "space_roles_none",
        moderation: match fixture {
            "bridges" => fixtures::moderation_bridges(),
            "advanced_acl" => fixtures::moderation_acl(),
            _ => fixtures::moderation_empty(),
        },
    };
    if fixture != "closed" {
        state.open(fixtures::room_id(), Some(fixtures::user(own)), is_space);
        if fixture != "general_loading" {
            answer_loads(&mut state, own_level, answers, &data);
        }
    }
    match fixture {
        "security" => {
            let _ = state.update(Message::Select(Section::Security));
        }
        "space_visibility_public" | "space_visibility_private" => {
            let _ = state.update(Message::Select(Section::Visibility));
        }
        "roles" | "roles_banned" | "roles_banned_no_unban" | "space_roles_none" => {
            let _ = state.update(Message::Select(Section::Roles));
        }
        "notifications" | "notifications_sound" => {
            let _ = state.update(Message::Select(Section::Notifications));
        }
        "bridges" | "bridges_empty" => {
            let _ = state.update(Message::Select(Section::Bridges));
        }
        "advanced" | "advanced_acl" | "advanced_upgradable" | "advanced_replaced" => {
            let _ = state.update(Message::Select(Section::Advanced));
        }
        "advanced_upgrade_confirm" => {
            let _ = state.update(Message::Select(Section::Advanced));
            let _ = state.update(Message::Advanced(advanced::Message::ShowUpgrade));
        }
        "general_error" => {
            let _ = state.update(Message::General(general::Message::Name(
                "Renamed room".to_owned(),
            )));
            let _ = state.update(Message::General(general::Message::SaveName));
            let request = find_request(&mut state, |command| match command {
                Command::Rooms(RoomsCmd::SetRoomName { request, .. }) => Some(*request),
                _ => None,
            });
            if let Some(request) = request {
                state.on_event(&Event::Error {
                    area: Area::Rooms,
                    request: Some(request),
                    kind: ErrorKind::Forbidden,
                });
            }
        }
        _ => {}
    }
    let mut page = SettingsPage {
        state,
        ext: ui::extensions::new(),
        extras: extras::State::default(),
        log: Vec::new(),
    };
    if fixture == "notifications_sound" {
        page.extras.on_event(&Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled: vec![FeatureId::CustomNotificationSounds],
        }));
        page.extras
            .on_event(&Event::Extras(ExtrasEvt::NotificationSounds {
                request: None,
                settings: NotificationSoundSettings {
                    enabled: true,
                    volume: 100,
                    default: None,
                    mention: None,
                    rooms: vec![RoomNotificationSound {
                        room: fixtures::room_id(),
                        sound: NotificationSound {
                            name: "room.wav".to_owned(),
                            path: std::path::PathBuf::from("/fixtures/room.wav"),
                        },
                    }],
                },
            }));
    }
    page.drain();
    Box::new(page)
}

/// What the loads of the General tab are answered with.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Answers {
    /// The fixture's data.
    Normal,
    /// The settings and the addresses fail to load.
    Failed,
    /// The long settings and the eight addresses.
    Long,
}

/// The data the loads of the tabs are answered with.
struct Data {
    /// The security settings of the room.
    security: SecuritySettings,
    /// The version and upgrade state of the room.
    advanced: RoomAdvanced,
    /// The banned users of the room.
    banned: Vec<BannedMember>,
    /// Whether our level allows to unban them.
    can_unban: bool,
    /// The bridges and the server ACL of the room.
    moderation: RoomModeration,
    /// No user has a power level of their own: the Roles tab says so.
    no_privileged: bool,
}

/// Answers every load the dialog queued with the fixture's data (or with a failure, for
/// [`Answers::Failed`] on the General tab). The outbox is taken: the loads are not logged.
fn answer_loads(state: &mut State, own_level: i64, answers: Answers, data: &Data) {
    for command in state.take_outbox() {
        let event = match command {
            Command::Rooms(RoomsCmd::GetRoomSettings { request, .. })
                if answers == Answers::Failed =>
            {
                failure(request)
            }
            Command::Rooms(RoomsCmd::GetAliases { request, .. }) if answers == Answers::Failed => {
                failure(request)
            }
            Command::Rooms(RoomsCmd::GetRoomSettings { request, .. }) => {
                Event::Rooms(RoomsEvt::RoomSettings {
                    request,
                    settings: match answers {
                        Answers::Long => fixtures::settings_long(),
                        _ => fixtures::settings(),
                    },
                })
            }
            Command::Rooms(RoomsCmd::GetAliases { request, .. }) => {
                Event::Rooms(RoomsEvt::Aliases {
                    request,
                    aliases: match answers {
                        Answers::Long => fixtures::aliases_long(),
                        _ => fixtures::aliases(),
                    },
                })
            }
            Command::Rooms(RoomsCmd::GetSecuritySettings { request, .. }) => {
                Event::Rooms(RoomsEvt::SecuritySettings {
                    request,
                    settings: data.security.clone(),
                })
            }
            Command::Rooms(RoomsCmd::GetAdvanced { request, .. }) => {
                Event::Rooms(RoomsEvt::Advanced {
                    request,
                    info: data.advanced.clone(),
                })
            }
            Command::Rooms(RoomsCmd::GetBanned { request, room }) => {
                Event::Rooms(RoomsEvt::Banned {
                    request,
                    room,
                    banned: data.banned.clone(),
                    can_unban: data.can_unban,
                })
            }
            Command::Rooms(RoomsCmd::GetModeration { request, .. }) => {
                Event::Rooms(RoomsEvt::Moderation {
                    request,
                    info: data.moderation.clone(),
                })
            }
            Command::Rooms(RoomsCmd::GetPermissions { request, .. }) => {
                Event::Rooms(RoomsEvt::Permissions {
                    request,
                    permissions: if data.no_privileged {
                        fixtures::permissions_without_users(own_level)
                    } else {
                        fixtures::permissions(own_level)
                    },
                })
            }
            Command::Rooms(RoomsCmd::GetRoomNotificationMode { request, .. }) => {
                Event::Rooms(RoomsEvt::RoomNotificationMode {
                    request,
                    mode: core_api::rooms::NotifyMode::Default,
                })
            }
            _ => continue,
        };
        state.on_event(&event);
    }
}

/// The error the core answers a load with when the server refuses it.
fn failure(request: RequestId) -> Event {
    Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: ErrorKind::Forbidden,
    }
}

/// The first request of the outbox that `pick` finds. The outbox is taken: the fixture's
/// commands are not logged.
fn find_request(
    state: &mut State,
    pick: impl Fn(&Command) -> Option<RequestId>,
) -> Option<RequestId> {
    state.take_outbox().iter().find_map(pick)
}

/// The page: the dialog state, and the log of the commands and intents it queues.
struct SettingsPage {
    state: State,
    ext: Extensions,
    extras: extras::State,
    /// Commands and intents queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl SettingsPage {
    /// Moves the commands and intents of the state to the log.
    fn drain(&mut self) {
        for command in self.state.take_outbox() {
            self.log.push(format!("cmd: {command:?}"));
        }
        for intent in self.state.take_intents() {
            let line = match intent {
                Intent::PickAvatar(room) => format!("intent: pick avatar {}", room.as_str()),
                Intent::Copy(text) => format!("intent: copy {text}"),
                Intent::OpenRoom(room) => format!("intent: open {}", room.as_str()),
            };
            self.log.push(line);
        }
    }
}

impl PageView for SettingsPage {
    fn view(&self) -> Element<'_, PageMsg> {
        let ctx = ExtCtx::new(&self.extras);
        let element: Element<'_, app::Message> =
            self.state.view(&self.ext, &ctx).map(app::Message::from);
        element.map(PageMsg::new)
    }

    /// Applies one of the dialog's messages and logs it. The task it returns is not run (the
    /// gallery has no runtime).
    fn update(&mut self, msg: &PageMsg) {
        let Some(app::Message::RoomSettings(message)) = msg.downcast::<app::Message>() else {
            return;
        };
        self.log.push(format!("room settings: {message:?}"));
        let _ = self.state.update(message.clone());
        self.drain();
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness;
    use core_api::{RoomId, UserId};
    use ui::screens::room_settings::roles;

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript(page.as_mut(), None).expect("dump")
    }

    #[test]
    fn every_fixture_renders() {
        for fixture in page().fixtures {
            let out = dump(fixture);
            assert!(!out.is_empty(), "{fixture} drew nothing");
        }
    }

    #[test]
    fn general_lists_the_tabs_and_the_room_name() {
        let out = dump("general");
        assert!(out.contains("General"), "{out}");
        assert!(out.contains("Security & Privacy"), "{out}");
        assert!(out.contains("Advanced"), "{out}");
        assert!(out.contains(fixtures::ROOM_NAME), "{out}");
    }

    #[test]
    fn general_load_failed_shows_the_failure_not_the_room() {
        let out = dump("general_load_failed");
        assert!(!out.contains(fixtures::ROOM_NAME), "{out}");
    }

    #[test]
    fn general_long_shows_every_address() {
        let out = dump("general_long");
        assert!(
            out.contains("#lattice-design-announcements:matrix.test"),
            "{out}"
        );
    }

    #[test]
    fn security_shows_the_encryption_state() {
        let out = dump("security");
        assert!(out.contains("End-to-end encryption is on"), "{out}");
    }

    #[test]
    fn advanced_shows_the_room_id() {
        let out = dump("advanced");
        assert!(out.contains(fixtures::ROOM_ID), "{out}");
    }

    #[test]
    fn closed_dialog_draws_no_tab() {
        let out = dump("closed");
        assert!(!out.contains("Security & Privacy"), "{out}");
    }

    #[test]
    fn space_general_shows_no_url_previews_and_no_room_tabs() {
        let out = dump("space_general");
        assert!(out.contains("Visibility"), "{out}");
        assert!(out.contains("Roles & Permissions"), "{out}");
        assert!(!out.contains("Security & Privacy"), "{out}");
        assert!(!out.contains("Show previews of links"), "{out}");
    }

    // The dump has no text of the radio and toggle labels (as for the Security tab), so the
    // preview is told by its description line.
    #[test]
    fn space_visibility_public_shows_the_preview() {
        let out = dump("space_visibility_public");
        assert!(
            out.contains("Allow people to preview your space before they join."),
            "{out}"
        );
    }

    #[test]
    fn space_visibility_private_hides_the_preview() {
        let out = dump("space_visibility_private");
        assert!(out.contains("Access"), "{out}");
        assert!(
            !out.contains("Allow people to preview your space before they join."),
            "{out}"
        );
    }

    #[test]
    fn bridges_lists_each_bridge_with_its_details() {
        let out = dump("bridges");
        assert!(out.contains("This room is bridging messages"), "{out}");
        assert!(out.contains("Telegram"), "{out}");
        assert!(out.contains("Channel: #design"), "{out}");
        assert!(out.contains("Workspace: Lattice team"), "{out}");
        assert!(out.contains("Bridged by @telegrambot:matrix.test"), "{out}");
        assert!(out.contains("Set up by @bob:lattice.test"), "{out}");
        assert!(out.contains("irc"), "{out}");
        assert!(
            out.contains("Channel: #lattice-design:irc.example"),
            "{out}"
        );
    }

    #[test]
    fn bridges_empty_says_no_bridge() {
        let out = dump("bridges_empty");
        assert!(
            out.contains("No bridges are connected to this room."),
            "{out}"
        );
        assert!(!out.contains("Channel:"), "{out}");
    }

    #[test]
    fn advanced_acl_shows_the_server_acl() {
        let out = dump("advanced_acl");
        assert!(out.contains("Server ACL"), "{out}");
        assert!(out.contains("evil.example"), "{out}");
        assert!(out.contains("*.spam.example"), "{out}");
        assert!(
            out.contains("Servers given by IP address are blocked."),
            "{out}"
        );
    }

    #[test]
    fn advanced_without_acl_hides_the_section() {
        let out = dump("advanced");
        assert!(!out.contains("Server ACL"), "{out}");
    }

    #[test]
    fn advanced_upgradable_offers_the_upgrade() {
        let out = dump("advanced_upgradable");
        assert!(out.contains("Upgrade to version"), "{out}");
        assert!(!out.contains("Upgrade this room"), "{out}");
    }

    #[test]
    fn advanced_current_offers_no_upgrade() {
        let out = dump("advanced");
        assert!(!out.contains("Upgrade to version"), "{out}");
    }

    #[test]
    fn advanced_upgrade_confirm_shows_the_warning() {
        let out = dump("advanced_upgrade_confirm");
        assert!(out.contains("Upgrade this room"), "{out}");
        assert!(out.contains("Invite the members to the new room"), "{out}");
    }

    #[test]
    fn advanced_replaced_links_to_the_predecessor() {
        let out = dump("advanced_replaced");
        assert!(out.contains("This room replaces an earlier room."), "{out}");
        assert!(out.contains("Go to the earlier room"), "{out}");
    }

    #[test]
    fn advanced_replaced_link_opens_the_predecessor() {
        let mut page = build("advanced_replaced");
        let _ = page.take_log();
        page.update(&PageMsg::new(app::Message::RoomSettings(
            Message::Advanced(advanced::Message::OpenRoom(RoomId::from(
                fixtures::PREDECESSOR_ID,
            ))),
        )));
        let log = page.take_log();
        assert!(
            log.iter()
                .any(|line| line == "intent: open !design-v10:lattice.test"),
            "{log:?}"
        );
    }

    #[test]
    fn space_roles_none_says_no_one_has_privileges_in_this_space() {
        let out = dump("space_roles_none");
        assert!(
            out.contains("No users have specific privileges in this space"),
            "{out}"
        );
        assert!(!out.contains("in this room"), "{out}");
    }

    #[test]
    fn roles_banned_lists_the_banned_users_with_unban() {
        let out = dump("roles_banned");
        assert!(out.contains("Banned users"), "{out}");
        assert!(out.contains("Spam Bot"), "{out}");
        assert!(
            out.contains("Posting invite links to unrelated rooms"),
            "{out}"
        );
        assert!(out.contains("Unban"), "{out}");
    }

    #[test]
    fn roles_banned_sits_between_privileged_users_and_permissions() {
        // The tab label "Roles & Permissions" comes first in the dump: search from the privileged
        // users heading on.
        let out = dump("roles_banned");
        let privileged = out.find("Privileged Users").expect("privileged heading");
        let banned = out.find("Banned users").expect("banned heading");
        let permissions = privileged
            + out[privileged..]
                .find("Permissions")
                .expect("permissions heading");
        assert!(privileged < banned && banned < permissions, "{out}");
    }

    #[test]
    fn roles_banned_no_unban_hides_the_unban_button() {
        let out = dump("roles_banned_no_unban");
        assert!(out.contains("Banned users"), "{out}");
        assert!(out.contains("Spam Bot"), "{out}");
        assert!(!out.contains("Unban"), "{out}");
    }

    #[test]
    fn unban_queues_unban_user() {
        let mut page = build("roles_banned");
        let _ = page.take_log();
        let spammer = UserId::from("@spam:matrix.test");
        page.update(&PageMsg::new(app::Message::RoomSettings(Message::Roles(
            roles::Message::Unban(spammer),
        ))));
        let log = page.take_log();
        assert!(log.iter().any(|line| line.contains("UnbanUser")), "{log:?}");
    }
}
