//! Gallery page of the shell (W6, task 6.2). The page keeps the screen state: the shell
//! messages (splitter drags, toggles, toast dismissals) are applied to it, and the commands
//! and intents the screen queues are logged. The panes are placeholders: the room list and
//! the room have their own pages. Fixtures are plain `lattice_core::api` data; no network.

use iced::Element;
use iced::widget::text;
use lattice_core::api::{
    CryptoEvt, Event, RequestId, RoomsEvt, SessionEvt, SettingLevel, SettingsEvt,
};
use ui::app;
use ui::app::accounts::AccountSummary;
use ui::screens::shell::{AccountsMenu, Message, Panes, State};
use ui::widgets::toast::{self, Toast};

use crate::fixtures::screens::shell as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The gallery's own user, in the user menu.
const OWN_USER: &str = "@em:example.org";
/// The gallery's own display name, in the user menu.
const OWN_NAME: &str = "Em";

/// The page, with fixtures `default` (running, every crypto step done), `offline` (the sync
/// is offline), `error` (the sync failed), `stalled` (the server stopped answering: same bar),
/// `connecting` (waiting for the first answer: no bar), `verify` (this device is not verified), `recovery`
/// (recovery is not set up), `right_panel_open` (the right panel is open), `toasts` (three
/// toasts), `user_menu_open` (the user menu is open) and `user_menu_accounts` (the user menu open
/// over three accounts: the one shown, one with unread messages, one with a highlight; "Add account"
/// offered).
pub fn page() -> Page {
    Page {
        name: "shell",
        fixtures: &[
            "default",
            "offline",
            "error",
            "stalled",
            "connecting",
            "verify",
            "recovery",
            "right_panel_open",
            "toasts",
            "user_menu_open",
            "user_menu_accounts",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut state = State::default();
    state.init();
    // The fixture is already loaded: the first queries are not logged.
    let _ = state.take_outbox();
    state.on_event(&Event::Rooms(RoomsEvt::SyncState(fixtures::sync(fixture))));
    state.on_event(&Event::Crypto(CryptoEvt::Status(fixtures::crypto(fixture))));
    // A restored session whose "Verify this device" was never snoozed: the banner decides.
    let account = crate::fixtures::screens::auth::account();
    let snooze_key = format!("lattice_verify_device_later.{}", account.device_id.as_str());
    state.on_event(&Event::Session(SessionEvt::Restored {
        request: RequestId::next(),
        account,
    }));
    state.on_event(&Event::Settings(SettingsEvt::Value {
        request: RequestId::next(),
        key: snooze_key,
        level: SettingLevel::Account,
        value: None,
    }));
    let _ = state.take_outbox();
    if fixture == "right_panel_open" {
        let _ = state.update(Message::ToggleRightPanel);
    }
    if fixture == "toasts" {
        state.push_toast(Toast::new(1, toast::Kind::Info, "Message sent"));
        state.push_toast(Toast::new(2, toast::Kind::Success, "Backup is up to date"));
        state.push_toast(Toast::new(3, toast::Kind::Error, "Could not load the room"));
    }
    if fixture == "user_menu_open" || fixture == "user_menu_accounts" {
        let _ = state.update(Message::UserMenu(true));
    }
    Box::new(ShellPage {
        state,
        accounts: fixtures::accounts(fixture),
        can_add: fixture == "user_menu_accounts",
        log: Vec::new(),
    })
}

/// The page: the screen, its messages wrapped as [`PageMsg`], and the log of its commands.
struct ShellPage {
    state: State,
    /// The accounts of the user menu (see [`fixtures::accounts`]).
    accounts: Vec<AccountSummary>,
    /// Whether the user menu offers "Add account".
    can_add: bool,
    /// Commands and intents queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl PageView for ShellPage {
    fn view(&self) -> Element<'_, PageMsg> {
        let panes = Panes {
            space_bar_slots: Vec::new(),
            user_menu: self.state.user_menu(
                OWN_USER,
                Some(OWN_NAME),
                None,
                AccountsMenu {
                    list: &self.accounts,
                    can_add: self.can_add,
                    blocked: false,
                },
                Vec::new(),
                Vec::new(),
            ),
            room_list: text("room list").into(),
            room: text("room").into(),
            right_panel: self
                .state
                .right_panel_open()
                .then(|| text("right panel").into()),
        };
        self.state.view(panes).map(PageMsg::new)
    }

    /// Applies a shell message. The commands and intents it queued are logged; nothing
    /// answers them.
    fn update(&mut self, msg: &PageMsg) {
        let Some(app::Message::Shell(message)) = msg.downcast::<app::Message>() else {
            return;
        };
        // The drag's follow-up task is not run: the gallery has no runtime.
        let _ = self.state.update(message.clone());
        for command in self.state.take_outbox() {
            self.log.push(format!("cmd: {command:?}"));
        }
        for intent in self.state.take_intents() {
            self.log.push(format!("intent: {intent:?}"));
        }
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
            assert!(out.contains("room list"), "{fixture} has no panes:\n{out}");
        }
    }

    #[test]
    fn default_shows_no_banner() {
        let out = dump("default");
        for unwanted in ["Offline", "Verify this device", "Set up Secure Backup"] {
            assert!(!out.contains(unwanted), "{unwanted} shown in:\n{out}");
        }
    }

    #[test]
    fn offline_shows_the_offline_banner() {
        let out = dump("offline");
        assert!(out.contains("Offline"), "{out}");
    }

    #[test]
    fn error_shows_the_offline_banner() {
        let out = dump("error");
        assert!(out.contains("Offline"), "{out}");
    }

    #[test]
    fn stalled_shows_the_offline_banner() {
        let out = dump("stalled");
        assert!(out.contains("Offline"), "{out}");
    }

    #[test]
    fn connecting_shows_no_offline_banner() {
        let out = dump("connecting");
        assert!(!out.contains("Offline"), "{out}");
    }

    #[test]
    fn verify_shows_the_verify_banner() {
        let out = dump("verify");
        assert!(out.contains("Verify this device"), "{out}");
    }

    #[test]
    fn recovery_shows_the_recovery_banner() {
        let out = dump("recovery");
        assert!(out.contains("Set up Secure Backup"), "{out}");
    }

    #[test]
    fn right_panel_open_shows_the_right_panel() {
        let out = dump("right_panel_open");
        assert!(out.contains("right panel"), "{out}");
    }

    #[test]
    fn user_menu_open_shows_the_menu_items() {
        let out = dump("user_menu_open");
        for wanted in [
            OWN_USER,
            "All settings",
            "Feedback",
            "Notifications",
            "Security & Privacy",
        ] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
    }

    #[test]
    fn user_menu_accounts_lists_the_accounts_and_add() {
        let out = dump("user_menu_accounts");
        for wanted in [
            "Accounts",
            "Em",
            "Bob",
            "@bob:example.org",
            "Work",
            "Add account",
        ] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
    }

    #[test]
    fn default_hides_the_user_menu_items() {
        let out = dump("default");
        assert!(!out.contains("Security & Privacy"), "{out}");
    }

    #[test]
    fn toasts_show_their_text() {
        let out = dump("toasts");
        for wanted in [
            "Message sent",
            "Backup is up to date",
            "Could not load the room",
        ] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
    }
}
