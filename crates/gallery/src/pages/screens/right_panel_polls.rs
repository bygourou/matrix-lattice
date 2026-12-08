//! Gallery page of the polls page of the right panel (W11, F42b). The page keeps the panel state:
//! it opens the fixture's room, asks the poll history, answers it as the fixture says, then applies
//! the messages of the view to it. The commands and intents the state queues are logged. Fixtures
//! are plain `lattice_core::api` data; no network.

use iced::Element;
use lattice_core::api::timeline::{PollSummary, TimelineEvt};
use lattice_core::api::{Area, Command, ErrorKind, Event, RequestId, TimelineCmd};
use ui::screens::right_panel::{Intent as PanelIntent, Message as PanelMessage, State};

use crate::fixtures::screens::right_panel as room_fixtures;
use crate::fixtures::screens::right_panel_polls as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `loading` (the first page not answered yet), `active` (the history, the
/// "Active polls" filter), `past` (the same history, the "Past polls" filter), `empty` (no poll in
/// the 30 days, the walk stopped at the day limit: the "Load more polls" button), `empty_start` (no
/// poll in the room, the walk reached its start), `error` (the core could not list them), and
/// `long_question` (an active poll whose question wraps on several lines).
pub fn page() -> Page {
    Page {
        name: "right_panel_polls",
        fixtures: &[
            "loading",
            "active",
            "past",
            "empty",
            "empty_start",
            "error",
            "long_question",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut state = State::default();
    state.set_room(Some(room_fixtures::room_id()), Some(room_fixtures::room()));
    let _ = state.update(PanelMessage::OpenPolls);
    let request = find_request(&mut state, |command| match command {
        Command::Timeline(TimelineCmd::GetPollHistory { request, .. }) => Some(*request),
        _ => None,
    });
    if let Some(request) = request {
        match fixture {
            "active" => answer(&mut state, request, fixtures::history(), true),
            "past" => {
                answer(&mut state, request, fixtures::history(), true);
                let _ = state.update(PanelMessage::PollsFilter(true));
            }
            "empty" => answer(&mut state, request, Vec::new(), false),
            "empty_start" => answer(&mut state, request, Vec::new(), true),
            "long_question" => answer(&mut state, request, fixtures::long_question(), true),
            "error" => state.on_event(&Event::Error {
                area: Area::Timeline,
                request: Some(request),
                kind: ErrorKind::Network,
            }),
            _ => {}
        }
    }
    Box::new(PanelPage {
        state,
        log: Vec::new(),
    })
}

/// Answers `request` with `polls`, with no next page; `reached_start` tells whether the walk
/// reached the start of the room or stopped at the day limit.
fn answer(state: &mut State, request: RequestId, polls: Vec<PollSummary>, reached_start: bool) {
    state.on_event(&Event::Timeline(TimelineEvt::PollHistory {
        request,
        polls,
        next: None,
        reached_start,
    }));
}

/// The first request of the outbox that `pick` finds. The outbox is taken: the fixture's
/// commands are not logged.
fn find_request(
    state: &mut State,
    pick: impl Fn(&Command) -> Option<RequestId>,
) -> Option<RequestId> {
    state.take_outbox().iter().find_map(pick)
}

/// The page: the panel state, and the log of the commands and intents it queues.
struct PanelPage {
    state: State,
    /// Commands and intents queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

/// The messages of the page: the panel's own.
#[derive(Debug, Clone)]
enum Msg {
    Panel(PanelMessage),
}

impl PanelPage {
    /// Moves the commands and intents of the state to the log.
    fn drain(&mut self) {
        for command in self.state.take_outbox() {
            self.log.push(format!("cmd: {command:?}"));
        }
        for intent in self.state.take_intents() {
            let line = match intent {
                PanelIntent::Invite(room) => format!("intent: invite {}", room.as_str()),
                PanelIntent::Verify(user) => format!("intent: verify {}", user.as_str()),
                PanelIntent::CopyUserId(user) => format!("intent: copy user id {}", user.as_str()),
                PanelIntent::CopyUserLink(user) => {
                    format!("intent: copy user link {}", user.as_str())
                }
                PanelIntent::OpenSettings(room) => {
                    format!("intent: open settings {}", room.as_str())
                }
                PanelIntent::OpenRoom(room) => {
                    format!("intent: open room {}", room.as_str())
                }
                PanelIntent::OpenThread(root) => {
                    format!("intent: open thread {}", root.as_str())
                }
                PanelIntent::SaveFile { name, .. } => format!("intent: save file {name}"),
                PanelIntent::OpenEvent { room, event } => {
                    format!("intent: open event {} in {}", event.as_str(), room.as_str())
                }
                PanelIntent::ShareRoom(room) => {
                    format!("intent: share room {}", room.as_str())
                }
                PanelIntent::ExportChat(room) => {
                    format!("intent: export chat {}", room.as_str())
                }
                PanelIntent::CopyRoomLink(room) => {
                    format!("intent: copy room link {}", room.as_str())
                }
                PanelIntent::ReportRoom(room) => {
                    format!("intent: report room {}", room.as_str())
                }
                PanelIntent::ReportUser(user) => {
                    format!("intent: report user {}", user.as_str())
                }
                PanelIntent::Close => "intent: close the panel".to_owned(),
            };
            self.log.push(line);
        }
    }
}

impl PageView for PanelPage {
    fn view(&self) -> Element<'_, PageMsg> {
        self.state
            .view(false)
            .map(|message| PageMsg::new(Msg::Panel(message)))
    }

    /// Applies one of the panel's messages. The task it returns is not run (the gallery has no
    /// runtime).
    fn update(&mut self, msg: &PageMsg) {
        let Some(Msg::Panel(message)) = msg.downcast::<Msg>() else {
            return;
        };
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

    #[test]
    fn every_fixture_renders() {
        for fixture in page().fixtures {
            let out = dump(fixture);
            assert!(!out.is_empty(), "{fixture} drew nothing");
        }
    }

    #[test]
    fn active_lists_the_active_polls_only() {
        let out = dump("active");
        assert!(out.contains("Which day for the design review?"), "{out}");
        assert!(out.contains("Do we keep the weekly sync?"), "{out}");
        assert!(!out.contains("Lunch on Thursday"), "{out}");
        assert!(!out.contains("Load more"), "{out}");
    }

    #[test]
    fn past_lists_the_ended_polls_only() {
        let out = dump("past");
        assert!(out.contains("Lunch on Thursday: pizza or sushi?"), "{out}");
        assert!(out.contains("Which font for the release notes?"), "{out}");
        assert!(!out.contains("Which day for the design review?"), "{out}");
    }

    #[test]
    fn loading_says_loading() {
        let out = dump("loading");
        assert!(out.contains("Loading polls"), "{out}");
    }

    #[test]
    fn empty_at_the_window_end_says_so_and_offers_to_widen() {
        let out = dump("empty");
        assert!(
            out.contains("There are no active polls for the past 30 days"),
            "{out}"
        );
        assert!(out.contains("Load more polls"), "{out}");
    }

    #[test]
    fn empty_at_the_start_says_there_are_no_active_polls() {
        let out = dump("empty_start");
        assert!(out.contains("There are no active polls"), "{out}");
        assert!(!out.contains("for the past 30 days"), "{out}");
        assert!(!out.contains("Load more polls"), "{out}");
    }

    #[test]
    fn error_says_so_and_retries() {
        let out = dump("error");
        assert!(out.contains("Failed to load polls"), "{out}");
        assert!(out.contains("Retry"), "{out}");
    }

    #[test]
    fn long_question_is_shown_in_full_start() {
        let out = dump("long_question");
        assert!(out.contains("Should we move the sprint review?"), "{out}");
    }

    #[test]
    fn filter_chips_are_shown() {
        let out = dump("active");
        assert!(out.contains("Active polls"), "{out}");
        assert!(out.contains("Past polls"), "{out}");
    }
}
