//! Gallery page of the explore-rooms dialog (F44c). The page keeps the dialog state: its messages
//! (typed text, clicks) are applied to it, and the commands it queues are answered by a fake
//! core, as the app would answer them. The search has no timer here: the pause after a typed
//! query is over at once. Fixtures are plain text typed into the dialog; no network.

use std::collections::HashSet;

use iced::widget::Space;
use iced::{Element, Length};
use lattice_core::api::rooms::{DirectoryRoom, RoomsCmd, RoomsEvt};
use lattice_core::api::{Area, Command, ErrorKind, Event, RoomId};
use ui::screens::dialogs::explore_rooms::{Message, State};
use ui::widgets::modal;

use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `loading` (the first page is asked, not answered yet), `results` (the
/// rooms of the directory listed, one of them joined), `results_more` (a next page to load),
/// `empty` (the directory has no room for the term), `joining` (Join pressed, the core has not
/// answered yet) and `join_error` (the core refuses the join).
pub fn page() -> Page {
    Page {
        name: "explore_rooms",
        fixtures: &[
            "loading",
            "results",
            "results_more",
            "empty",
            "joining",
            "join_error",
        ],
        build,
    }
}

/// Height of the base the dialog is centred over, in logical pixels.
const BASE_HEIGHT: f32 = 640.0;

/// The room we are in: its row says View.
const GENERAL: &str = "!general:lattice.test";

/// The room the join fixtures join.
const OPS: &str = "!ops:lattice.test";

/// What the fake core answers: the rooms of the directory, the next batch of the first page, and
/// the answer to a join.
#[derive(Clone)]
struct Plan {
    rooms: Vec<DirectoryRoom>,
    next_batch: Option<String>,
    join: Reply,
}

/// The answer to a join.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reply {
    /// The core is still joining: the answer does not come.
    Pending,
    /// The core joins the room.
    Joined,
    /// The core refuses the join with an error.
    Refused,
}

fn plan(fixture: &str) -> Plan {
    match fixture {
        "empty" => Plan {
            rooms: Vec::new(),
            next_batch: None,
            join: Reply::Joined,
        },
        "results_more" => Plan {
            rooms: directory(),
            next_batch: Some("batch-2".to_owned()),
            join: Reply::Joined,
        },
        "joining" => Plan {
            rooms: directory(),
            next_batch: None,
            join: Reply::Pending,
        },
        "join_error" => Plan {
            rooms: directory(),
            next_batch: None,
            join: Reply::Refused,
        },
        "spaces" => Plan {
            rooms: vec![
                space("!design-space:lattice.test", "Design space"),
                room("!ops:lattice.test", Some("Ops"), None, None, 5),
            ],
            next_batch: None,
            join: Reply::Joined,
        },
        _ => Plan {
            rooms: directory(),
            next_batch: None,
            join: Reply::Joined,
        },
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let plan = plan(fixture);
    let mut state = State::default();
    if fixture == "spaces" {
        state.open_spaces(joined());
    } else {
        state.open(joined());
    }
    let log = match fixture {
        // The first page is asked; its answer stays in flight.
        "loading" => queued(&mut state),
        "joining" | "join_error" => {
            let mut log = settle(&mut state, &plan);
            let _ = state.update(Message::Join(RoomId::from(OPS)));
            log.extend(settle(&mut state, &plan));
            log
        }
        _ => settle(&mut state, &plan),
    };
    Box::new(ExploreRoomsPage { state, plan, log })
}

/// The rooms we are in, given to the dialog at open.
fn joined() -> HashSet<RoomId> {
    HashSet::from([RoomId::from(GENERAL)])
}

/// The rooms of the directory, the first page.
fn directory() -> Vec<DirectoryRoom> {
    vec![
        room(
            GENERAL,
            Some("General"),
            Some("Team chat"),
            Some("#general:lattice.test"),
            12,
        ),
        room(
            OPS,
            Some("Ops"),
            Some("Infrastructure and on-call"),
            None,
            5,
        ),
        room(
            "!cooking:lattice.test",
            None,
            None,
            Some("#cooking:lattice.test"),
            1,
        ),
    ]
}

/// The rooms of the page after `batch-2`.
fn more() -> Vec<DirectoryRoom> {
    vec![room(
        "!rust:lattice.test",
        Some("Rust"),
        Some("Rust talk"),
        None,
        40,
    )]
}

/// A room of the directory.
fn room(
    id: &str,
    name: Option<&str>,
    topic: Option<&str>,
    alias: Option<&str>,
    members: u64,
) -> DirectoryRoom {
    DirectoryRoom {
        room: RoomId::from(id),
        name: name.map(str::to_owned),
        topic: topic.map(str::to_owned),
        alias: alias.map(str::to_owned),
        avatar: None,
        member_count: members,
        guest_can_join: false,
        world_readable: true,
        room_type: None,
    }
}

/// A space of the directory.
fn space(id: &str, name: &str) -> DirectoryRoom {
    DirectoryRoom {
        room_type: Some("m.space".to_owned()),
        ..room(id, Some(name), None, None, 4)
    }
}

/// Whether `room` matches `term` (lowercase): its name, or its alias, or its ID. An empty term
/// matches every room.
fn matches(room: &DirectoryRoom, term: &str) -> bool {
    room.name
        .as_deref()
        .or(room.alias.as_deref())
        .unwrap_or(room.room.as_str())
        .to_lowercase()
        .contains(term)
}

/// The commands the dialog queued, as log lines, without answering them.
fn queued(state: &mut State) -> Vec<String> {
    state
        .take_outbox()
        .iter()
        .map(|command| format!("cmd: {command:?}"))
        .collect()
}

/// Answers the commands the dialog queued the way the core would, and returns their log.
fn settle(state: &mut State, plan: &Plan) -> Vec<String> {
    let mut log = Vec::new();
    for command in state.take_outbox() {
        log.push(format!("cmd: {command:?}"));
        if let Some(event) = answer(&command, plan) {
            state.on_event(&event);
        }
    }
    log
}

/// The core's answer to a command: the rooms of the directory for a search (the next page
/// after the first one is the last), and the join's answer.
fn answer(command: &Command, plan: &Plan) -> Option<Event> {
    match command {
        Command::Rooms(RoomsCmd::SearchDirectory {
            request,
            term,
            since,
            ..
        }) => {
            let (rooms, next_batch) = if since.is_some() {
                (more(), None)
            } else {
                let term = term.to_lowercase();
                let rooms = plan
                    .rooms
                    .iter()
                    .filter(|room| matches(room, &term))
                    .cloned()
                    .collect();
                (rooms, plan.next_batch.clone())
            };
            Some(Event::Rooms(RoomsEvt::DirectoryPage {
                request: *request,
                rooms,
                next_batch,
            }))
        }
        Command::Rooms(RoomsCmd::JoinRoom {
            request, target, ..
        }) => match plan.join {
            Reply::Pending => None,
            Reply::Joined => Some(Event::Rooms(RoomsEvt::Joined {
                request: *request,
                room: RoomId::from(target.clone()),
            })),
            Reply::Refused => Some(Event::Error {
                area: Area::Rooms,
                request: Some(*request),
                kind: ErrorKind::Network,
            }),
        },
        _ => None,
    }
}

/// The page: the dialog over an empty base, its messages wrapped as [`PageMsg`], and the log
/// of its commands.
struct ExploreRoomsPage {
    state: State,
    plan: Plan,
    /// Commands queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl PageView for ExploreRoomsPage {
    fn view(&self) -> Element<'_, PageMsg> {
        // The base gives the page its height: the dialog is centred over it.
        modal::modal(
            Space::new().width(Length::Fill).height(BASE_HEIGHT).into(),
            self.state.dialog(PageMsg::new),
            None,
        )
    }

    /// Applies a dialog message, then answers the commands it queued and logs them. A typed
    /// query gets its search at once, as the pause would have run out.
    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        let typed = matches!(message, Message::QueryChanged(_));
        let _ = self.state.update(message.clone());
        if typed {
            let generation = self.state.generation();
            let _ = self.state.update(Message::SearchDue(generation));
        }
        let log = settle(&mut self.state, &self.plan);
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
    fn loading_fixture_shows_the_dialog_and_asks_the_first_page() {
        let out = dump("loading");
        assert!(out.contains("Explore rooms"), "{out}");
        assert!(!out.contains("No results"), "{out}");
        assert!(!out.contains("Ops"), "{out}");
        let mut page = build("loading");
        let log = page.take_log();
        assert_eq!(log.len(), 1, "{log:?}");
        assert!(log[0].contains("SearchDirectory"), "{log:?}");
    }

    #[test]
    fn results_fixture_lists_the_rooms_with_join_and_view() {
        let out = dump("results");
        for wanted in ["General", "Ops", "#cooking:lattice.test", "View", "Join"] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
        assert!(!out.contains("Load more"), "{out}");
        assert!(!out.contains("Rust talk"), "{out}");
    }

    #[test]
    fn results_more_fixture_offers_load_more() {
        let out = dump("results_more");
        assert!(out.contains("Load more"), "{out}");
        assert!(!out.contains("Rust talk"), "{out}");
    }

    #[test]
    fn empty_fixture_says_no_results() {
        let out = dump("empty");
        assert!(out.contains("No results"), "{out}");
        assert!(!out.contains("Ops"), "{out}");
    }

    #[test]
    fn joining_fixture_shows_the_join_in_flight() {
        let out = dump("joining");
        assert!(out.contains("Joining…"), "{out}");
        let mut page = build("joining");
        let log = page.take_log();
        assert!(log.iter().any(|line| line.contains("JoinRoom")), "{log:?}");
    }

    #[test]
    fn spaces_fixture_lists_only_spaces_under_a_spaces_title() {
        let out = dump("spaces");
        assert!(out.contains("Explore spaces"), "{out}");
        assert!(out.contains("Design space"), "{out}");
        assert!(!out.contains("Ops"), "{out}");
        let mut page = build("spaces");
        let log = page.take_log();
        assert!(
            log.iter().any(|line| line.contains("SearchDirectory")
                && line.contains("room_type: Some(\"m.space\")")),
            "{log:?}"
        );
    }

    #[test]
    fn join_error_fixture_keeps_the_dialog_with_the_failure() {
        let out = dump("join_error");
        assert!(
            out.contains("Could not join this room. Try again."),
            "{out}"
        );
        assert!(out.contains("Explore rooms"), "{out}");
        assert!(!out.contains("Joining…"), "{out}");
    }
}
