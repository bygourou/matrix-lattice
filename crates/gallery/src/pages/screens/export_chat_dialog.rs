//! Gallery page of the export chat dialog (W11). The page keeps the dialog state: its messages are
//! applied to it, the save dialog is answered at once with a fixed file name, and the commands
//! it queues are answered by a fake core as the app would answer them. Fixtures are plain data;
//! no file is written and no network is used.

use std::path::PathBuf;

use iced::widget::Space;
use iced::{Element, Length};
use lattice_core::api::rooms::{RoomsCmd, RoomsEvt};
use lattice_core::api::{Area, Command, ErrorKind, Event, RequestId, RoomId};
use ui::screens::dialogs::export_chat::{Message, State};
use ui::widgets::modal;

use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `idle` (the form, defaults), `running` (the core is writing: 42
/// events read) and `error` (the export failed: the network could not be reached).
pub fn page() -> Page {
    Page {
        name: "export_chat_dialog",
        fixtures: &["idle", "running", "error"],
        build,
    }
}

/// Height of the base the dialog is centred over, in logical pixels.
const BASE_HEIGHT: f32 = 640.0;

/// The room exported, its name, and the local date of the export.
const ROOM: &str = "!design:lattice.test";
const ROOM_NAME: &str = "Design";
const DATE: &str = "2026-11-27";

/// Events the fixture `running` has read so far.
const RUNNING_EVENTS: u32 = 42;

fn build(fixture: &str) -> Box<dyn PageView> {
    Box::new(open(fixture))
}

/// The page for `fixture`, opened and driven as the fixture says.
fn open(fixture: &str) -> ExportChatPage {
    let mut state = State::default();
    state.open(RoomId::from(ROOM), ROOM_NAME.to_owned(), DATE.to_owned());
    let mut log = Vec::new();
    match fixture {
        "running" | "error" => {
            // Export, then the save dialog answers with a file: the export is under way.
            state.update(Message::Export);
            if let Some(name) = state.take_save_request() {
                log.push(format!("save: {name}"));
            }
            state.path_chosen(Some(PathBuf::from(format!("/exports/{ROOM_NAME}.zip"))));
            let request = settle(&mut state, &mut log);
            if let Some(request) = request {
                let event = if fixture == "running" {
                    Event::Rooms(RoomsEvt::ExportProgress {
                        request,
                        events: RUNNING_EVENTS,
                    })
                } else {
                    Event::Error {
                        area: Area::Rooms,
                        request: Some(request),
                        kind: ErrorKind::Network,
                    }
                };
                state.on_event(&event);
            }
        }
        _ => {}
    }
    ExportChatPage { state, log }
}

/// Logs the commands the dialog queued and answers none of them (the fake core only starts the
/// export). Returns the request of the export, if one was queued.
fn settle(state: &mut State, log: &mut Vec<String>) -> Option<RequestId> {
    let mut request = None;
    for command in state.take_outbox() {
        log.push(format!("cmd: {command:?}"));
        if let Command::Rooms(RoomsCmd::ExportChat { request: sent, .. }) = command {
            request = Some(sent);
        }
    }
    request
}

/// The page: the dialog over an empty base, its messages wrapped as [`PageMsg`], and the log of
/// what the dialog asked and queued.
struct ExportChatPage {
    state: State,
    /// Requests and commands since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl PageView for ExportChatPage {
    fn view(&self) -> Element<'_, PageMsg> {
        // The base gives the page its height: the dialog is centred over it.
        modal::modal(
            Space::new().width(Length::Fill).height(BASE_HEIGHT).into(),
            self.state.dialog(PageMsg::new),
            None,
        )
    }

    /// Applies a dialog message. An Export asks the save dialog: the page answers it at once with
    /// a file name, as a user who picks a file would.
    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        self.state.update(message.clone());
        if let Some(name) = self.state.take_save_request() {
            self.log.push(format!("save: {name}"));
            self.state
                .path_chosen(Some(PathBuf::from(format!("/exports/{name}"))));
        }
        let _ = settle(&mut self.state, &mut self.log);
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness;

    /// The whole tree of the page.
    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript_capped(page.as_mut(), None, 0).expect("dump")
    }

    /// The radio labels of an enabled group are drawn by the radio widget, which the dump does
    /// not list: the idle form is checked on its text and fields only.
    #[test]
    fn idle_fixture_shows_the_form_with_its_defaults() {
        let out = dump("idle");
        for wanted in [
            "Export Chat",
            "Format",
            "Include Attachments",
            "Size limit (MB)",
            "Cancel",
            "Export",
        ] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
        assert!(!out.contains("Number of messages"), "{out}");
    }

    #[test]
    fn running_fixture_shows_the_progress_and_cancel() {
        let out = dump("running");
        assert!(out.contains("Exporting"), "{out}");
        assert!(out.contains("42 events"), "{out}");
        // The form stays on screen, frozen: its labels are drawn as text.
        assert!(out.contains("HTML"), "{out}");
        assert!(out.contains("Include Attachments"), "{out}");
    }

    #[test]
    fn error_fixture_shows_the_failure_and_close() {
        let out = dump("error");
        assert!(out.contains("the server could not be reached"), "{out}");
        assert!(out.contains("Close"), "{out}");
    }

    #[test]
    fn running_fixture_queues_the_export() {
        let mut page = build("running");
        let log = page.take_log();
        assert!(log.iter().any(|line| line.starts_with("save: ")), "{log:?}");
        assert!(
            log.iter()
                .any(|line| line.starts_with("cmd: Rooms(ExportChat")),
            "{log:?}"
        );
    }
}
