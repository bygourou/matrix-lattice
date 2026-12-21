//! Gallery page of the composed app (W11): the real `ui::app::App` in the shell, with the space
//! bar, the room list, the open room (timeline and composer) and the right panel, as the app draws
//! them. The `shell` page draws placeholders instead, so the cross-panel bugs show only here. The
//! page feeds the app the state of a signed-in session through the messages the app takes: core
//! events, list diffs, and the row click of the room list. The commands the app sends go to a core
//! channel nothing answers. Fixtures are plain `lattice_core::api` data; no network.

use iced::Element;
use lattice_core::api::calls::CallIntent;
use lattice_core::api::rooms::Membership;
use lattice_core::api::{CoreEndpoint, CoreHandle, CryptoEvt, Event, ListDiff, RequestId, RoomId};
use lattice_core::api::{ExtrasEvt, RoomsEvt, SessionEvt};
use ui::app::accounts::AccountKey;
use ui::app::{App, Message, Screen};
use ui::screens::call::CallMessage;
use ui::screens::room_list::Message as RoomListMessage;
use ui::screens::shell::Message as ShellMessage;

use crate::fixtures::extras as extras_fixtures;
use crate::fixtures::screens::{
    auth, right_panel, room, room_list, shell as shell_fixtures, spaces,
};
use crate::registry::{Page, PageMsg, PageView};

/// The display name of the signed-in user, in the user menu.
const OWN_NAME: &str = "Alice Martin";

/// The page, with fixtures `default` (the shell: spaces, room list, the joined room open with its
/// timeline and composer), `right_panel` (the same, with the right panel open on room info),
/// `settings` (the same, with the user settings dialog open) and `call_lobby` (the same, with the
/// pre-join call lobby of the open room, as the app's room pane draws it). The fixtures `glass`, `oled` and
/// `tokyo-night` are the same shell with that bundled theme applied through the Themes mod, as
/// the app applies it (its tokens stacked over the appearance, with its backdrop behind the shell).
pub fn page() -> Page {
    Page {
        name: "app",
        fixtures: &[
            "default",
            "right_panel",
            "settings",
            "call_lobby",
            "glass",
            "oled",
            "tokyo-night",
        ],
        build,
    }
}

/// The bundled theme a fixture applies, by its stored ID, `None` for a fixture without a theme.
fn applied_theme(fixture: &str) -> Option<&'static str> {
    match fixture {
        "glass" => Some("bundled:vibrant-glass"),
        "oled" => Some("bundled:oled"),
        "tokyo-night" => Some("bundled:tokyo-night"),
        _ => None,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    build_in(fixture, crate::harness::viewport())
}

/// [`build`] in a window `window` big: the side panes fit it.
fn build_in(fixture: &str, window: iced::Size) -> Box<dyn PageView> {
    // Building the app writes the process-wide streamer flag (its updates sync it), so the build
    // holds the render lock too: no render of another test sees the flag mid-way.
    let _serial = crate::harness::serial();
    let (handle, endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    app.screen = Screen::Shell;
    // The window the shot is taken in (`--size`), so window-relative layout (the settings
    // dialog) is drawn as in a real window of that size.
    let _ = app.update(Message::WindowResized(window, false));
    // The session: the account, its display name, the sync and the crypto state.
    let _ = app.update(Message::Core(
        AccountKey::FIRST,
        Event::Session(SessionEvt::Restored {
            request: RequestId::next(),
            account: auth::account(),
        }),
    ));
    let _ = app.update(Message::Core(
        AccountKey::FIRST,
        Event::Session(SessionEvt::OwnProfile {
            request: RequestId::next(),
            display_name: Some(OWN_NAME.to_owned()),
            avatar: None,
        }),
    ));
    let _ = app.update(Message::Core(
        AccountKey::FIRST,
        Event::Rooms(RoomsEvt::SyncState(shell_fixtures::sync(fixture))),
    ));
    let _ = app.update(Message::Core(
        AccountKey::FIRST,
        Event::Crypto(CryptoEvt::Status(shell_fixtures::crypto(fixture))),
    ));
    // The features, as the core answers them: until this answer the app hides the names (the
    // streamer mode is assumed on), so it is always delivered. The default mods are on, and the
    // Themes feature too when the fixture applies a bundled theme.
    let mut enabled = extras_fixtures::default_on();
    if applied_theme(fixture).is_some() {
        enabled.extend(extras_fixtures::themes_on());
    }
    let enabled = enabled.into_iter().collect();
    let _ = app.update(Message::Core(
        AccountKey::FIRST,
        Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled,
        }),
    ));
    // The Themes mod, when the fixture applies a bundled theme: the list with the theme enabled.
    // The app then stacks it over its tokens and draws its backdrop.
    if let Some(theme) = applied_theme(fixture) {
        let _ = app.update(Message::Core(
            AccountKey::FIRST,
            Event::Extras(ExtrasEvt::Themes {
                request: None,
                themes: extras_fixtures::bundled_theme_on(theme),
            }),
        ));
    }
    // The lists: the space bar, then the room list, which also lists the room that is open.
    app.spaces.on_spaces(ListDiff::Reset(spaces::spaces(false)));
    // The fixture's invite to "Design review" is the room the page opens: the list shows it once.
    let mut rooms = room_list::rooms("default");
    rooms.retain(|room| room.membership != Membership::Invited);
    rooms.push(room::joined_room());
    let _ = app.room_list.on_diff(ListDiff::Reset(rooms));
    // The row click of the room list: the app opens the room and gives the right panel its summary.
    let _ = app.update(Message::RoomList(RoomListMessage::Open(RoomId::from(
        room::ROOM_ID,
    ))));
    let _ = app.room.on_diff(ListDiff::Reset(room::timeline()));
    let _ = app.update(Message::MembersDiff(
        RoomId::from(room::ROOM_ID),
        ListDiff::Reset(right_panel::members()),
    ));
    match fixture {
        "right_panel" => {
            let _ = app.update(Message::Shell(ShellMessage::ToggleRightPanel));
        }
        "settings" => {
            let _ = app.update(Message::Shell(ShellMessage::OpenSettings));
        }
        "call_lobby" => {
            let _ = app.update(Message::CallView(
                RoomId::from(room::ROOM_ID),
                CallMessage::OpenLobby(CallIntent::Audio),
            ));
        }
        _ => {}
    }
    Box::new(AppPage {
        app,
        // Kept alive, so that the commands of the app are queued, not refused.
        _endpoint: endpoint,
    })
}

/// The page: the composed app. Its own messages are the app's messages.
struct AppPage {
    app: App,
    _endpoint: CoreEndpoint,
}

impl PageView for AppPage {
    fn view(&self) -> Element<'_, PageMsg> {
        self.app.view().map(PageMsg::new)
    }

    /// Applies an app message. The task it returns is not run (the gallery has no runtime).
    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        let _ = self.app.update(message.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness;

    /// The last message of the timeline fixture: the bottom of the room view.
    const BODY: &str = "Will do. Anything else for the review?";

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript_capped(page.as_mut(), None, 0).expect("dump")
    }

    /// [`dump`] in a window `window` big.
    fn dump_in(fixture: &str, window: iced::Size) -> String {
        let mut page = build_in(fixture, window);
        harness::transcript_in(page.as_mut(), window).expect("dump")
    }

    #[test]
    fn every_fixture_renders() {
        for fixture in page().fixtures {
            let out = dump(fixture);
            assert!(
                out.contains("Team Lattice"),
                "{fixture} has no room list:\n{out}"
            );
            assert!(
                out.contains(room::ROOM_NAME),
                "{fixture} has no open room:\n{out}"
            );
            assert!(out.contains(BODY), "{fixture} has no timeline:\n{out}");
        }
    }

    /// Text only the room info page of the right panel draws. ("Room info" itself is also the
    /// label of the header button, drawn with the panel closed.)
    const ROOM_INFO_ONLY: &str = "Pinned messages";

    /// Text only the user settings dialog draws: the sections of the closed shell do not show it.
    const SETTINGS_ONLY: &str = "Voice & Video";

    #[test]
    fn default_has_the_right_panel_closed() {
        let out = dump("default");
        assert!(!out.contains(ROOM_INFO_ONLY), "{out}");
        assert!(!out.contains(SETTINGS_ONLY), "{out}");
    }

    #[test]
    fn right_panel_shows_room_info() {
        // At the default 800 px the shell gives the panel's room to the room pane, so this fixture
        // is drawn in a wider window, where the panel fits.
        let out = dump_in("right_panel", iced::Size::new(1200.0, 800.0));
        assert!(out.contains("Room info"), "{out}");
        assert!(out.contains(ROOM_INFO_ONLY), "{out}");
    }

    #[test]
    fn settings_opens_the_user_settings() {
        let out = dump("settings");
        assert!(out.contains(SETTINGS_ONLY), "{out}");
        assert!(out.contains("Deactivate account"), "{out}");
    }
}
