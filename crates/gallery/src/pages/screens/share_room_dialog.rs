//! Gallery page of the share-room dialog (F54). The page keeps the dialog state: its messages
//! (Copy, Close) are applied to it, and the alias lookup it queues is answered by a fake core, as
//! the app would answer it. Fixtures are plain data; no network.

use iced::widget::Space;
use iced::{Element, Length};
use lattice_core::api::rooms::{RoomAliases, RoomsCmd, RoomsEvt};
use lattice_core::api::{Command, Event, RoomId};
use ui::screens::dialogs::share_room::{Message, State};
use ui::widgets::modal;

use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `alias` (the room has a canonical alias: the link names it, with its QR
/// code under it), `room_id` (no alias: the link names the room ID, with the servers it is joined
/// through, and its QR code), `copied` (the alias link was copied: the button says Copied) and
/// `pending` (the core has not answered the lookup yet: no link, no QR code).
pub fn page() -> Page {
    Page {
        name: "share_room_dialog",
        fixtures: &["alias", "room_id", "copied", "pending"],
        build,
    }
}

/// Height of the base the dialog is centred over, in logical pixels.
const BASE_HEIGHT: f32 = 640.0;

/// The room shared, its canonical alias (when it has one), and the servers of its ID link.
const ROOM: &str = "!design:lattice.test";
const ALIAS: &str = "#design:lattice.test";
const VIA: [&str; 2] = ["lattice.test", "other.test"];

/// The core's answer to the alias lookup, for `fixture`: the alias, or none.
fn canonical(fixture: &str) -> Option<&'static str> {
    match fixture {
        "room_id" => None,
        _ => Some(ALIAS),
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    Box::new(open(fixture))
}

/// The page for `fixture`, opened and answered as the fixture says.
fn open(fixture: &str) -> ShareRoomPage {
    let mut state = State::default();
    state.open(
        RoomId::from(ROOM),
        VIA.iter().map(|server| (*server).to_owned()).collect(),
    );
    let canonical = canonical(fixture);
    let answered = fixture != "pending";
    let mut log = settle(&mut state, canonical, answered);
    if fixture == "copied" {
        state.update(Message::Copy);
        // The clipboard write is the app's: the page only notes that it was asked.
        log.push(format!("clipboard: {:?}", state.take_clipboard()));
    }
    ShareRoomPage {
        state,
        canonical,
        answered,
        log,
    }
}

/// Sends the commands the dialog queued to the fake core, and returns their log. When `answered`
/// is false, the core does not answer them (the page stays pending).
fn settle(state: &mut State, canonical: Option<&'static str>, answered: bool) -> Vec<String> {
    let mut log = Vec::new();
    for command in state.take_outbox() {
        log.push(format!("cmd: {command:?}"));
        if !answered {
            continue;
        }
        if let Some(event) = answer(&command, canonical) {
            state.on_event(&event);
        }
    }
    log
}

/// The core's answer to a command: only the alias lookup is answered.
fn answer(command: &Command, canonical: Option<&'static str>) -> Option<Event> {
    match command {
        Command::Rooms(RoomsCmd::GetAliases { request, room }) => {
            Some(Event::Rooms(RoomsEvt::Aliases {
                request: *request,
                aliases: RoomAliases {
                    room: room.clone(),
                    canonical: canonical.map(str::to_owned),
                    published: Vec::new(),
                    local: Vec::new(),
                },
            }))
        }
        _ => None,
    }
}

/// The page: the dialog over an empty base, its messages wrapped as [`PageMsg`], and the log
/// of its commands.
struct ShareRoomPage {
    state: State,
    /// The canonical alias the fake core answers with.
    canonical: Option<&'static str>,
    /// Whether the fake core answers the commands (not in the `pending` fixture).
    answered: bool,
    /// Commands queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl PageView for ShareRoomPage {
    fn view(&self) -> Element<'_, PageMsg> {
        // The base gives the page its height: the dialog is centred over it.
        modal::modal(
            Space::new().width(Length::Fill).height(BASE_HEIGHT).into(),
            self.state.dialog(PageMsg::new),
            None,
        )
    }

    /// Applies a dialog message, then answers the commands it queued and logs them. The copy
    /// is logged with the text the app would write to the clipboard.
    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        self.state.update(message.clone());
        if let Some(text) = self.state.take_clipboard() {
            self.log.push(format!("clipboard: {text:?}"));
        }
        let log = settle(&mut self.state, self.canonical, self.answered);
        self.log.extend(log);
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

    #[test]
    fn alias_fixture_links_the_alias() {
        let out = dump("alias");
        for wanted in [
            "Share room",
            "https://matrix.to/#/#design:lattice.test",
            "Copy link",
            "Close",
        ] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
        assert!(!out.contains("?via="), "an alias link names no via: {out}");
        assert!(!out.contains("Copied"), "{out}");
    }

    #[test]
    fn room_id_fixture_links_the_room_id_with_via() {
        let out = dump("room_id");
        assert!(
            out.contains(
                "https://matrix.to/#/!design:lattice.test?via=lattice.test&via=other.test"
            ),
            "{out}"
        );
        assert!(out.contains("Copy link"), "{out}");
    }

    #[test]
    fn copied_fixture_writes_the_link_and_says_copied() {
        let out = dump("copied");
        assert!(out.contains("Copied"), "{out}");
        assert!(!out.contains("Copy link"), "{out}");
        let mut page = build("copied");
        let log = page.take_log();
        assert!(
            log.iter()
                .any(|line| line.contains("clipboard: Some(\"https://matrix.to/#/#design")),
            "{log:?}"
        );
    }

    #[test]
    fn alias_and_room_id_fixtures_have_a_qr_code() {
        assert!(
            open("alias").state.has_qr(),
            "the alias link has its QR code"
        );
        assert!(
            open("room_id").state.has_qr(),
            "the ID link has its QR code"
        );
        assert!(
            open("copied").state.has_qr(),
            "the copied link keeps its QR code"
        );
    }

    #[test]
    fn pending_fixture_has_no_link_and_no_qr_code() {
        let out = dump("pending");
        assert!(out.contains("Share room"), "{out}");
        assert!(!out.contains("https://matrix.to"), "{out}");
        let mut pending = open("pending");
        assert!(
            !pending.state.has_qr(),
            "no QR code before the link is known"
        );
        let log = pending.take_log();
        assert!(
            log.iter()
                .any(|line| line.starts_with("cmd: Rooms(GetAliases")),
            "{log:?}"
        );
    }
}
