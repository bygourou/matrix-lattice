//! Gallery page of the room list (W6, tasks 6.3a1 and 6.3a2). The page keeps the screen state:
//! its messages (selection moves, the list's scroll and measures, the header and the context
//! menu) are applied to it, and the commands the screen queues are logged. Fixtures are plain
//! `core_api` data; no network.

use core_api::extras::{Folder, FolderCount, FolderId, RoomFoldersEvt};
use core_api::rooms::{RoomListFilter, RoomsCmd, SyncStatus};
use core_api::{Area, Command, ErrorKind, Event, ExtrasEvt, FeatureId, ListDiff, RoomId, RoomsEvt};
use iced::widget::container;
use iced::{Element, Point};
use ui::extensions::{ExtCtx, Extensions};
use ui::screens::extras;
use ui::screens::room_list::{Message, RoomAction, State};
use ui::widgets::avatar::set_streamer_mode;

use crate::fixtures::screens::room_list as fixtures;
use crate::pages::extras::room_folders::{count, folder};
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
/// `space_picker_error` (the move refused). With the Room folders & labels mod: `folders` (one
/// shown, with the badges), `folders_menu` (the options menu open),
/// `folders_room_menu` (the menu of a room open), `folders_none`, `folders_many` (collapsed, long names), `folders_all`
/// (the same, expanded), `folders_empty`, `folders_read` (all read) and `folders_narrow`, at the
/// width of the real room list.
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
            "folders",
            "folders_menu",
            "folders_room_menu",
            "folders_none",
            "folders_many",
            "folders_all",
            "folders_empty",
            "folders_read",
            "folders_narrow",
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
            "context_menu" | "folders_room_menu" => {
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
    let mut extras = extras::State::default();
    if fixture.starts_with("folders") {
        show_folders(&mut state, &mut extras, fixture);
    }
    let width = match fixture {
        "folders_narrow" => Some(NARROW),
        _ => fixture.starts_with("folders").then_some(USUAL),
    };
    Box::new(RoomListPage {
        state,
        extensions: ui::extensions::new(),
        extras,
        width,
        log: Vec::new(),
        streamer: fixture == "streamer",
    })
}

/// The usual width of the room list, and its narrowest, in logical pixels.
const USUAL: f32 = 320.0;
const NARROW: f32 = 224.0;

/// Switches the Room folders & labels mod on with the folders of the fixture.
fn show_folders(state: &mut State, extras: &mut extras::State, fixture: &str) {
    let long = "Customers and partners in Europe";
    let names: &[&str] = match fixture {
        "folders_none" => &[],
        "folders_many" | "folders_all" | "folders_narrow" => {
            &["Work", long, "Family", "Games 🎮", "Reading", "Travel"]
        }
        _ => &["Work", "Family", "Games 🎮"],
    };
    let mut folders: Vec<Folder> = (1..)
        .zip(names)
        .map(|(id, name)| folder(id, name))
        .collect();
    let mut counts: Vec<FolderCount> = (1..)
        .zip(names)
        .map(|(id, _)| count(id, if fixture == "folders_empty" { 0 } else { 4 }))
        .collect();
    if let [_, family, games, ..] = counts.as_mut_slice() {
        (family.unread, family.highlights) = (12, 2);
        games.unread = 5;
    }
    if let Some(reading) = counts.get_mut(4) {
        reading.dot = true;
    }
    if fixture == "folders_read" {
        folders[0].fill.unread_only = true;
    }
    if matches!(fixture, "folders_empty" | "folders_read") {
        let _ = state.on_diff(ListDiff::Reset(Vec::new()));
    }
    extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: vec![FeatureId::RoomFolders],
    }));
    extras.on_event(
        &RoomFoldersEvt::Folders {
            request: None,
            folders,
            labels: Vec::new(),
            rooms: Vec::new(),
        }
        .into(),
    );
    extras.on_event(&RoomFoldersEvt::Counts { counts }.into());
    // Showing a folder closes the open menu.
    if !matches!(fixture, "folders_none" | "folders_room_menu") {
        let _ = state.update(Message::Folder(Some(FolderId(1))));
    }
    let _ = state.update(Message::SortMenu(fixture == "folders_menu"));
    let _ = state.update(Message::FoldersExpanded(fixture == "folders_all"));
    let _ = state.take_outbox();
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
    /// Commands queued since the last [`PageView::take_log`].
    log: Vec<String>,
    /// Whether the streamer mode is on for this page (the `streamer` fixture).
    streamer: bool,
    /// The width of the list, the whole page by default.
    width: Option<f32>,
}

impl PageView for RoomListPage {
    fn view(&self) -> Element<'_, PageMsg> {
        // The harness holds its render lock around the view: the flag is set for this render.
        set_streamer_mode(self.streamer);
        let ctx = ExtCtx::new(&self.extras);
        let view = self
            .state
            .view(&self.extensions, &ctx, ui::t!("w6-spaces-home"))
            .map(map_message);
        match self.width {
            Some(width) => container(view).width(width).into(),
            None => view,
        }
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
fn map_message(message: ui::screens::room_list::Message) -> PageMsg {
    use ui::screens::room_list::Message;
    match message {
        Message::App(_) | Message::Ext(_) | Message::ToExtras(_) => PageMsg::new(Other),
        message => PageMsg::new(message),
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
    fn folders_show_their_badge_and_why_the_list_is_empty() {
        for (fixture, shown) in [
            ("folders", "Family, 12 unread messages"),
            ("folders_menu", "Edit folder…"),
            ("folders_room_menu", "Folders and labels…"),
            ("folders_none", "New folder"),
            ("folders_many", "Show all folders"),
            ("folders_all", "Reading, unread"),
            ("folders_empty", "Add rooms"),
            ("folders_read", "Nothing unread in this folder"),
        ] {
            let out = dump(fixture);
            assert!(out.contains(shown), "{fixture}: {out}");
        }
        assert!(!dump("folders_many").contains("Reading"));
        assert!(!dump("default").contains("New folder"), "the mod is off");
        assert!(!dump("context_menu").contains("Folders and labels"));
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
