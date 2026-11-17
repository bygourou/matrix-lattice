//! Gallery page of the invite dialog (W11 F50): the start-chat dialog in invite mode, as the
//! right panel's Invite opens it for a room. The page keeps the dialog state: its messages
//! (typed text, clicks) are applied to it, and the commands it queues are answered by a fake
//! core, as the app would answer them. The search has no timer here: the pause after a typed
//! query is over at once. Fixtures are plain text typed into the dialog; no network.

use iced::widget::Space;
use iced::{Element, Length};
use lattice_core::api::rooms::{Member, MemberState, RoomsCmd, RoomsEvt, UserHit};
use lattice_core::api::{Area, Command, ErrorKind, Event, RoomId, UserId};
use ui::screens::dialogs::start_dm::{Message, State};
use ui::widgets::modal;

use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `empty` (default: the dialog just opened in the room), `results` (a
/// name typed: its people listed, the member of the room marked), `selected` (two people picked,
/// as chips above the search field: one of them is not in the results shown), `busy` (Invite
/// pressed, the core has not answered yet) and `partial_failure`
/// (the core refuses the invite of one person: the dialog stays open, with that person picked).
pub fn page() -> Page {
    Page {
        name: "invite_dialog",
        fixtures: &["empty", "results", "selected", "busy", "partial_failure"],
        build,
    }
}

/// Height of the base the dialog is centred over, in logical pixels.
const BASE_HEIGHT: f32 = 640.0;

/// The room the fixtures invite to, and its name.
const ROOM: &str = "!design:lattice.test";
const ROOM_NAME: &str = "Design review";

/// The people the fixtures pick.
const ANN: &str = "@ann:lattice.test";
const CAROL: &str = "@carol:lattice.test";

/// How the fake core answers the invites.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Core {
    /// Every invite is accepted.
    Accept,
    /// Every invite is accepted, but the one for Carol is refused.
    RefuseCarol,
    /// No answer: the invites stay in flight.
    Silent,
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let core = match fixture {
        "busy" => Core::Silent,
        "partial_failure" => Core::RefuseCarol,
        _ => Core::Accept,
    };
    let mut state = State::default();
    state.open_invite(RoomId::from(ROOM), ROOM_NAME.to_owned(), &room_members());
    let mut log = Vec::new();
    match fixture {
        "results" => log = search(&mut state, "lattice", core),
        "selected" => log = pick_ann_and_carol(&mut state, core),
        "busy" | "partial_failure" => {
            log = pick_ann_and_carol(&mut state, core);
            let _ = state.update(Message::Go);
            // The invites are answered (or not) as the core does for this fixture.
            log.extend(settle(&mut state, core));
        }
        _ => {}
    }
    Box::new(InviteDialogPage { state, core, log })
}

/// The members of the room: Bob is already in it.
fn room_members() -> Vec<Member> {
    vec![Member {
        id: UserId::from("@bob:lattice.test"),
        display_name: Some("Bob Martin".to_owned()),
        avatar: None,
        power_level: 0,
        state: MemberState::Joined,
    }]
}

/// Picks Ann, found by "ann", then Carol, found by "carol". Carol's search leaves Ann out of the
/// results, so Ann's chip is the pick of a person not in the current results. Returns the log of
/// the searches.
fn pick_ann_and_carol(state: &mut State, core: Core) -> Vec<String> {
    let mut log = search(state, "ann", core);
    let _ = state.update(Message::Pick(UserId::from(ANN)));
    log.extend(search(state, "carol", core));
    let _ = state.update(Message::Pick(UserId::from(CAROL)));
    log
}

/// Types `query` into the dialog, and answers the search it queues as the core would.
fn search(state: &mut State, query: &str, core: Core) -> Vec<String> {
    let _ = state.update(Message::QueryChanged(query.to_owned()));
    let generation = state.generation();
    let _ = state.update(Message::SearchDue(generation));
    settle(state, core)
}

/// Answers the commands the dialog queued the way the core would, and returns their log.
fn settle(state: &mut State, core: Core) -> Vec<String> {
    let mut log = Vec::new();
    for command in state.take_outbox() {
        log.push(format!("cmd: {command:?}"));
        if let Some(event) = answer(&command, core) {
            state.on_event(&event);
        }
    }
    log
}

/// The core's answer to a command: the people of the directory for a search, and the answer to
/// an invite as `core` says. Other commands get no answer here.
fn answer(command: &Command, core: Core) -> Option<Event> {
    match command {
        Command::Rooms(RoomsCmd::SearchUsers { request, term, .. }) => {
            Some(Event::Rooms(RoomsEvt::UserSearchResults {
                request: *request,
                users: directory(term),
            }))
        }
        Command::Rooms(RoomsCmd::InviteUser { request, user, .. }) => match core {
            Core::Silent => None,
            Core::RefuseCarol if user.as_str() == CAROL => Some(Event::Error {
                area: Area::Rooms,
                request: Some(*request),
                kind: ErrorKind::Forbidden,
            }),
            Core::Accept | Core::RefuseCarol => {
                Some(Event::Rooms(RoomsEvt::ActionDone { request: *request }))
            }
        },
        _ => None,
    }
}

/// The people the directory knows for `term`: those whose name or user ID contains it, in any
/// case. A Matrix ID typed is not in it: it is its own row.
fn directory(term: &str) -> Vec<UserHit> {
    if term.starts_with('@') {
        return Vec::new();
    }
    let term = term.to_lowercase();
    everyone()
        .into_iter()
        .filter(|user| {
            user.id.as_str().contains(&term)
                || user
                    .display_name
                    .as_ref()
                    .is_some_and(|name| name.to_lowercase().contains(&term))
        })
        .collect()
}

/// Everyone the directory knows.
fn everyone() -> Vec<UserHit> {
    vec![
        UserHit {
            id: UserId::from(ANN),
            display_name: Some("Ann Lee".to_owned()),
            avatar: None,
        },
        UserHit {
            id: UserId::from("@bob:lattice.test"),
            display_name: Some("Bob Martin".to_owned()),
            avatar: None,
        },
        UserHit {
            id: UserId::from(CAROL),
            display_name: None,
            avatar: None,
        },
    ]
}

/// The page: the dialog over an empty base, its messages wrapped as [`PageMsg`], and the log
/// of its commands.
struct InviteDialogPage {
    state: State,
    /// How the fake core answers the invites this page gets.
    core: Core,
    /// Commands queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl PageView for InviteDialogPage {
    fn view(&self) -> Element<'_, PageMsg> {
        // The base gives the page its height: the dialog is centred over it.
        modal::modal(
            Space::new().width(Length::Fill).height(BASE_HEIGHT).into(),
            self.state.dialog(PageMsg::new),
            (!self.state.busy()).then(|| PageMsg::new(Message::Cancel)),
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
        let log = settle(&mut self.state, self.core);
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

    /// The commands the fixture logged, as the page reports them.
    fn log_of(fixture: &str) -> Vec<String> {
        let mut page = build(fixture);
        page.take_log()
    }

    #[test]
    fn empty_fixture_titles_the_invite_to_the_room() {
        let out = dump("empty");
        for wanted in [
            "Invite to Design review",
            "Search for people",
            "Cancel",
            "Invite",
        ] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
        assert!(!out.contains("Ann Lee"), "{out}");
        assert!(log_of("empty").is_empty());
    }

    #[test]
    fn results_fixture_marks_the_member_of_the_room() {
        let out = dump("results");
        assert!(out.contains("Ann Lee"), "{out}");
        assert!(out.contains("@carol:lattice.test"), "{out}");
        assert!(out.contains("In the room"), "{out}");
        let log = log_of("results");
        assert_eq!(log.len(), 1, "{log:?}");
        assert!(log[0].contains("SearchUsers"), "{log:?}");
    }

    #[test]
    fn selected_fixture_sends_nothing_before_invite() {
        let out = dump("selected");
        assert!(out.contains("Ann Lee"), "{out}");
        assert!(!out.contains("Inviting…"), "{out}");
        let log = log_of("selected");
        assert!(
            log.iter().all(|line| !line.contains("InviteUser")),
            "{log:?}"
        );
    }

    #[test]
    fn busy_fixture_shows_the_invites_in_flight() {
        let out = dump("busy");
        assert!(out.contains("Inviting…"), "{out}");
        let log = log_of("busy");
        assert_eq!(
            log.iter()
                .filter(|line| line.contains("InviteUser"))
                .count(),
            2,
            "{log:?}"
        );
    }

    #[test]
    fn partial_failure_fixture_keeps_the_dialog_with_the_refused_person() {
        let out = dump("partial_failure");
        assert!(
            out.contains("Could not invite @carol:lattice.test. Try again."),
            "{out}"
        );
        assert!(!out.contains("Inviting…"), "{out}");
        let log = log_of("partial_failure");
        assert_eq!(
            log.iter()
                .filter(|line| line.contains("InviteUser"))
                .count(),
            2,
            "{log:?}"
        );
    }
}
