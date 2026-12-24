//! Gallery page of the shell (W6, task 6.2). The page keeps the screen state: the shell
//! messages (splitter drags, toggles, toast dismissals) are applied to it, and the commands
//! and intents the screen queues are logged. The panes are placeholders: the room list and
//! the room have their own pages. Fixtures are plain `core_api` data; no network.

use core_api::{CryptoEvt, Event, RequestId, RoomsEvt, SessionEvt, SettingLevel, SettingsEvt};
use iced::Element;
use iced::widget::text;
use ui::app;
use ui::app::accounts::AccountSummary;
use ui::screens::shell::{AccountsMenu, Message, Panes, State};
use ui::widgets::toast::{self, Toast};

use crate::fixtures::screens::shell as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `default` (running, every crypto step done), `offline` (the sync
/// is offline), `error` (the sync failed), `stalled` (the server stopped answering: same bar),
/// `connecting` (waiting for the first answer: no bar), `verify` (this device is not verified), `recovery`
/// (recovery is not set up), `enter_key` (recovery is set up but this device lacks the keys),
/// `right_panel_open` (the right panel is open), `toasts` (three toasts), `verify_toasts` (the
/// verify banner stacked with three toasts), `user_menu_open` (the user menu is open),
/// `user_menu_accounts` (the user menu open over three accounts: the one shown, one with unread
/// messages, one with a highlight; "Add account" offered) and `user_menu_long` (very long user
/// IDs, display names and status text).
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
            "enter_key",
            "right_panel_open",
            "toasts",
            "verify_toasts",
            "user_menu_open",
            "user_menu_accounts",
            "user_menu_long",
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
    if fixture == "toasts" || fixture == "verify_toasts" {
        state.push_toast(Toast::<app::Message>::new(
            1,
            toast::Kind::Info,
            "Message sent",
        ));
        state.push_toast(Toast::<app::Message>::new(
            2,
            toast::Kind::Success,
            "Backup is up to date",
        ));
        state.push_toast(Toast::<app::Message>::new(
            3,
            toast::Kind::Error,
            "Could not load the room",
        ));
    }
    if fixture == "user_menu_open" || fixture == "user_menu_accounts" || fixture == "user_menu_long"
    {
        let _ = state.update(Message::UserMenu(true));
    }
    let (own_user, own_name) = fixtures::own(fixture);
    let extra_items = if fixture == "user_menu_long" {
        vec![ui::widgets::menu::Item::Action {
            label: fixtures::LONG_STATUS.to_owned(),
            icon: Some(ui::widgets::icon::Icon::Shield),
            on_select: Some(Message::OpenFeedback),
            destructive: false,
        }]
    } else {
        Vec::new()
    };
    Box::new(ShellPage {
        state,
        own_user: own_user.to_owned(),
        own_name: own_name.map(str::to_owned),
        accounts: fixtures::accounts(fixture),
        can_add: fixture == "user_menu_accounts" || fixture == "user_menu_long",
        extra_items,
        log: Vec::new(),
    })
}

/// The page: the screen, its messages wrapped as [`PageMsg`], and the log of its commands.
struct ShellPage {
    state: State,
    /// The own user and display name shown in the user menu.
    own_user: String,
    own_name: Option<String>,
    /// The accounts of the user menu (see [`fixtures::accounts`]).
    accounts: Vec<AccountSummary>,
    /// Whether the user menu offers "Add account".
    can_add: bool,
    /// Extra entries of the user menu, after the built-in ones.
    extra_items: Vec<ui::widgets::menu::Item<Message>>,
    /// Commands and intents queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl PageView for ShellPage {
    fn view(&self) -> Element<'_, PageMsg> {
        let panes = Panes {
            space_bar_slots: Vec::new(),
            user_menu: self.state.user_menu::<app::Message>(
                &self.own_user,
                self.own_name.as_deref(),
                None,
                AccountsMenu {
                    list: &self.accounts,
                    can_add: self.can_add,
                    blocked: false,
                },
                self.extra_items.clone(),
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

    /// The gallery's own user, in the user menu.
    const OWN_USER: &str = "@em:example.org";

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
    fn enter_key_shows_the_recovery_key_banner() {
        let out = dump("enter_key");
        assert!(out.contains("Enter recovery key"), "{out}");
    }

    /// The bounds `[x,y WxH]` at the end of a dumped line, when it has one.
    fn text_bounds(out: &str, wanted: &str) -> (f32, f32, f32, f32) {
        let line = out
            .lines()
            .find(|line| line.contains(&format!("text \"{wanted}\"")))
            .unwrap_or_else(|| panic!("{wanted} missing from:\n{out}"));
        let bounds = line_bounds(line.trim_start()).expect("text bounds");
        bounds
    }

    #[test]
    fn banners_and_toasts_stack_at_the_top_right_below_the_header() {
        let out = dump("verify_toasts");
        let banner = text_bounds(&out, "Verify this device");
        let first = text_bounds(&out, "Message sent");
        let second = text_bounds(&out, "Backup is up to date");
        let third = text_bounds(&out, "Could not load the room");
        // Every card sits under the 64 px header and inside the right margin.
        for (x, y, width, _height) in [banner, first, second, third] {
            assert!(y >= 64.0, "a toast covers the header at y={y}");
            assert!(
                x + width <= 800.0 - 16.0 + 0.5,
                "a toast crosses the right margin at {}",
                x + width
            );
        }
        // The banner is above the toasts, oldest toast first, so they do not overlap.
        assert!(banner.1 < first.1, "banner not above toasts: {banner:?}");
        assert!(
            first.1 < second.1,
            "toasts not stacked: {first:?} {second:?}"
        );
        assert!(
            second.1 < third.1,
            "toasts not stacked: {second:?} {third:?}"
        );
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

    /// The bounds `[x,y WxH]` at the end of a dumped line, when it has one.
    fn line_bounds(line: &str) -> Option<(f32, f32, f32, f32)> {
        let start = line.rfind('[')?;
        let end = line[start..].find(']')? + start;
        let (xy, wh) = line[start + 1..end].split_once(' ')?;
        let (x, y) = xy.split_once(',')?;
        let (w, h) = wh.split_once('x')?;
        Some((
            x.parse().ok()?,
            y.parse().ok()?,
            w.parse().ok()?,
            h.parse().ok()?,
        ))
    }

    /// The user menu with very long IDs, display names and status text fits a narrow window at
    /// 1.5 text scale: no text runs past the right edge (ids are ellipsized, labels wrap).
    #[test]
    fn user_menu_long_fits_the_narrow_window_at_large_text() {
        use ui::theme::{Tokens, set_active};

        let _serial = crate::harness::serial();
        set_active(Tokens::default().scaled(1.5));
        let mut page = build("user_menu_long");
        let window = iced::Size::new(420.0, 720.0);
        let out = harness::transcript_in(page.as_mut(), window).expect("dump");
        for wanted in [
            fixtures::LONG_USER_ID,
            fixtures::LONG_NAME,
            fixtures::LONG_SERVER_ID,
            fixtures::LONG_STATUS,
        ] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
        // Only the menu overlay spans: the shell placeholders behind it are not this menu's.
        let overlay = out
            .lines()
            .position(|line| line.trim_start().starts_with("overlay "))
            .expect("the open menu is an overlay");
        let mut texts = 0;
        for line in out.lines().skip(overlay) {
            let line = line.trim_start();
            let Some(rest) = line.strip_prefix("text ") else {
                continue;
            };
            let (x, y, width, height) = line_bounds(rest).expect("text bounds");
            assert!(x >= 0.0 && y >= 0.0, "{line}");
            assert!(
                x + width <= window.width,
                "menu text overflows the right edge: {line}"
            );
            assert!(width > 0.0 && height > 0.0, "empty text box: {line}");
            texts += 1;
        }
        assert!(texts > 0, "no text in the menu overlay:\n{out}");
    }
}
