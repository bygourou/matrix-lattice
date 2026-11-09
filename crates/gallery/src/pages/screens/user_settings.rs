//! Gallery page of the user settings dialog (W6, task 6.12a). The page keeps the dialog state: it
//! opens the dialog as the fixture's user, selects the tab the fixture shows, and applies the
//! messages of the view to it. The intents the state queues are logged. Fixtures are plain
//! `lattice_core::api` data; no network.

use iced::Element;
use lattice_core::api::rooms::{RoomsCmd, RoomsEvt};
use lattice_core::api::session::{EmailValidation, Password};
use lattice_core::api::{
    Area, Command, ErrorKind, Event, RequestId, SessionCmd, SessionEvt, SettingsCmd, SettingsEvt,
};
use ui::app;
use ui::extensions::{ExtCtx, Extensions};
use ui::screens::call;
use ui::screens::extras;
use ui::screens::user_settings::account;
use ui::screens::user_settings::security;
use ui::screens::user_settings::{Intent, Message, Section, State};

use crate::fixtures::screens::user_settings as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `account` (the profile and the email addresses of Alice, with the copy
/// button), `account_no_user` (the user ID not known yet), `account_loading` (no answer yet),
/// `account_failed` (the reads fail), `account_no_email` (no email address on the account),
/// `account_adding_email` (the link to a new address is sent), `account_password_mismatch` (the
/// new passwords differ), `account_password_wrong` (the password is refused),
/// `account_deactivate_confirm` (the deactivation asks for the password), `account_long` (a long
/// name and twelve addresses), the Notifications tab (`notifications`: the settings answered and
/// the addresses of the account listed; `notifications_loading`: no answer yet;
/// `notifications_failed`: the load fails; `notifications_no_email`: no address gets email
/// notifications), the Security & Privacy tab (`security`: three ignored users; `security_loading`:
/// no answer yet; `security_empty`: no ignored user; `security_failed`: the load fails;
/// `security_long`: twelve ignored users; `security_unignoring`: the first user's unignore is in
/// flight; `security_unignore_failed`: that unignore was refused), the Appearance tab (`appearance`: the defaults;
/// `appearance_dark`: dark theme, high contrast, text at 125 %), `keyboard` (the shortcuts), and
/// `closed` (no dialog open).
pub fn page() -> Page {
    Page {
        name: "user_settings",
        fixtures: &[
            "account",
            "account_no_user",
            "account_loading",
            "account_failed",
            "account_no_email",
            "account_adding_email",
            "account_password_mismatch",
            "account_password_wrong",
            "account_deactivate_confirm",
            "account_long",
            "notifications",
            "notifications_loading",
            "notifications_failed",
            "notifications_no_email",
            "security",
            "security_loading",
            "security_empty",
            "security_failed",
            "security_long",
            "security_unignoring",
            "security_unignore_failed",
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
    let section = match fixture {
        "notifications"
        | "notifications_loading"
        | "notifications_failed"
        | "notifications_no_email" => Some(Section::Notifications),
        "security"
        | "security_loading"
        | "security_empty"
        | "security_failed"
        | "security_long"
        | "security_unignoring"
        | "security_unignore_failed" => Some(Section::Security),
        "appearance" | "appearance_dark" => Some(Section::Appearance),
        "keyboard" => Some(Section::Keyboard),
        _ => None,
    };
    // Selecting the tab first: entering the Security tab queues its read, which is answered too.
    if let Some(section) = section {
        let _ = state.update(Message::Select(section));
    }
    answer_loads(&mut state, fixture);
    let mut page = SettingsPage {
        state,
        ext: Extensions::new(),
        extras: extras::State,
        call: call::State,
        log: Vec::new(),
    };
    page.drain();
    drive(&mut page, fixture);
    Box::new(page)
}

/// The fixture's Account tab after what the user did: the messages are applied as the view sends
/// them, and the answers the core gives are delivered. Only the fixtures that need a change in
/// progress are driven.
fn drive(page: &mut SettingsPage, fixture: &str) {
    match fixture {
        "account_adding_email" => {
            page.account(account::Message::EmailDraft(BOB.to_owned()));
            if let Some(request) = page.account(account::Message::AddEmail) {
                page.answer(&Event::Session(SessionEvt::EmailValidationSent {
                    request,
                    validation: EmailValidation {
                        email: BOB.to_owned(),
                        client_secret: "secret".to_owned(),
                        sid: "sid".to_owned(),
                    },
                }));
            }
        }
        "account_password_mismatch" => {
            page.account(account::Message::CurrentPassword(secret("old")));
            page.account(account::Message::NewPassword(secret("new1")));
            page.account(account::Message::RepeatPassword(secret("new2")));
            page.account(account::Message::ChangePassword);
        }
        "account_password_wrong" => {
            page.account(account::Message::CurrentPassword(secret("old")));
            page.account(account::Message::NewPassword(secret("new")));
            page.account(account::Message::RepeatPassword(secret("new")));
            if let Some(request) = page.account(account::Message::ChangePassword) {
                page.answer(&Event::Error {
                    area: Area::Session,
                    request: Some(request),
                    kind: ErrorKind::Auth,
                });
            }
        }
        "account_deactivate_confirm" => {
            page.account(account::Message::AskDeactivate);
            page.account(account::Message::DeactivatePassword(secret("pw")));
        }
        "security_unignoring" => {
            let bob = fixtures::ignored_users().remove(0);
            page.security(security::Message::Unignore(bob));
        }
        "security_unignore_failed" => {
            let bob = fixtures::ignored_users().remove(0);
            if let Some(request) = page.security(security::Message::Unignore(bob)) {
                page.answer(&failure(Area::Rooms, request));
            }
        }
        _ => {}
    }
}

/// The address of the adding-an-address fixture.
const BOB: &str = "bob@example.org";

/// A password typed in a field.
fn secret(value: &str) -> Password {
    Password(value.to_owned())
}

/// Answers the loads the fixture has data for: the Account tab (the profile and the addresses, or
/// with a failure for `account_failed`; nothing for `account_loading`), the Notifications tab (with
/// the fixture's data, or with a failure for `notifications_failed`), the Security tab (the ignored
/// users, none for `security_empty`, a failure for `security_failed`; nothing for
/// `security_loading`) and the appearance settings (the defaults, or the dark look for
/// `appearance_dark`). The outbox is taken: the other loads are not logged.
fn answer_loads(state: &mut State, fixture: &str) {
    let account = matches!(
        fixture,
        "account"
            | "account_no_user"
            | "account_no_email"
            | "account_failed"
            | "account_adding_email"
            | "account_password_mismatch"
            | "account_password_wrong"
            | "account_deactivate_confirm"
            | "account_long"
    );
    let notifications = matches!(
        fixture,
        "notifications" | "notifications_failed" | "notifications_no_email"
    );
    let security = matches!(
        fixture,
        "security"
            | "security_empty"
            | "security_failed"
            | "security_long"
            | "security_unignoring"
            | "security_unignore_failed"
    );
    let appearance = matches!(fixture, "appearance" | "appearance_dark");
    for command in state.take_outbox() {
        let event = match command {
            Command::Session(SessionCmd::GetOwnProfile { request }) if account => match fixture {
                "account_failed" => failure(Area::Session, request),
                _ => Event::Session(SessionEvt::OwnProfile {
                    request,
                    display_name: Some(
                        if fixture == "account_long" {
                            fixtures::LONG_DISPLAY_NAME
                        } else {
                            fixtures::DISPLAY_NAME
                        }
                        .to_owned(),
                    ),
                    avatar: Some(fixtures::avatar()),
                }),
            },
            Command::Session(SessionCmd::GetThreepids { request }) if account || notifications => {
                match fixture {
                    "account_failed" => failure(Area::Session, request),
                    "account_no_email" | "notifications_no_email" => {
                        Event::Session(SessionEvt::Threepids {
                            request,
                            threepids: Vec::new(),
                        })
                    }
                    "account_long" => Event::Session(SessionEvt::Threepids {
                        request,
                        threepids: fixtures::many_threepids(),
                    }),
                    _ => Event::Session(SessionEvt::Threepids {
                        request,
                        threepids: fixtures::threepids(),
                    }),
                }
            }
            Command::Rooms(RoomsCmd::GetNotificationSettings { request }) if notifications => {
                match fixture {
                    "notifications_failed" => failure(Area::Rooms, request),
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
            Command::Rooms(RoomsCmd::GetIgnoredUsers { request }) if security => match fixture {
                "security_failed" => failure(Area::Rooms, request),
                "security_empty" => Event::Rooms(RoomsEvt::IgnoredUsers {
                    request,
                    users: Vec::new(),
                }),
                "security_long" => Event::Rooms(RoomsEvt::IgnoredUsers {
                    request,
                    users: fixtures::many_ignored_users(),
                }),
                _ => Event::Rooms(RoomsEvt::IgnoredUsers {
                    request,
                    users: fixtures::ignored_users(),
                }),
            },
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
fn failure(area: Area, request: RequestId) -> Event {
    Event::Error {
        area,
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
                Intent::PickOwnAvatar => "intent: pick own avatar".to_owned(),
            };
            self.log.push(line);
        }
    }
}

impl SettingsPage {
    /// Applies a message of the Account tab and logs what it queues. Returns the request of the
    /// command it queued, if any.
    fn account(&mut self, message: account::Message) -> Option<RequestId> {
        let _ = self.state.update(Message::Account(message));
        let commands = self.state.take_outbox();
        let request = commands.iter().find_map(request_of);
        self.log
            .extend(commands.iter().map(|command| format!("cmd: {command:?}")));
        self.drain();
        request
    }

    /// Applies a message of the Security tab and logs what it queues. Returns the request of the
    /// unignore it queued, if any.
    fn security(&mut self, message: security::Message) -> Option<RequestId> {
        let _ = self.state.update(Message::Security(message));
        let commands = self.state.take_outbox();
        let request = commands.iter().find_map(|command| match command {
            Command::Rooms(RoomsCmd::UnignoreUser { request, .. }) => Some(*request),
            _ => None,
        });
        self.log
            .extend(commands.iter().map(|command| format!("cmd: {command:?}")));
        self.drain();
        request
    }

    /// Delivers an answer of the core and logs what it queues.
    fn answer(&mut self, event: &Event) {
        self.state.on_event(event);
        self.drain();
    }
}

/// The request of a change of the Account tab, if `command` is one.
fn request_of(command: &Command) -> Option<RequestId> {
    match command {
        Command::Session(
            SessionCmd::AddEmail { request, .. }
            | SessionCmd::ChangePassword { request, .. }
            | SessionCmd::DeactivateAccount { request, .. },
        ) => Some(*request),
        _ => None,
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
        assert!(out.contains("Security & Privacy"), "{out}");
        assert!(out.contains("Appearance"), "{out}");
        assert!(out.contains("Keyboard"), "{out}");
        assert!(!out.contains("Extensions"), "{out}");
    }

    #[test]
    fn account_shows_the_user_id_and_profile() {
        let out = dump("account");
        assert!(out.contains(fixtures::USER_ID), "{out}");
        assert!(out.contains("Display name"), "{out}");
        assert!(out.contains(fixtures::DISPLAY_NAME), "{out}");
        assert!(out.contains("Remove picture"), "{out}");
        assert!(!out.contains("Loading"), "{out}");
        assert!(!out.contains("Try again"), "{out}");
    }

    #[test]
    fn account_lists_the_email_addresses_and_phone_numbers() {
        let out = dump("account");
        assert!(out.contains(fixtures::EMAIL), "{out}");
        assert!(out.contains("+33612345678"), "{out}");
        assert!(out.contains("Add an email address"), "{out}");
        assert!(!out.contains("No email address on this account."), "{out}");
    }

    #[test]
    fn account_has_the_password_and_deactivation() {
        let out = dump("account");
        assert!(out.contains("Change password"), "{out}");
        assert!(out.contains("Current password"), "{out}");
        assert!(out.contains("Deactivate account"), "{out}");
        assert!(!out.contains("Deactivate my account"), "{out}");
    }

    #[test]
    fn account_no_user_shows_no_user_id() {
        let out = dump("account_no_user");
        assert!(!out.contains(fixtures::USER_ID), "{out}");
    }

    #[test]
    fn account_loading_shows_loading() {
        let out = dump("account_loading");
        assert!(out.contains("Loading"), "{out}");
        assert!(!out.contains("Display name"), "{out}");
    }

    #[test]
    fn account_failed_offers_retry() {
        let out = dump("account_failed");
        assert!(out.contains("Could not load your account."), "{out}");
        assert!(out.contains("Try again"), "{out}");
        assert!(!out.contains("Display name"), "{out}");
    }

    #[test]
    fn account_no_email_says_so() {
        let out = dump("account_no_email");
        assert!(out.contains("No email address on this account."), "{out}");
        assert!(!out.contains(fixtures::EMAIL), "{out}");
    }

    #[test]
    fn account_adding_email_shows_the_link_sent() {
        let out = dump("account_adding_email");
        assert!(out.contains("We sent a link to bob@example.org"), "{out}");
        assert!(!out.contains("Add an email address"), "{out}");
    }

    #[test]
    fn account_password_mismatch_says_so() {
        let out = dump("account_password_mismatch");
        assert!(out.contains("The new passwords do not match."), "{out}");
    }

    #[test]
    fn account_password_wrong_shows_incorrect() {
        let out = dump("account_password_wrong");
        assert!(out.contains("Incorrect password"), "{out}");
    }

    #[test]
    fn account_deactivate_confirm_asks_erase() {
        let out = dump("account_deactivate_confirm");
        assert!(out.contains("Also ask the server to erase"), "{out}");
        assert!(out.contains("Deactivate my account"), "{out}");
    }

    #[test]
    fn account_long_lists_every_address() {
        let out = dump("account_long");
        assert!(out.contains(fixtures::LONG_DISPLAY_NAME), "{out}");
        assert!(out.contains("alice12@example.org"), "{out}");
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

    #[test]
    fn security_lists_the_ignored_users() {
        let out = dump("security");
        assert!(out.contains("Ignored users"), "{out}");
        assert!(out.contains("@bob:example.org"), "{out}");
        assert!(out.contains("@carol:example.org"), "{out}");
        assert!(out.contains("@spam-bot:matrix.example"), "{out}");
        assert!(out.contains("Unignore"), "{out}");
        assert!(!out.contains("Loading"), "{out}");
        assert!(!out.contains("Try again"), "{out}");
    }

    #[test]
    fn security_loading_shows_loading() {
        let out = dump("security_loading");
        assert!(out.contains("Loading ignored users"), "{out}");
        assert!(!out.contains("@bob:example.org"), "{out}");
    }

    #[test]
    fn security_empty_says_so() {
        let out = dump("security_empty");
        assert!(out.contains("You have no ignored users."), "{out}");
        assert!(!out.contains("Unignore"), "{out}");
    }

    #[test]
    fn security_failed_offers_retry() {
        let out = dump("security_failed");
        assert!(
            out.contains("The ignored users could not be loaded."),
            "{out}"
        );
        assert!(out.contains("Try again"), "{out}");
        assert!(!out.contains("Unignore"), "{out}");
    }

    #[test]
    fn security_long_lists_every_user() {
        let out = dump("security_long");
        assert!(out.contains("@user12:example.org"), "{out}");
    }

    #[test]
    fn security_unignoring_shows_progress() {
        let out = dump("security_unignoring");
        assert!(out.contains("Unignoring…"), "{out}");
        assert!(out.contains("@carol:example.org"), "{out}");
        assert!(!out.contains("could not be unignored"), "{out}");
    }

    #[test]
    fn security_unignore_failed_marks_the_row() {
        let out = dump("security_unignore_failed");
        assert!(
            out.contains("The user could not be unignored. Try again."),
            "{out}"
        );
        assert!(out.contains("@bob:example.org"), "{out}");
        assert!(!out.contains("Unignoring…"), "{out}");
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
