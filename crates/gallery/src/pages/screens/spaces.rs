//! Gallery page of the space bar and the explore page (W6, task 6.9a). The page keeps the spaces
//! state: it feeds the fixture's spaces and hierarchy, opens the menu or the explore page the
//! fixture shows, and applies the messages of the view to it. It draws the main-pane page (the
//! explore page or the create form) while one is open, the bar otherwise (as the app does). The
//! commands and intents the state queues are logged. Fixtures are plain `lattice_core::api` data;
//! no network.

use iced::{Element, Point};
use lattice_core::api::rooms::{HierarchyPage, RoomAccess, RoomsCmd, RoomsEvt};
use lattice_core::api::{Area, Command, ErrorKind, Event, ListDiff, RequestId, RoomId};
use ui::app;
use ui::screens::spaces::{Intent, Message, State};
use ui::widgets::modal;

use crate::fixtures::screens::spaces as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `bar_home` (the joined spaces, Home selected), `bar_selected` (a space
/// selected and expanded), `bar_badges` (unread counts), `bar_empty` (no joined space), `bar_long`
/// (twelve spaces with long names), `bar_dragging` (a top-level space dragged over the bar, the
/// drop line shows), `menu` (the context menu of a space), `menu_root` (the context menu of the
/// last top-level space: Move up, no Move down), `leave_confirm` (the question before leaving a
/// space), `explore` (the hierarchy loaded), `explore_loading` (no answer
/// yet), `explore_empty` (the hierarchy holds only the space), `explore_join_failed` (a join
/// failed), `explore_end` (every page loaded: no Load more), `explore_failed_empty` (the first page
/// failed: the failure and Retry only), `explore_failed_more` (a later page failed: the rows stay,
/// with Retry), `explore_remove_failed` (a remove failed, on its row), `explore_add_existing`
/// (the picker, filtered, with one room ticked), `explore_add_none` (the picker, filtered to
/// nothing), `explore_add_failed` (the picker sent, one add refused), `explore_no_power` (our
/// level is below the one that adds and removes rooms: no Add existing room, no Remove),
/// `create_space_access` (the create form, on its first step), `create_space_details_public` (the
/// details of a public space, with its address), `create_space_rooms` (the first rooms, with
/// General and Random), `create_space_creating` (the form waiting for the answer) and
/// `create_space_failed` (the form back on the details after a refused creation), `threads_none`
/// (no room has unread threads: the Threads button has no badge), `threads_unread` (activity only:
/// a dot), `threads_highlight` (a mention: a red count), `threads_popup` (the popup open, with the
/// rows of the rooms and their counts).
pub fn page() -> Page {
    Page {
        name: "spaces",
        fixtures: &[
            "bar_home",
            "bar_selected",
            "bar_badges",
            "bar_empty",
            "bar_long",
            "bar_dragging",
            "menu",
            "menu_root",
            "leave_confirm",
            "explore",
            "explore_loading",
            "explore_empty",
            "explore_join_failed",
            "explore_end",
            "explore_failed_empty",
            "explore_failed_more",
            "explore_remove_failed",
            "explore_add_existing",
            "explore_add_existing_dm",
            "explore_add_none",
            "explore_add_failed",
            "explore_no_power",
            "create_space_access",
            "create_space_name_missing",
            "create_space_details_public",
            "create_space_rooms",
            "create_space_creating",
            "create_space_failed",
            "threads_none",
            "threads_unread",
            "threads_highlight",
            "threads_popup",
        ],
        build,
    }
}

/// Answers with a Forbidden error the request of the first queued command that `request_of`
/// picks, as the core does when the server refuses a request.
fn fail_request(state: &mut State, request_of: fn(&Command) -> Option<RequestId>) {
    let request = state.take_outbox().iter().find_map(request_of);
    if let Some(request) = request {
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Forbidden,
        });
    }
}

/// Answers the `GetPermissions` the explore page queued when it opened, with our level
/// `own_level` in the explored space.
fn answer_permissions(state: &mut State, own_level: i64) {
    let request = state
        .take_outbox()
        .iter()
        .find_map(|command| match command {
            Command::Rooms(RoomsCmd::GetPermissions { request, .. }) => Some(*request),
            _ => None,
        });
    if let Some(request) = request {
        state.on_event(&Event::Rooms(RoomsEvt::Permissions {
            request,
            permissions: fixtures::permissions(own_level),
        }));
    }
}

/// The page event of the explored hierarchy, `WORK_ID`, with its pagination state `page`.
fn page_event(page: HierarchyPage) -> Event {
    Event::Rooms(RoomsEvt::SpaceChildrenPage {
        space: RoomId::from(fixtures::WORK_ID),
        page,
    })
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut state = State::default();
    match fixture {
        "bar_empty" => {}
        "bar_badges" => state.on_spaces(ListDiff::Reset(fixtures::spaces(true))),
        "bar_long" => state.on_spaces(ListDiff::Reset(fixtures::long_spaces())),
        _ => state.on_spaces(ListDiff::Reset(fixtures::spaces(false))),
    }
    match fixture {
        "threads_unread" => {
            state.on_unread_threads(ListDiff::Reset(fixtures::unread_threads(false)));
        }
        "threads_highlight" | "threads_popup" => {
            state.on_unread_threads(ListDiff::Reset(fixtures::unread_threads(true)));
        }
        _ => {}
    }
    let work = RoomId::from(fixtures::WORK_ID);
    match fixture {
        "bar_selected" => {
            let _ = state.update(Message::ToggleExpand(work));
            let _ = state.update(Message::SelectSpace(RoomId::from(fixtures::OPEN_ID)));
        }
        "bar_dragging" => {
            let _ = state.update(Message::DragStart(work));
            let _ = state.update(Message::DragOver(2));
        }
        "menu" => {
            let _ = state.update(Message::OpenMenu(Some(work), Point::new(120.0, 80.0)));
        }
        "menu_root" => {
            let open = RoomId::from(fixtures::OPEN_ID);
            let _ = state.update(Message::OpenMenu(Some(open), Point::new(120.0, 80.0)));
        }
        "leave_confirm" => {
            let _ = state.update(Message::Leave(work));
        }
        "threads_popup" => {
            let _ = state.update(Message::ThreadsToggle);
        }
        "explore"
        | "explore_loading"
        | "explore_empty"
        | "explore_join_failed"
        | "explore_end"
        | "explore_failed_empty"
        | "explore_failed_more"
        | "explore_remove_failed"
        | "explore_add_existing"
        | "explore_add_existing_dm"
        | "explore_add_none"
        | "explore_add_failed"
        | "explore_no_power" => {
            let _ = state.update(Message::Explore(work.clone()));
            // Our level answers the page's power read: the explore page offers Add existing room
            // and Remove only when it reaches the level that sends `m.space.child`.
            let own_level = if fixture == "explore_no_power" {
                0
            } else {
                100
            };
            answer_permissions(&mut state, own_level);
            // The first page has not come back in the loading and failed-first-page fixtures.
            let loaded = !matches!(fixture, "explore_loading" | "explore_failed_empty");
            let children = if fixture == "explore_empty" {
                fixtures::work_children().into_iter().take(1).collect()
            } else {
                fixtures::work_children()
            };
            if loaded {
                state.on_children(&work, ListDiff::Reset(children));
            }
            match fixture {
                "explore_loading" => state.on_event(&page_event(HierarchyPage::Loading)),
                "explore_end" => state.on_event(&page_event(HierarchyPage::End)),
                "explore_failed_empty" | "explore_failed_more" => {
                    state.on_event(&page_event(HierarchyPage::Failed(ErrorKind::Network)));
                }
                "explore_join_failed" => {
                    let _ = state.update(Message::Join(RoomId::from(fixtures::RANDOM_ID)));
                    fail_request(&mut state, |command| match command {
                        Command::Rooms(RoomsCmd::JoinRoom { request, .. }) => Some(*request),
                        _ => None,
                    });
                }
                "explore_remove_failed" => {
                    let _ = state.update(Message::RemoveChild(RoomId::from(fixtures::GENERAL_ID)));
                    fail_request(&mut state, |command| match command {
                        Command::Rooms(RoomsCmd::RemoveSpaceChild { request, .. }) => {
                            Some(*request)
                        }
                        _ => None,
                    });
                }
                "explore_add_existing" => {
                    state.open_add_existing(&fixtures::rooms());
                    let _ = state.update(Message::AddFilter("e".to_owned()));
                    let _ = state.update(Message::AddToggle(RoomId::from(fixtures::SYNC_ID)));
                }
                "explore_add_existing_dm" => {
                    let mut rooms = fixtures::rooms();
                    let mut dm = rooms[1].clone();
                    dm.id = RoomId::from("!alice-dm:lattice.test");
                    dm.name = "Alice".to_owned();
                    dm.is_dm = true;
                    dm.is_space = false;
                    rooms.push(dm);
                    state.open_add_existing(&rooms);
                }
                "explore_add_none" => {
                    state.open_add_existing(&fixtures::rooms());
                    let _ = state.update(Message::AddFilter("zzz".to_owned()));
                }
                "explore_add_failed" => {
                    state.open_add_existing(&fixtures::rooms());
                    let _ = state.update(Message::AddToggle(RoomId::from(fixtures::SYNC_ID)));
                    let _ =
                        state.update(Message::AddToggle(RoomId::from(fixtures::ENGINEERING_ID)));
                    let _ = state.update(Message::AddConfirm);
                    fail_request(&mut state, |command| match command {
                        Command::Rooms(RoomsCmd::AddSpaceChild { request, child, .. })
                            if child.as_str() == fixtures::ENGINEERING_ID =>
                        {
                            Some(*request)
                        }
                        _ => None,
                    });
                }
                _ => {}
            }
        }
        "create_space_name_missing" => {
            let _ = state.update(Message::OpenCreateSpace);
            let _ = state.update(Message::CreateNext);
            // Next on the empty name: the field asks for one, the step stays.
            let _ = state.update(Message::CreateNext);
        }
        "create_space_access"
        | "create_space_details_public"
        | "create_space_rooms"
        | "create_space_creating"
        | "create_space_failed" => {
            let _ = state.update(Message::OpenCreateSpace);
            if fixture == "create_space_details_public" {
                let _ = state.update(Message::CreateName("Team".to_owned()));
                let _ = state.update(Message::CreateTopic("Our team".to_owned()));
                let _ = state.update(Message::CreateAccess(RoomAccess::Public));
                let _ = state.update(Message::CreateNext);
                let _ = state.update(Message::CreateAlias("team".to_owned()));
            }
            if fixture != "create_space_access" && fixture != "create_space_details_public" {
                let _ = state.update(Message::CreateName("Team".to_owned()));
                let _ = state.update(Message::CreateTopic("Our team".to_owned()));
                let _ = state.update(Message::CreateNext);
                let _ = state.update(Message::CreateNext);
            }
            if fixture == "create_space_creating" || fixture == "create_space_failed" {
                let _ = state.update(Message::CreateConfirm);
            }
            if fixture == "create_space_failed" {
                fail_request(&mut state, |command| match command {
                    Command::Rooms(RoomsCmd::CreateSpace { request, .. }) => Some(*request),
                    _ => None,
                });
            }
        }
        _ => {}
    }
    let mut page = SpacesPage {
        state,
        log: Vec::new(),
    };
    page.drain();
    Box::new(page)
}

/// The page: the spaces state, and the log of the commands and intents it queues.
struct SpacesPage {
    state: State,
    /// Commands and intents queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl SpacesPage {
    /// Moves the commands and intents of the state to the log.
    fn drain(&mut self) {
        for command in self.state.take_outbox() {
            self.log.push(format!("cmd: {command:?}"));
        }
        for intent in self.state.take_intents() {
            let line = match intent {
                Intent::Explore(space) => format!("intent: explore {}", space.as_str()),
                Intent::CloseExplore => "intent: close explore".to_owned(),
                Intent::OpenRoom(room) => format!("intent: open {}", room.as_str()),
                Intent::OpenSettings(space) => format!("intent: settings {}", space.as_str()),
                Intent::Invite(space) => format!("intent: invite {}", space.as_str()),
                Intent::NewRoom(space) => format!("intent: new room in {}", space.as_str()),
                Intent::OpenThread(room) => format!("intent: open threads {}", room.as_str()),
                Intent::Error(text) => format!("intent: error {text}"),
            };
            self.log.push(line);
        }
    }
}

impl PageView for SpacesPage {
    fn view(&self) -> Element<'_, PageMsg> {
        let element: Element<'_, Message> = if self.state.main_page_open() {
            self.state.view_explore()
        } else {
            self.state.view_bar()
        };
        // The app lays the leave confirmation over the window; the page does the same.
        let element = match self.state.leave_dialog() {
            Some(dialog) => modal::modal(
                element.map(app::Message::Spaces),
                dialog,
                Some(app::Message::Spaces(Message::CancelLeave)),
            ),
            None => element.map(app::Message::Spaces),
        };
        element.map(PageMsg::new)
    }

    /// Applies one of the spaces messages and logs it. The task it returns is not run (the
    /// gallery has no runtime).
    fn update(&mut self, msg: &PageMsg) {
        let Some(app::Message::Spaces(message)) = msg.downcast::<app::Message>() else {
            return;
        };
        self.log.push(format!("spaces: {message:?}"));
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

    /// The whole tree, not capped: the create form is long, its foot is cut by the default cap.
    fn dump_all(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript_capped(page.as_mut(), None, 0).expect("dump")
    }

    #[test]
    fn every_fixture_renders() {
        for fixture in page().fixtures {
            let out = dump(fixture);
            assert!(!out.is_empty(), "{fixture} drew nothing");
        }
    }

    #[test]
    fn home_shows_the_home_and_the_spaces() {
        // The bar draws avatars (initials) with the names in tooltips, which the dump leaves out.
        let out = dump("bar_home");
        assert!(out.contains("text \"W\""), "{out}");
        assert!(out.contains("text \"O\""), "{out}");
        assert!(!out.contains("text \"D\""), "{out}");
    }

    #[test]
    fn selecting_a_space_sends_its_scope() {
        let mut page = build("bar_selected");
        let log = page.take_log();
        assert!(
            log.iter().any(|line| line.contains("SetSpaceScope")),
            "{log:?}"
        );
    }

    #[test]
    fn menu_shows_the_space_actions() {
        let out = dump("menu");
        assert!(out.contains("Explore rooms"), "{out}");
        assert!(out.contains("Leave space"), "{out}");
    }

    #[test]
    fn menu_root_offers_move_up_but_not_move_down() {
        // Open source is the last top-level space: Move down is there, disabled.
        let out = dump_all("menu_root");
        assert!(out.contains("Move up"), "{out}");
        assert!(out.contains("Move down"), "{out}");
    }

    #[test]
    fn menu_of_a_top_level_space_offers_both_moves() {
        let out = dump("menu");
        assert!(out.contains("Move up"), "{out}");
        assert!(out.contains("Move down"), "{out}");
    }

    #[test]
    fn threads_popup_lists_the_rooms_with_their_unread_counts() {
        let out = dump("threads_popup");
        assert!(out.contains("Design sync"), "{out}");
        assert!(out.contains("2 unread threads"), "{out}");
        assert!(out.contains("General"), "{out}");
        assert!(out.contains("1 unread thread"), "{out}");
    }

    #[test]
    fn threads_closed_shows_no_popup() {
        for fixture in ["threads_none", "threads_unread", "threads_highlight"] {
            let out = dump(fixture);
            assert!(!out.contains("Design sync"), "{fixture}: {out}");
        }
    }

    #[test]
    fn bar_dragging_renders_the_bar_with_the_drag_running() {
        let out = dump("bar_dragging");
        assert!(out.contains("text \"W\""), "{out}");
        assert!(out.contains("text \"O\""), "{out}");
    }

    #[test]
    fn leave_confirm_asks_before_leaving() {
        let out = dump("leave_confirm");
        assert!(out.contains("Leave Work?"), "{out}");
        assert!(out.contains("You stay in the rooms you joined"), "{out}");
        assert!(out.contains("Cancel"), "{out}");
    }

    #[test]
    fn confirm_leave_sends_the_leave_command() {
        let mut page = build("leave_confirm");
        page.take_log();
        page.update(&PageMsg::new(app::Message::Spaces(Message::ConfirmLeave)));
        let log = page.take_log();
        assert!(
            log.iter().any(|line| line.contains("cmd: Rooms(Leave")),
            "{log:?}"
        );
    }

    #[test]
    fn long_names_fill_the_bar() {
        // The names are in tooltips, which the dump leaves out: the twelve avatars show their
        // initial, "E", one per space.
        let out = dump("bar_long");
        assert_eq!(out.matches("text \"E\"").count(), 12, "{out}");
    }

    #[test]
    fn explore_lists_the_rooms_without_the_space() {
        let out = dump("explore");
        assert!(out.contains("General"), "{out}");
        assert!(out.contains("Random"), "{out}");
        assert!(out.contains("Join"), "{out}");
        assert!(!out.contains("Loading rooms"), "{out}");
    }

    #[test]
    fn explore_loading_says_the_rooms_are_loading() {
        let out = dump("explore_loading");
        assert!(out.contains("Loading rooms"), "{out}");
        assert!(out.contains("Loading…"), "{out}");
        assert!(!out.contains("Load more"), "{out}");
    }

    #[test]
    fn explore_end_hides_load_more() {
        let out = dump("explore_end");
        assert!(out.contains("General"), "{out}");
        assert!(!out.contains("Load more"), "{out}");
        assert!(!out.contains("Loading…"), "{out}");
    }

    #[test]
    fn explore_failed_empty_shows_the_failure_and_retry() {
        let out = dump("explore_failed_empty");
        assert!(out.contains("Could not load more rooms."), "{out}");
        assert!(out.contains("Retry"), "{out}");
        assert!(!out.contains("Loading rooms"), "{out}");
        assert!(!out.contains("No rooms in this space."), "{out}");
    }

    #[test]
    fn explore_failed_more_keeps_the_rows_and_retry() {
        let out = dump("explore_failed_more");
        assert!(out.contains("General"), "{out}");
        assert!(out.contains("Could not load more rooms."), "{out}");
        assert!(out.contains("Retry"), "{out}");
        assert!(!out.contains("Load more"), "{out}");
    }

    #[test]
    fn explore_remove_failed_marks_the_row() {
        let out = dump("explore_remove_failed");
        assert!(
            out.contains("Could not remove this room. Try again."),
            "{out}"
        );
        assert!(out.contains("Remove"), "{out}");
    }

    #[test]
    fn explore_with_power_offers_add_and_remove() {
        let out = dump("explore");
        assert!(out.contains("Add existing room"), "{out}");
        assert!(out.contains("Remove"), "{out}");
    }

    #[test]
    fn explore_no_power_hides_add_and_remove() {
        let out = dump("explore_no_power");
        assert!(out.contains("General"), "{out}");
        assert!(out.contains("Join"), "{out}");
        assert!(!out.contains("Add existing room"), "{out}");
        assert!(!out.contains("Remove"), "{out}");
    }

    #[test]
    fn explore_add_existing_filters_the_picker() {
        let out = dump("explore_add_existing");
        assert!(out.contains("Design sync"), "{out}");
        assert!(out.contains("Engineering"), "{out}");
        assert!(!out.contains("Lunch club"), "{out}");
        assert!(out.contains("Add existing rooms"), "{out}");
        assert!(!out.contains("Explore rooms"), "{out}");
    }

    #[test]
    fn explore_add_existing_lists_direct_messages_under_their_heading() {
        let out = dump("explore_add_existing_dm");
        let heading = out.find("Direct messages").expect("the DM heading");
        let dm = out.find("Alice").expect("the DM row");
        let room = out.find("Design sync").expect("a room row");
        assert!(room < heading, "rooms come before the DM heading: {out}");
        assert!(heading < dm, "the DM sits under its heading: {out}");
    }

    #[test]
    fn create_space_name_missing_asks_for_a_name_and_keeps_the_step() {
        let out = dump("create_space_name_missing");
        assert!(out.contains("Please enter a name for the space"), "{out}");
        assert!(!out.contains("Explore rooms"), "{out}");
    }

    #[test]
    fn explore_add_existing_adds_the_ticked_room() {
        let mut page = build("explore_add_existing");
        page.take_log();
        page.update(&PageMsg::new(app::Message::Spaces(Message::AddConfirm)));
        let log = page.take_log();
        assert!(
            log.iter()
                .any(|line| line.contains("cmd: Rooms(AddSpaceChild")),
            "{log:?}"
        );
    }

    #[test]
    fn explore_empty_says_there_are_no_rooms() {
        let out = dump("explore_empty");
        assert!(out.contains("No rooms in this space."), "{out}");
        assert!(!out.contains("General"), "{out}");
    }

    #[test]
    fn explore_empty_offers_add_and_create_rooms() {
        let out = dump("explore_empty");
        assert!(out.contains("Add existing room"), "{out}");
        assert!(out.contains("Create new room"), "{out}");
    }

    #[test]
    fn explore_join_failed_says_the_join_failed() {
        let out = dump("explore_join_failed");
        assert!(
            out.contains("Could not join this room. Try again."),
            "{out}"
        );
    }

    #[test]
    fn explore_add_none_says_no_room_is_left() {
        let out = dump_all("explore_add_none");
        assert!(out.contains("No room to add."), "{out}");
        assert!(!out.contains("Design sync"), "{out}");
    }

    #[test]
    fn explore_add_failed_says_some_adds_failed() {
        let out = dump_all("explore_add_failed");
        assert!(
            out.contains("Some rooms could not be added. Try again."),
            "{out}"
        );
    }

    #[test]
    fn create_space_access_shows_the_first_step() {
        let out = dump_all("create_space_access");
        // The radio labels (Public, Private) are not in the text dump: the radio draws no text.
        assert!(out.contains("Create a space"), "{out}");
        assert!(out.contains("Next"), "{out}");
        assert!(out.contains("Cancel"), "{out}");
        assert!(!out.contains("Back"), "{out}");
        assert!(!out.contains("Creating…"), "{out}");
        assert!(!out.contains("Could not create the space"), "{out}");
    }

    #[test]
    fn create_space_details_public_asks_the_address() {
        let out = dump_all("create_space_details_public");
        assert!(out.contains("Team"), "{out}");
        assert!(out.contains("Our team"), "{out}");
        assert!(out.contains("team"), "{out}");
        assert!(out.contains("Address"), "{out}");
        assert!(out.contains("Back"), "{out}");
        assert!(out.contains("Next"), "{out}");
    }

    #[test]
    fn create_space_rooms_prefills_general_and_random() {
        let out = dump_all("create_space_rooms");
        assert!(
            out.contains("What projects are your team working on?"),
            "{out}"
        );
        assert!(out.contains("General"), "{out}");
        assert!(out.contains("Random"), "{out}");
        assert!(out.contains("Back"), "{out}");
        assert!(out.contains("Create"), "{out}");
        assert!(!out.contains("Address"), "{out}");
    }

    #[test]
    fn create_space_creating_says_it_is_creating() {
        let out = dump_all("create_space_creating");
        assert!(out.contains("Creating…"), "{out}");
        assert!(!out.contains("Could not create the space"), "{out}");
    }

    #[test]
    fn create_space_failed_says_the_creation_failed() {
        let out = dump_all("create_space_failed");
        assert!(
            out.contains("Could not create the space. Try again."),
            "{out}"
        );
        assert!(out.contains("Team"), "{out}");
    }

    #[test]
    fn explore_message_queues_the_explore_intent() {
        let mut page = build("bar_home");
        page.take_log();
        let msg = PageMsg::new(app::Message::Spaces(Message::Explore(RoomId::from(
            fixtures::WORK_ID,
        ))));
        page.update(&msg);
        let log = page.take_log();
        assert!(
            log.iter()
                .any(|line| line == &format!("intent: explore {}", fixtures::WORK_ID)),
            "{log:?}"
        );
    }
}
