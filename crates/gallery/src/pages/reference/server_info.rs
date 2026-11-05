//! Gallery page of the server-info screen (reference slice, W5.1). The page keeps the screen
//! state: its messages (typed text, Continue) are applied to it, and the commands the screen
//! queues are answered by a fake core, as the app would answer them. Fixtures are plain
//! `lattice_core::api` data; no network.

use iced::Element;
use lattice_core::api::{Area, Command, ErrorKind, Event, RequestId, SessionCmd, SessionEvt};
use ui::screens::server_info::{Message, State};

use super::fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `idle` (default), `loading`, `loaded`, `loaded_long`,
/// `loaded_empty`, `sso_no_providers`, `error_network` and `error_other`.
pub fn page() -> Page {
    Page {
        name: "server_info",
        fixtures: &[
            "idle",
            "loading",
            "loaded",
            "loaded_long",
            "loaded_empty",
            "sso_no_providers",
            "error_network",
            "error_other",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let state = match fixture {
        "loading" => submitted().0,
        "loaded" => answered(|request| {
            Event::Session(SessionEvt::ServerInfo {
                request,
                info: fixtures::loaded(),
            })
        }),
        "loaded_long" => answered(|request| {
            Event::Session(SessionEvt::ServerInfo {
                request,
                info: fixtures::loaded_long(),
            })
        }),
        "loaded_empty" => answered(|request| {
            Event::Session(SessionEvt::ServerInfo {
                request,
                info: fixtures::loaded_empty(),
            })
        }),
        "sso_no_providers" => answered(|request| {
            Event::Session(SessionEvt::ServerInfo {
                request,
                info: fixtures::sso_no_providers(),
            })
        }),
        "error_network" => answered(|request| failure(request, fixtures::network_error())),
        "error_other" => answered(|request| failure(request, fixtures::other_error())),
        _ => State::default(),
    };
    Box::new(ServerInfoPage {
        state,
        log: Vec::new(),
    })
}

/// A state where `server` was typed and submitted, and the request it queued.
fn submitted() -> (State, Option<RequestId>) {
    let mut state = State::default();
    let _ = state.update(Message::ServerChanged(GALLERY_SERVER.to_owned()));
    let _ = state.update(Message::Submit);
    let request = state
        .take_outbox()
        .iter()
        .find_map(|command| match command {
            Command::Session(SessionCmd::FetchServerInfo { request, .. }) => Some(*request),
            _ => None,
        });
    (state, request)
}

/// A submitted state, then the event `answer` builds for its request.
fn answered(answer: impl FnOnce(RequestId) -> Event) -> State {
    let (mut state, request) = submitted();
    if let Some(request) = request {
        state.on_event(&answer(request));
    }
    state
}

fn failure(request: RequestId, kind: ErrorKind) -> Event {
    Event::Error {
        area: Area::Session,
        request: Some(request),
        kind,
    }
}

/// The server name typed in every fixture that submits one.
const GALLERY_SERVER: &str = "matrix.example.org";

/// The server name for which the fake core answers with a network error.
const UNREACHABLE_SERVER: &str = "fail.example.org";

/// The page: the screen, its messages wrapped as [`PageMsg`], and the core it talks to.
struct ServerInfoPage {
    state: State,
    /// Commands queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl PageView for ServerInfoPage {
    fn view(&self) -> Element<'_, PageMsg> {
        self.state.view().map(PageMsg::new)
    }

    /// Applies a screen message, then answers the commands it queued the way the core
    /// would: every server answers with the `loaded` fixture, except [`UNREACHABLE_SERVER`]
    /// which fails with a network error.
    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        let _ = self.state.update(message.clone());
        for command in self.state.take_outbox() {
            self.log.push(format!("cmd: {command:?}"));
            let Command::Session(SessionCmd::FetchServerInfo { request, server }) = command else {
                continue;
            };
            let answer = if server == UNREACHABLE_SERVER {
                failure(request, ErrorKind::Network)
            } else {
                Event::Session(SessionEvt::ServerInfo {
                    request,
                    info: fixtures::loaded(),
                })
            };
            self.state.on_event(&answer);
        }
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

    /// Runs `script` on the idle page.
    fn scripted(script: &str) -> String {
        let mut page = build("idle");
        harness::transcript(page.as_mut(), Some(script)).expect("script")
    }

    #[test]
    fn loaded_shows_homeserver_sso_and_providers() {
        let out = dump("loaded");
        for wanted in [
            "https://matrix.example.org",
            "Single sign-on",
            "GitHub",
            "Google",
        ] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
    }

    #[test]
    fn network_error_shows_its_text() {
        let out = dump("error_network");
        assert!(out.contains("Can't reach the server"), "{out}");
    }

    #[test]
    fn loading_shows_the_checking_text() {
        let out = dump("loading");
        assert!(out.contains("Checking…"), "{out}");
    }

    #[test]
    fn other_error_shows_the_generic_text() {
        let out = dump("error_other");
        assert!(
            out.contains("Something went wrong while checking the server."),
            "{out}"
        );
        assert!(!out.contains("Can't reach the server"), "{out}");
    }

    #[test]
    fn long_versions_show_the_count_of_hidden_ones() {
        let out = dump("loaded_long");
        assert!(out.contains("and 14 more"), "{out}");
    }

    #[test]
    fn empty_server_shows_no_versions_and_no_flow() {
        let out = dump("loaded_empty");
        assert!(out.contains("No Matrix spec versions listed."), "{out}");
        assert!(out.contains("The server offers no login flow."), "{out}");
    }

    #[test]
    fn sso_without_providers_says_so() {
        let out = dump("sso_no_providers");
        assert!(out.contains("Single sign-on"), "{out}");
        assert!(out.contains("(no providers listed)"), "{out}");
    }

    #[test]
    fn script_sign_in_loads_the_server() {
        let out =
            scripted("click \"text_input\"\ntype \"matrix.example.org\"\nclick \"Continue\"\n");
        assert!(out.contains("msg: Submit"), "{out}");
        assert!(out.contains("cmd: Session(FetchServerInfo"), "{out}");
        assert!(out.contains("Single sign-on"), "{out}");
    }

    #[test]
    fn script_unreachable_server_shows_network_error() {
        let out = scripted("click \"text_input\"\ntype \"fail.example.org\"\nclick \"Continue\"\n");
        assert!(out.contains("Can't reach the server"), "{out}");
        assert!(!out.contains("Single sign-on"), "{out}");
    }

    #[test]
    fn dark_theme_changes_shot_pixels() {
        let _serial = ACTIVE_TOKENS.lock().unwrap_or_else(PoisonError::into_inner);
        let page = build("loaded");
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
