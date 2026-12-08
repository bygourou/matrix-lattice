//! Gallery page of the room list (W6, tasks 6.3a1 and 6.3a2). The page keeps the screen state:
//! its messages (selection moves, the list's scroll and measures, the header and the context
//! menu) are applied to it, and the commands the screen queues are logged. Fixtures are plain
//! `lattice_core::api` data; no network.

use iced::{Element, Point};
use lattice_core::api::rooms::{RoomListFilter, RoomsCmd, SyncStatus};
use lattice_core::api::{Area, Command, ErrorKind, Event, ListDiff, RoomId, RoomsEvt};
use ui::app;
use ui::extensions::{ExtCtx, Extensions};
use ui::screens::room_list::{Message, RoomAction, State};
use ui::screens::{call, extras};
use ui::widgets::avatar::set_streamer_mode;

use crate::fixtures::screens::room_list as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `default`, `selected` (the second row selected), `filtered` (the
/// Unread chip selected), `context_menu` (the context menu open on the first row),
/// `leave_confirm` (the leave confirmation open on the first row), `long` (500 rows, to check
/// that only the visible rows are drawn), `empty` (no rows), `syncing` (no rows yet, the first
/// sync response is awaited: spinner and "Syncing…"), `syncing_cached` (rows from the cache while
/// the sync connects: no placeholder), `streamer` (the default rows with
/// the Streamer mode on: no names, no avatars, no previews), and the "Add to space" dialog of the
/// first row: `space_picker` (loaded), `space_picker_move` ("Move to space", the list's space
/// left out), `space_picker_loading`, `space_picker_empty` (no space to add to) and
/// `space_picker_error` (the move refused).
pub fn page() -> Page {
    Page {
        name: "room_list",
        fixtures: &[
            "default",
            "selected",
            "filtered",
            "context_menu",
            "leave_confirm",
            "long",
            "empty",
            "syncing",
            "syncing_cached",
            "streamer",
            "space_picker",
            "space_picker_move",
            "space_picker_loading",
            "space_picker_empty",
            "space_picker_error",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut state = State::default();
    state.init();
    // The fixture is already loaded: the first query is not logged.
    let _ = state.take_outbox();
    let rooms = fixtures::rooms(fixture);
    let first = rooms.first().map(|room| room.id.clone());
    let _ = state.on_diff(ListDiff::Reset(rooms));
    if matches!(fixture, "syncing" | "syncing_cached") {
        state.on_event(&Event::Rooms(RoomsEvt::SyncState(SyncStatus::Connecting)));
    }
    if fixture == "selected" {
        let _ = state.update(Message::SelectNext);
        let _ = state.update(Message::SelectNext);
    }
    if fixture == "filtered" {
        let _ = state.update(Message::Filter(RoomListFilter::Unread));
        let _ = state.take_outbox();
    }
    if let Some(first) = first {
        match fixture {
            "context_menu" => {
                let _ = state.update(Message::OpenMenu(first, Point::new(40.0, 120.0)));
            }
            "leave_confirm" => {
                let _ = state.update(Message::MenuAction(first, RoomAction::Leave));
            }
            "space_picker"
            | "space_picker_move"
            | "space_picker_loading"
            | "space_picker_empty"
            | "space_picker_error" => open_space_picker(&mut state, first, fixture),
            _ => {}
        }
    }
    Box::new(RoomListPage {
        state,
        extensions: Extensions::new(),
        extras: extras::State::default(),
        call: call::State,
        log: Vec::new(),
        streamer: fixture == "streamer",
    })
}

/// Opens the "Add to space" (or "Move to space") dialog of `room`, and answers its request the
/// way the core would for the fixture. The list's space is "Lattice HQ" in the move fixture.
fn open_space_picker(state: &mut State, room: RoomId, fixture: &str) {
    let action = if fixture == "space_picker_move" {
        RoomAction::MoveToSpace
    } else {
        RoomAction::AddToSpace
    };
    let _ = state.update(Message::MenuAction(room.clone(), action));
    let Some(request) = take_request(state, |command| match command {
        Command::Rooms(RoomsCmd::SpaceTargets { request, .. }) => Some(*request),
        _ => None,
    }) else {
        return;
    };
    if fixture == "space_picker_loading" {
        return;
    }
    let spaces = if fixture == "space_picker_empty" {
        Vec::new()
    } else {
        fixtures::spaces()
    };
    let current = (fixture == "space_picker_move").then(|| RoomId::from("!hq:fixture"));
    state.on_event(&Event::Rooms(RoomsEvt::SpaceTargets {
        request,
        room,
        current,
        spaces,
    }));
    if fixture == "space_picker_error" {
        let _ = state.update(Message::PickSpace(0));
        let _ = state.update(Message::ConfirmSpacePicker);
        if let Some(request) = take_request(state, |command| match command {
            Command::Rooms(RoomsCmd::MoveToSpace { request, .. }) => Some(*request),
            _ => None,
        }) {
            state.on_event(&Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::Forbidden,
            });
        }
    }
}

/// The first command of the outbox that `pick` accepts; the outbox is emptied.
fn take_request<T>(state: &mut State, pick: impl Fn(&Command) -> Option<T>) -> Option<T> {
    state.take_outbox().iter().find_map(pick)
}

/// The page: the screen, the extension registries it draws its menus from, its messages
/// wrapped as [`PageMsg`], and the log of its commands.
struct RoomListPage {
    state: State,
    extensions: Extensions,
    extras: extras::State,
    call: call::State,
    /// Commands queued since the last [`PageView::take_log`].
    log: Vec<String>,
    /// Whether the streamer mode is on for this page (the `streamer` fixture).
    streamer: bool,
}

impl PageView for RoomListPage {
    fn view(&self) -> Element<'_, PageMsg> {
        // The harness holds its render lock around the view: the flag is set for this render.
        set_streamer_mode(self.streamer);
        let ctx = ExtCtx {
            extras: &self.extras,
            call: &self.call,
        };
        self.state
            .view(&self.extensions, &ctx, ui::t!("w6-spaces-home"))
            .map(map_message)
    }

    /// Applies a screen message. The commands it queued are logged; nothing answers them.
    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        // The list's follow-up task (scrolling) is not run: the gallery has no runtime.
        let _ = self.state.update(message.clone());
        for command in self.state.take_outbox() {
            self.log.push(format!("cmd: {command:?}"));
        }
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

/// Wraps an app message the screen emits: the room list's own messages keep their type, the
/// others (none is drawn by this page) become [`Other`].
fn map_message(message: app::Message) -> PageMsg {
    match message {
        app::Message::RoomList(message) => PageMsg::new(message),
        _ => PageMsg::new(Other),
    }
}

/// An app message the room list page does not handle.
#[derive(Debug)]
struct Other;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness;

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript(page.as_mut(), None).expect("dump")
    }

    #[test]
    fn streamer_fixture_hides_names_and_previews() {
        let out = dump("streamer");
        assert!(!out.contains("Alice Martin"), "{out}");
        assert!(!out.contains("Design review"), "{out}");
        assert!(!out.contains("Are you coming to the meeting?"), "{out}");
        assert!(out.contains(ui::screens::extras::streamer::MASK), "{out}");
    }

    // The enabled radio labels are not in the transcript (iced draws them as radio primitives),
    // so these check the dialog's title and action; the spaces offered are checked in ui.
    #[test]
    fn space_picker_is_the_add_dialog() {
        let out = dump("space_picker");
        assert!(
            out.contains(ui::t!("w16-space-add-title").as_str()),
            "{out}"
        );
        assert!(
            out.contains(ui::t!("w16-space-add-action").as_str()),
            "{out}"
        );
    }

    #[test]
    fn space_picker_move_is_the_move_dialog() {
        let out = dump("space_picker_move");
        assert!(
            out.contains(ui::t!("w16-space-move-title").as_str()),
            "{out}"
        );
        assert!(
            out.contains(ui::t!("w16-space-move-action").as_str()),
            "{out}"
        );
    }

    #[test]
    fn space_picker_loading_says_so() {
        let out = dump("space_picker_loading");
        assert!(out.contains(ui::t!("w16-space-loading").as_str()), "{out}");
    }

    #[test]
    fn space_picker_empty_says_why() {
        let out = dump("space_picker_empty");
        assert!(out.contains(ui::t!("w16-space-empty").as_str()), "{out}");
    }

    #[test]
    fn space_picker_error_shows_the_refusal() {
        let out = dump("space_picker_error");
        assert!(
            out.contains(ui::t!("w16-space-error-forbidden").as_str()),
            "{out}"
        );
    }

    #[test]
    fn default_lists_every_room_name() {
        let out = dump("default");
        for wanted in [
            "Alice Martin",
            "Team Lattice",
            "Design review",
            "Weekend plans",
            "New room",
            "Announcements",
        ] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
    }

    #[test]
    fn invite_is_styled_as_an_invite() {
        let out = dump("default");
        assert!(out.contains("Invited"), "{out}");
        assert!(!out.contains("Invitation to the design review"), "{out}");
    }

    #[test]
    fn large_unread_counts_cap_at_999_plus() {
        let out = dump("default");
        assert!(out.contains("999+"), "{out}");
    }

    #[test]
    fn long_list_draws_only_the_first_rows() {
        let out = dump("long");
        assert!(out.contains("Room 0"), "{out}");
        assert!(!out.contains("Room 499"), "{out}");
    }

    #[test]
    fn syncing_empty_list_says_syncing() {
        let out = dump("syncing");
        assert!(out.contains("Syncing…"), "{out}");
    }

    #[test]
    fn syncing_with_cached_rooms_keeps_the_rows_and_no_placeholder() {
        let out = dump("syncing_cached");
        assert!(out.contains("Alice Martin"), "{out}");
        assert!(!out.contains("Syncing…"), "{out}");
    }

    #[test]
    fn empty_list_says_nothing_once_sync_runs() {
        let out = dump("empty");
        assert!(!out.contains("Syncing…"), "{out}");
    }

    #[test]
    fn empty_list_draws_no_room() {
        let out = dump("empty");
        assert!(!out.contains("Alice Martin"), "{out}");
    }

    #[test]
    fn default_shows_the_first_header_chips_and_the_toggle() {
        let out = dump("default");
        for wanted in ["Unread", "People", "Rooms", "Show all filters"] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
        assert!(!out.contains("Favourites"), "{out}");
    }

    #[test]
    fn context_menu_fixture_lists_the_room_entries() {
        let out = dump("context_menu");
        for wanted in [
            "Mark as read",
            "Notifications",
            "All messages",
            "Settings",
            "Leave",
        ] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
    }

    #[test]
    fn leave_confirm_fixture_asks_before_leaving() {
        let out = dump("leave_confirm");
        for wanted in [
            "Leave room?",
            "Are you sure you want to leave Alice Martin?",
            "Cancel",
        ] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
    }
}
