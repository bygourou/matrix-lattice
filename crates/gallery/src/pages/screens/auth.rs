//! Gallery page of the auth screens (W6, task 6.1). The page keeps the screen state: its
//! messages are applied to it, and the commands the screen queues are answered by a fake
//! core, as the app would answer them. Fixtures are plain `lattice_core::api` data; no
//! network.

use iced::Element;
use lattice_core::api::session::Password;
use lattice_core::api::{Area, Command, ErrorKind, Event, RequestId, SessionCmd, SessionEvt};
use ui::screens::auth::{Message, State};

use crate::fixtures::screens::auth as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `restoring` (the saved session is being looked up), `login`,
/// `login_long`, `login_oidc`, `login_empty`, `login_sso`, `login_offline` (the server cannot
/// be reached), `login_error` (wrong credentials), `picker` (the server picker is open),
/// `browser` (waiting for the browser), `browser_failed` (the URL to copy),
/// `soft_logout` and `soft_logout_error` (re-auth after a soft logout).
pub fn page() -> Page {
    Page {
        name: "auth",
        fixtures: &[
            "restoring",
            "login",
            "login_long",
            "login_oidc",
            "login_empty",
            "login_sso",
            "login_offline",
            "login_error",
            "picker",
            "browser",
            "browser_failed",
            "soft_logout",
            "soft_logout_error",
        ],
        build,
    }
}

/// The messages a fixture applies after the screen started, to reach its state.
fn steps(fixture: &str) -> Vec<Message> {
    match fixture {
        "login_error" => vec![
            Message::UsernameChanged("alice".to_owned()),
            Message::PasswordChanged(Password("wrong".to_owned())),
            Message::Submit,
        ],
        "soft_logout_error" => vec![
            Message::PasswordChanged(Password("wrong".to_owned())),
            Message::Submit,
        ],
        "picker" => vec![
            Message::OpenPicker,
            Message::PickerChanged(GALLERY_SERVER.to_owned()),
        ],
        "browser" | "browser_failed" => vec![Message::Sso(None)],
        _ => Vec::new(),
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut page = AuthPage {
        state: State::default(),
        fixture: fixture.to_owned(),
        log: Vec::new(),
    };
    page.state.init();
    page.pump();
    for message in steps(fixture) {
        let _ = page.state.update(message);
        page.pump();
    }
    // The setup is not a user action: its commands are not logged.
    page.log.clear();
    Box::new(page)
}

/// The answer of the fake core to `command` in `fixture`. `None` leaves the request pending.
fn answer(command: &Command, fixture: &str) -> Option<Event> {
    let event = match command {
        Command::Session(SessionCmd::RestoreSession { request }) => match fixture {
            "restoring" => return None,
            "soft_logout" | "soft_logout_error" => SessionEvt::SoftLogout {
                request: Some(*request),
                account: fixtures::account(),
            },
            _ => SessionEvt::LoginRequired { request: *request },
        },
        Command::Session(SessionCmd::FetchServerInfo { request, server }) => {
            if fixture == "login_offline" || server.contains(UNREACHABLE_SERVER) {
                return Some(failure(*request, fixtures::unreachable()));
            }
            SessionEvt::ServerInfo {
                request: *request,
                info: fixtures::info(fixture),
            }
        }
        Command::Session(
            SessionCmd::LoginPassword { request, .. } | SessionCmd::ReauthPassword { request, .. },
        ) => return Some(failure(*request, fixtures::wrong_credentials())),
        Command::Session(
            SessionCmd::LoginSso { request, .. } | SessionCmd::LoginOidc { request, .. },
        ) => {
            if fixture == "browser_failed" {
                SessionEvt::LoginBrowserOpenFailed {
                    request: *request,
                    url: BROWSER_URL.to_owned(),
                }
            } else {
                SessionEvt::LoginWaitingForBrowser { request: *request }
            }
        }
        Command::Session(SessionCmd::CancelLogin { login }) => {
            SessionEvt::LoginCancelled { request: *login }
        }
        _ => return None,
    };
    Some(Event::Session(event))
}

fn failure(request: RequestId, kind: ErrorKind) -> Event {
    Event::Error {
        area: Area::Session,
        request: Some(request),
        kind,
    }
}

/// The server name typed in the picker of the `picker` fixture.
const GALLERY_SERVER: &str = "matrix.example.org";

/// A server name that the fake core answers with a network error (matched as a substring: the
/// picker starts from the current server, so the typed name is appended to it).
const UNREACHABLE_SERVER: &str = "fail.example.org";

/// The URL of the `browser_failed` fixture.
const BROWSER_URL: &str =
    "https://matrix.org/_matrix/client/v3/login/sso/redirect?redirectUrl=lattice";

/// The page: the screen, its messages wrapped as [`PageMsg`], and the core it talks to.
struct AuthPage {
    state: State,
    /// The fixture the fake core answers for.
    fixture: String,
    /// Commands queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl AuthPage {
    /// Answers the queued commands until none is left, as the core would.
    fn pump(&mut self) {
        loop {
            let commands = self.state.take_outbox();
            if commands.is_empty() {
                break;
            }
            for command in commands {
                self.log.push(format!("cmd: {command:?}"));
                if let Some(event) = answer(&command, &self.fixture) {
                    self.state.on_event(&event);
                }
            }
        }
    }
}

impl PageView for AuthPage {
    fn view(&self) -> Element<'_, PageMsg> {
        self.state.view().map(PageMsg::new)
    }

    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        let _ = self.state.update(message.clone());
        self.pump();
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::PoisonError;

    use super::*;
    use crate::harness::{self, ACTIVE_TOKENS};
    use ui::theme::{Tokens, set_active};

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript(page.as_mut(), None).expect("dump")
    }

    /// Runs `script` on the `fixture` page.
    fn scripted(fixture: &str, script: &str) -> String {
        let mut page = build(fixture);
        harness::transcript(page.as_mut(), Some(script)).expect("script")
    }

    #[test]
    fn login_shows_the_default_server() {
        let out = dump("login");
        assert!(out.contains(fixtures::HOMESERVER), "{out}");
        assert!(out.contains("Continue with GitHub"), "{out}");
    }

    #[test]
    fn restoring_shows_the_loading_text() {
        let out = dump("restoring");
        assert!(out.contains("Loading…"), "{out}");
    }

    #[test]
    fn login_shows_the_password_form_and_the_sso_buttons() {
        let out = dump("login");
        for wanted in [
            "Username",
            "Password",
            "Sign in",
            "Continue with GitHub",
            "Continue with Google",
        ] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
    }

    #[test]
    fn long_server_shows_its_url_and_providers() {
        let out = dump("login_long");
        assert!(out.contains("long-example-organisation"), "{out}");
        assert!(out.contains("Identity provider number 5"), "{out}");
    }

    #[test]
    fn oidc_shows_one_continue_button() {
        let out = dump("login_oidc");
        assert!(out.contains("Continue"), "{out}");
        assert!(!out.contains("Username"), "{out}");
    }

    #[test]
    fn empty_server_says_it_offers_no_method() {
        let out = dump("login_empty");
        assert!(out.contains("The server offers no login method."), "{out}");
    }

    #[test]
    fn sso_without_providers_shows_the_default_sso_button() {
        let out = dump("login_sso");
        assert!(out.contains("Sign in with single sign-on"), "{out}");
    }

    #[test]
    fn offline_server_shows_the_network_error() {
        let out = dump("login_offline");
        assert!(out.contains("Can't reach the server."), "{out}");
    }

    #[test]
    fn wrong_credentials_show_the_error() {
        let out = dump("login_error");
        assert!(out.contains("Incorrect username and/or password."), "{out}");
    }

    #[test]
    fn picker_shows_the_server_field() {
        let out = dump("picker");
        assert!(out.contains("Choose a server"), "{out}");
        assert!(out.contains(GALLERY_SERVER), "{out}");
    }

    #[test]
    fn browser_shows_the_wait() {
        let out = dump("browser");
        assert!(out.contains("Go to your browser"), "{out}");
        assert!(out.contains("Cancel"), "{out}");
    }

    #[test]
    fn browser_failure_shows_the_link_and_copy() {
        let out = dump("browser_failed");
        assert!(out.contains("Couldn't open your browser"), "{out}");
        assert!(out.contains(BROWSER_URL), "{out}");
        assert!(out.contains("Copy link"), "{out}");
    }

    #[test]
    fn soft_logout_shows_the_account_and_the_password() {
        let out = dump("soft_logout");
        assert!(out.contains("You're signed out"), "{out}");
        assert!(out.contains("@alice:matrix.org"), "{out}");
        assert!(out.contains("Password"), "{out}");
    }

    #[test]
    fn soft_logout_wrong_password_shows_the_password_error() {
        let out = dump("soft_logout_error");
        assert!(out.contains("Incorrect password."), "{out}");
    }

    #[test]
    fn script_edit_opens_the_picker() {
        let out = scripted("login", "click \"Edit\"\n");
        assert!(out.contains("msg: OpenPicker"), "{out}");
        assert!(out.contains("Choose a server"), "{out}");
    }

    #[test]
    fn script_unreachable_picker_server_shows_network_error() {
        let out = scripted(
            "login",
            "click \"Edit\"\nclick \"text_input\"\ntype \"fail.example.org\"\nclick \"Continue\"\n",
        );
        assert!(out.contains("Can't reach the server."), "{out}");
        assert!(out.contains("Choose a server"), "{out}");
    }

    #[test]
    fn dark_theme_changes_shot_pixels() {
        let _serial = ACTIVE_TOKENS.lock().unwrap_or_else(PoisonError::into_inner);
        let page = build("login");
        set_active(Tokens::light());
        let light = harness::pixels(page.as_ref());
        set_active(Tokens::dark());
        let dark = harness::pixels(page.as_ref());
        set_active(Tokens::default());
        let (light, dark) = (light.expect("light shot"), dark.expect("dark shot"));
        assert_eq!((light.0, light.1), (dark.0, dark.1));
        // The top-left pixel is the screen canvas, painted from the active tokens.
        assert_ne!(&light.2[..4], &dark.2[..4]);
    }
}
