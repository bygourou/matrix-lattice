//! Server info (reference slice, W5.1) (W5): type a homeserver, see what it supports.
//!
//! The screen never talks to the core. `update` queues [`Command`]s, the app sends what
//! [`State::take_outbox`] returns, and the core's answers come back to [`State::on_event`].

mod view;

use iced::{Element, Task};
use lattice_core::api::session::ServerInfo;
use lattice_core::api::{Command, ErrorKind, Event, RequestId, SessionCmd, SessionEvt};

/// Screen state.
#[derive(Debug, Default)]
pub struct State {
    /// The server name or URL typed by the user.
    server: String,
    /// Where the last check stands.
    status: Status,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
}

/// The state of the last check.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
enum Status {
    /// Nothing checked yet.
    #[default]
    Idle,
    /// Waiting for the answer to `request`.
    Loading { request: RequestId },
    /// The homeserver answered.
    Loaded(ServerInfo),
    /// The check failed.
    Failed(ErrorKind),
}

/// Screen messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// The user typed in the server field.
    ServerChanged(String),
    /// The user pressed Continue (or Enter in the field).
    Submit,
}

impl State {
    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::ServerChanged(server) => {
                self.server = server;
                // The answer to the check of the old server is dropped: `on_event` only
                // accepts answers while Loading. A finished check keeps its result.
                if matches!(self.status, Status::Loading { .. }) {
                    self.status = Status::Idle;
                }
            }
            Message::Submit => self.submit(),
        }
        Task::none()
    }

    /// Queues a fetch of the trimmed server name. Nothing happens for a blank name or while
    /// a check is already running.
    fn submit(&mut self) {
        let server = self.server.trim();
        if server.is_empty() || matches!(self.status, Status::Loading { .. }) {
            return;
        }
        let request = RequestId::next();
        self.outbox
            .push(Command::Session(SessionCmd::FetchServerInfo {
                request,
                server: server.to_owned(),
            }));
        self.status = Status::Loading { request };
    }

    /// Takes the commands to send to the core. The app calls this after each update.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Applies a core event. Only the answer to the pending check counts; other events
    /// and answers to older checks are ignored.
    pub fn on_event(&mut self, event: &Event) {
        let Status::Loading { request: pending } = self.status else {
            return;
        };
        self.status = match event {
            Event::Session(SessionEvt::ServerInfo { request, info }) if *request == pending => {
                Status::Loaded(info.clone())
            }
            Event::Error {
                request: Some(request),
                kind,
                ..
            } if *request == pending => Status::Failed(kind.clone()),
            _ => return,
        };
    }

    /// Renders the screen.
    pub fn view(&self) -> Element<'_, Message> {
        view::view(self)
    }
}

#[cfg(test)]
mod tests {
    use lattice_core::api::Area;
    use lattice_core::api::session::{LoginFlow, ServerCapabilities, SsoProvider};

    use super::*;

    fn info() -> ServerInfo {
        ServerInfo {
            oidc_issuer: None,
            homeserver_url: "https://matrix.example.org".to_owned(),
            versions: vec!["v1.11".to_owned()],
            login_flows: vec![LoginFlow::Sso {
                providers: vec![SsoProvider {
                    id: "github".to_owned(),
                    name: "GitHub".to_owned(),
                }],
            }],
            capabilities: ServerCapabilities::default(),
        }
    }

    fn typed(server: &str) -> State {
        let mut state = State::default();
        let _ = state.update(Message::ServerChanged(server.to_owned()));
        state
    }

    /// The request of the single queued fetch, after checking the outbox holds only it.
    fn only_fetch(state: &mut State) -> (RequestId, String) {
        match state.take_outbox().as_slice() {
            [Command::Session(SessionCmd::FetchServerInfo { request, server })] => {
                (*request, server.clone())
            }
            other => panic!("expected one fetch, got {other:?}"),
        }
    }

    #[test]
    fn submit_blank_server_sends_nothing() {
        let mut state = typed("   ");
        let _ = state.update(Message::Submit);
        assert!(state.take_outbox().is_empty());
        assert_eq!(state.status, Status::Idle);
    }

    #[test]
    fn submit_queues_fetch_command_with_trimmed_server() {
        let mut state = typed("  matrix.org \n");
        let _ = state.update(Message::Submit);
        let (request, server) = only_fetch(&mut state);
        assert_eq!(server, "matrix.org");
        assert_eq!(state.status, Status::Loading { request });
    }

    #[test]
    fn matching_server_info_event_loads() {
        let mut state = typed("matrix.org");
        let _ = state.update(Message::Submit);
        let (request, _) = only_fetch(&mut state);
        state.on_event(&Event::Session(SessionEvt::ServerInfo {
            request,
            info: info(),
        }));
        assert_eq!(state.status, Status::Loaded(info()));
    }

    #[test]
    fn stale_request_is_ignored() {
        let mut state = typed("matrix.org");
        let _ = state.update(Message::Submit);
        let (request, _) = only_fetch(&mut state);
        let stale = RequestId::next();
        assert_ne!(stale, request);
        state.on_event(&Event::Session(SessionEvt::ServerInfo {
            request: stale,
            info: info(),
        }));
        state.on_event(&Event::Error {
            area: Area::Session,
            request: Some(stale),
            kind: ErrorKind::Network,
        });
        assert_eq!(state.status, Status::Loading { request });
    }

    #[test]
    fn matching_error_event_fails() {
        let mut state = typed("matrix.org");
        let _ = state.update(Message::Submit);
        let (request, _) = only_fetch(&mut state);
        state.on_event(&Event::Error {
            area: Area::Session,
            request: Some(request),
            kind: ErrorKind::Network,
        });
        assert_eq!(state.status, Status::Failed(ErrorKind::Network));
    }

    #[test]
    fn submit_while_loading_does_not_queue_second_command() {
        let mut state = typed("matrix.org");
        let _ = state.update(Message::Submit);
        let _ = state.update(Message::Submit);
        let _ = only_fetch(&mut state);
    }

    #[test]
    fn edit_during_loading_drops_late_answer() {
        let mut state = typed("matrix.org");
        let _ = state.update(Message::Submit);
        let (request, _) = only_fetch(&mut state);
        let _ = state.update(Message::ServerChanged("other.org".to_owned()));
        state.on_event(&Event::Session(SessionEvt::ServerInfo {
            request,
            info: info(),
        }));
        assert_eq!(state.status, Status::Idle);
    }

    #[test]
    fn edit_after_loaded_keeps_info() {
        let mut state = typed("matrix.org");
        let _ = state.update(Message::Submit);
        let (request, _) = only_fetch(&mut state);
        state.on_event(&Event::Session(SessionEvt::ServerInfo {
            request,
            info: info(),
        }));
        let _ = state.update(Message::ServerChanged("other.org".to_owned()));
        assert_eq!(state.status, Status::Loaded(info()));
    }

    #[test]
    fn failed_then_resubmit_queues_command() {
        let mut state = typed("matrix.org");
        let _ = state.update(Message::Submit);
        let (request, _) = only_fetch(&mut state);
        state.on_event(&Event::Error {
            area: Area::Session,
            request: Some(request),
            kind: ErrorKind::Network,
        });
        let _ = state.update(Message::Submit);
        let (again, server) = only_fetch(&mut state);
        assert_ne!(again, request);
        assert_eq!(server, "matrix.org");
        assert_eq!(state.status, Status::Loading { request: again });
    }

    #[test]
    fn loaded_then_resubmit_queues_command() {
        let mut state = typed("matrix.org");
        let _ = state.update(Message::Submit);
        let (request, _) = only_fetch(&mut state);
        state.on_event(&Event::Session(SessionEvt::ServerInfo {
            request,
            info: info(),
        }));
        let _ = state.update(Message::Submit);
        let (again, _) = only_fetch(&mut state);
        assert_ne!(again, request);
        assert_eq!(state.status, Status::Loading { request: again });
    }

    #[test]
    fn error_event_without_request_is_ignored() {
        let mut state = typed("matrix.org");
        let _ = state.update(Message::Submit);
        let (request, _) = only_fetch(&mut state);
        state.on_event(&Event::Error {
            area: Area::Session,
            request: None,
            kind: ErrorKind::Network,
        });
        assert_eq!(state.status, Status::Loading { request });
    }
}
