//! Gallery page of the user settings dialog (W6, task 6.12a). The page keeps the dialog state: it
//! opens the dialog as the fixture's user, selects the tab the fixture shows, and applies the
//! messages of the view to it. The intents the state queues are logged. Fixtures are plain
//! `lattice_core::api` data; no network.

use iced::Element;
use lattice_core::api::rooms::{RoomsCmd, RoomsEvt};
use lattice_core::api::{Area, Command, ErrorKind, Event, RequestId, SettingsCmd, SettingsEvt};
use ui::app;
use ui::extensions::{ExtCtx, Extensions};
use ui::screens::call;
use ui::screens::extras;
use ui::screens::user_settings::{Intent, Message, Section, State};

use crate::fixtures::screens::user_settings as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `account` (the user ID of Alice, with the copy button), `account_no_user`
/// (the user ID not known yet), the Notifications tab (`notifications`: the settings answered;
/// `notifications_loading`: no answer yet; `notifications_failed`: the load fails;
/// `notifications_no_email`: no address gets email notifications), the Appearance tab
/// (`appearance`: the defaults; `appearance_dark`: dark theme, high contrast, text at 125 %),
/// `keyboard` (the shortcuts), and `closed` (no dialog open).
pub fn page() -> Page {
    Page {
        name: "user_settings",
        fixtures: &[
            "account",
            "account_no_user",
            "notifications",
            "notifications_loading",
            "notifications_failed",
            "notifications_no_email",
            "appearance",
            "appearance_dark",
            "keyboard",
            "closed",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut state = State::default();
    match fixture {
        "closed" => {}
        "account_no_user" => state.open(None),
        _ => state.open(Some(fixtures::own_user())),
    }
    answer_loads(&mut state, fixture);
    let section = match fixture {
        "notifications"
        | "notifications_loading"
        | "notifications_failed"
        | "notifications_no_email" => Some(Section::Notifications),
        "appearance" | "appearance_dark" => Some(Section::Appearance),
        "keyboard" => Some(Section::Keyboard),
        _ => None,
    };
    if let Some(section) = section {
        let _ = state.update(Message::Select(section));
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

/// Answers the loads the fixture has data for: the Notifications tab (with the fixture's data, or
/// with a failure for `notifications_failed`) and the appearance settings (the defaults, or the
/// dark look for `appearance_dark`). The outbox is taken: the other loads are not logged.
fn answer_loads(state: &mut State, fixture: &str) {
    let notifications = matches!(
        fixture,
        "notifications" | "notifications_failed" | "notifications_no_email"
    );
    let appearance = matches!(fixture, "appearance" | "appearance_dark");
    for command in state.take_outbox() {
        let event = match command {
            Command::Rooms(RoomsCmd::GetNotificationSettings { request }) if notifications => {
                match fixture {
                    "notifications_failed" => failure(request),
                    "notifications_no_email" => Event::Rooms(RoomsEvt::NotificationSettings {
                        request,
                        settings: fixtures::notification_settings_no_email(),
                    }),
                    _ => Event::Rooms(RoomsEvt::NotificationSettings {
                        request,
                        settings: fixtures::notification_settings(),
                    }),
                }
            }
            Command::Settings(SettingsCmd::Get {
                request,
                key,
                level,
            }) if appearance => {
                let value = fixtures::appearance_values(fixture == "appearance_dark")
                    .into_iter()
                    .find(|(name, _)| *name == key)
                    .map(|(_, value)| value);
                Event::Settings(SettingsEvt::Value {
                    request,
                    key,
                    level,
                    value,
                })
            }
            _ => continue,
        };
        state.on_event(&event);
    }
}

/// The error the core answers a load with when the server cannot be reached.
fn failure(request: RequestId) -> Event {
    Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: ErrorKind::Network,
    }
}

/// The page: the dialog state, and the log of the intents it queues.
struct SettingsPage {
    state: State,
    ext: Extensions,
    extras: extras::State,
    call: call::State,
    /// Intents queued since the last [`PageView::take_log`].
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
        let Some(app::Message::UserSettings(message)) = msg.downcast::<app::Message>() else {
            return;
        };
        self.log.push(format!("user settings: {message:?}"));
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
    fn tabs_are_listed_without_extensions() {
        let out = dump("account");
        assert!(out.contains("Account"), "{out}");
        assert!(out.contains("Notifications"), "{out}");
        assert!(out.contains("Appearance"), "{out}");
        assert!(out.contains("Keyboard"), "{out}");
        assert!(!out.contains("Extensions"), "{out}");
    }

    #[test]
    fn account_shows_the_user_id() {
        let out = dump("account");
        assert!(out.contains(fixtures::USER_ID), "{out}");
        assert!(out.contains("not available yet"), "{out}");
    }

    #[test]
    fn account_no_user_shows_no_user_id() {
        let out = dump("account_no_user");
        assert!(!out.contains(fixtures::USER_ID), "{out}");
    }

    #[test]
    fn keyboard_lists_the_shortcuts() {
        let out = dump("keyboard");
        assert!(out.contains("Quick switcher"), "{out}");
        assert!(out.contains("Ctrl+K / ⌘K"), "{out}");
        assert!(out.contains("Alt+↑"), "{out}");
        assert!(out.contains("Alt+↓"), "{out}");
        assert!(!out.contains(fixtures::USER_ID), "{out}");
    }

    #[test]
    fn notifications_shows_the_settings() {
        let out = dump("notifications");
        assert!(out.contains("Default notifications"), "{out}");
        assert!(out.contains("Direct messages"), "{out}");
        assert!(out.contains("Group chats"), "{out}");
        assert!(out.contains("Email notifications"), "{out}");
        assert!(out.contains("lattice"), "{out}");
        assert!(out.contains("release"), "{out}");
        assert!(!out.contains("Loading"), "{out}");
        assert!(!out.contains("Try again"), "{out}");
    }

    #[test]
    fn notifications_loading_shows_loading() {
        let out = dump("notifications_loading");
        assert!(out.contains("Loading"), "{out}");
        assert!(!out.contains("Default notifications"), "{out}");
    }

    #[test]
    fn notifications_failed_offers_retry() {
        let out = dump("notifications_failed");
        assert!(
            out.contains("Could not load notification settings."),
            "{out}"
        );
        assert!(out.contains("Try again"), "{out}");
        assert!(!out.contains("Default notifications"), "{out}");
    }

    #[test]
    fn notifications_no_email_says_so() {
        let out = dump("notifications_no_email");
        assert!(out.contains("No email address gets notifications"), "{out}");
        assert!(!out.contains("alice@example.org"), "{out}");
    }

    // The labels of the radio buttons, the toggle and the dropdown are drawn by iced widgets the
    // dump does not list, so these tests check the tab shown; the choices are checked in the
    // unit tests of `screens::user_settings::appearance`.
    #[test]
    fn appearance_shows_the_tab() {
        let out = dump("appearance");
        assert!(out.contains("Theme"), "{out}");
        assert!(out.contains("Text size"), "{out}");
        assert!(!out.contains(fixtures::USER_ID), "{out}");
    }

    #[test]
    fn appearance_dark_shows_the_tab() {
        let out = dump("appearance_dark");
        assert!(out.contains("Theme"), "{out}");
        assert!(out.contains("Text size"), "{out}");
        assert!(!out.contains(fixtures::USER_ID), "{out}");
    }

    #[test]
    fn closed_dialog_draws_no_tab() {
        let out = dump("closed");
        assert!(!out.contains("Keyboard"), "{out}");
    }
}
