//! Gallery page of the room settings dialog (W6, task 6.11a). The page keeps the dialog state: it
//! opens the fixture's room, answers the loads with the fixture's data, selects the tab the
//! fixture shows, and applies the messages of the view to it. The commands and intents the state
//! queues are logged. Fixtures are plain `lattice_core::api` data; no network.

use iced::Element;
use lattice_core::api::rooms::{RoomsCmd, RoomsEvt, SecuritySettings};
use lattice_core::api::{Area, Command, ErrorKind, Event, RequestId};
use ui::app;
use ui::extensions::{ExtCtx, Extensions};
use ui::screens::call;
use ui::screens::extras;
use ui::screens::room_settings::{Intent, Message, Section, State, general};

use crate::fixtures::screens::room_settings as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `general` (the General tab, Alice may change the room), `general_loading`
/// (no answer yet), `general_no_power` (Carol, who may change nothing), `general_error` (a name
/// that could not be saved, restored), `general_load_failed` (the settings and the addresses could
/// not be loaded), `general_long` (a long name and topic, eight addresses), `security` (the
/// Security & Privacy tab), `roles` (the Roles & Permissions tab), `notifications` (the
/// Notifications tab), `bridges` (the Bridges placeholder), `advanced` (the room ID), `closed`
/// (no dialog open), and the settings of a space: `space_general` (its General tab, without the
/// URL previews), `space_visibility_public` (the Visibility tab of a public space, its preview
/// on) and `space_visibility_private` (invite only, no preview).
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
            "notifications",
            "bridges",
            "advanced",
            "closed",
            "space_general",
            "space_visibility_public",
            "space_visibility_private",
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
    let security = match fixture {
        "space_visibility_public" => fixtures::space_security(true),
        "space_visibility_private" => fixtures::space_security(false),
        _ => fixtures::security(),
    };
    if fixture != "closed" {
        state.open(fixtures::room_id(), Some(fixtures::user(own)), is_space);
        if fixture != "general_loading" {
            answer_loads(&mut state, own_level, answers, &security);
        }
    }
    match fixture {
        "security" => {
            let _ = state.update(Message::Select(Section::Security));
        }
        "space_visibility_public" | "space_visibility_private" => {
            let _ = state.update(Message::Select(Section::Visibility));
        }
        "roles" => {
            let _ = state.update(Message::Select(Section::Roles));
        }
        "notifications" => {
            let _ = state.update(Message::Select(Section::Notifications));
        }
        "bridges" => {
            let _ = state.update(Message::Select(Section::Bridges));
        }
        "advanced" => {
            let _ = state.update(Message::Select(Section::Advanced));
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
        ext: Extensions::new(),
        extras: extras::State,
        call: call::State,
        log: Vec::new(),
    };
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

/// Answers every load the dialog queued with the fixture's data (or with a failure, for
/// [`Answers::Failed`] on the General tab). `security` answers the security settings. The outbox
/// is taken: the loads are not logged.
fn answer_loads(state: &mut State, own_level: i64, answers: Answers, security: &SecuritySettings) {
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
                    settings: security.clone(),
                })
            }
            Command::Rooms(RoomsCmd::GetPermissions { request, .. }) => {
                Event::Rooms(RoomsEvt::Permissions {
                    request,
                    permissions: fixtures::permissions(own_level),
                })
            }
            Command::Rooms(RoomsCmd::GetRoomNotificationMode { request, .. }) => {
                Event::Rooms(RoomsEvt::RoomNotificationMode {
                    request,
                    mode: lattice_core::api::rooms::NotifyMode::Default,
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
    call: call::State,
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
            };
            self.log.push(line);
        }
    }
}

impl PageView for SettingsPage {
    fn view(&self) -> Element<'_, PageMsg> {
        let ctx = ExtCtx {
            extras: &self.extras,
            call: &self.call,
        };
        let element: Element<'_, app::Message> = self.state.view(&self.ext, &ctx);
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
}
