//! Gallery page of the right panel (W6, tasks 6.7 and 6.7a). The page keeps the panel state: it
//! opens the fixture's room, feeds it the members, then applies the messages of the view to it.
//! The commands and intents the state queues are logged. Fixtures are plain `core_api`
//! data; no network.

use core_api::extras::{NoteText, UserNote};
use core_api::rooms::RoomsEvt;
use core_api::timeline::{ThreadFilter, TimelineEvt};
use core_api::{
    Area, Command, ErrorKind, Event, ExtrasEvt, ListDiff, RequestId, RoomsCmd, TimelineCmd,
};
use iced::Element;
use ui::screens::right_panel::{Intent as PanelIntent, Message as PanelMessage, State};

use crate::fixtures::screens::right_panel as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `summary` (the room summary), `no_room` (nothing open), `long` (a
/// very long room name), `no_summary` (the room id only, no summary yet), `loading` (the summary,
/// the member list not loaded yet), `people` (the people list), `filter` (the list filtered to
/// Bob), `no_matches` (the filter matches nobody), `member` (Carol's info, Bob may remove and
/// ban), `member_no_power` (Bob's info, we have no power), `member_invited` (Dave, invited),
/// `member_power` (Carol's info, Alice may change her power level), `self` (Bob's own info, no
/// message or verify), `kick_confirm` (Carol's remove, waiting for its confirmation), `error`
/// (Carol's info, after a remove that failed), `extensions` (the extensions placeholder),
/// `pinned` (the pinned messages), `pinned_loading` (the list not answered yet), `pinned_empty`
/// (no pinned message), `pinned_failed` (the core could not list them), `threads` (the threads of
/// the room, the first page), `threads_loading` (the first page not answered yet), `threads_empty`
/// (no thread), `threads_failed` (the core could not list them), `threads_long` (more threads than
/// fit, with the "Load more" button), `threads_next_failed` (the first page with rows, then the
/// next page failed: the retry), `threads_mine` (the "My threads" tab selected, with its threads),
/// `files` (the files of the room), `files_loading` (the first page
/// not answered yet), `files_empty` (no file), `files_long` (more files than fit, with the "Load
/// more" button), `files_failed` (the core could not list them), `member_ignored` (Carol, whom we ignore: the
/// button stops ignoring), `member_not_ignored` (Carol, not ignored: the button ignores her),
/// `notifications` (the notifications, read and unread, a highlight), `notifications_loading` (the
/// first page not answered yet), `notifications_empty` (none), `notifications_long` (more
/// notifications than fit, with the "Load more" button), and `notifications_failed` (the core
/// could not list them), `notifications_mentions` (the "Mentions" filter on: the highlights only),
/// and `notifications_mentions_empty` (the filter on, no highlight), and `notifications_unknown_room`
/// (a room the client does not know: the raw room and sender IDs stand for the names).
pub fn page() -> Page {
    Page {
        name: "right_panel",
        fixtures: &[
            "summary",
            "no_room",
            "long",
            "no_summary",
            "loading",
            "people",
            "filter",
            "no_matches",
            "member",
            "member_no_power",
            "member_invited",
            "member_power",
            "self",
            "kick_confirm",
            "error",
            "extensions",
            "pinned",
            "pinned_loading",
            "pinned_empty",
            "pinned_failed",
            "threads",
            "threads_loading",
            "threads_empty",
            "threads_failed",
            "threads_long",
            "threads_next_failed",
            "threads_mine",
            "files",
            "files_loading",
            "files_empty",
            "files_long",
            "files_failed",
            "member_ignored",
            "member_not_ignored",
            "notifications",
            "notifications_loading",
            "notifications_empty",
            "notifications_long",
            "notifications_failed",
            "notifications_mentions",
            "notifications_mentions_empty",
            "notifications_unknown_room",
            "people_note",
            "member_note",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut state = State::default();
    let (room_id, summary) = match fixture {
        "no_room" => (None, None),
        "long" => (Some(fixtures::room_id()), Some(fixtures::long_room())),
        "no_summary" => (Some(fixtures::room_id()), None),
        _ => (Some(fixtures::room_id()), Some(fixtures::room())),
    };
    state.set_room(room_id, summary);
    if fixture != "loading" {
        state.on_members(ListDiff::Reset(fixtures::members()));
    }
    state.set_own_user(Some(fixtures::user(fixtures::BOB)));
    match fixture {
        "people" => {
            let _ = state.update(PanelMessage::OpenPeople);
        }
        "people_note" => {
            state.set_user_notes_on(true);
            state.on_event(&Event::Extras(ExtrasEvt::UserNotes {
                request: None,
                notes: vec![UserNote {
                    user: fixtures::user(fixtures::CAROL),
                    note: NoteText("Prefers asynchronous reviews.".to_owned()),
                }],
            }));
            let _ = state.update(PanelMessage::OpenPeople);
        }
        "member_note" => {
            state.set_user_notes_on(true);
            state.on_event(&Event::Extras(ExtrasEvt::UserNotes {
                request: None,
                notes: vec![UserNote {
                    user: fixtures::user(fixtures::CAROL),
                    note: NoteText("Prefers asynchronous reviews.\nLives in Berlin.".to_owned()),
                }],
            }));
            let _ = state.update(PanelMessage::OpenPeople);
            let _ = state.update(PanelMessage::OpenMember(fixtures::user(fixtures::CAROL)));
        }
        "filter" => {
            let _ = state.update(PanelMessage::OpenPeople);
            let _ = state.update(PanelMessage::Filter("bo".to_owned()));
        }
        "no_matches" => {
            let _ = state.update(PanelMessage::OpenPeople);
            let _ = state.update(PanelMessage::Filter("zzz".to_owned()));
        }
        "member" => {
            let _ = state.update(PanelMessage::OpenPeople);
            let _ = state.update(PanelMessage::OpenMember(fixtures::user(fixtures::CAROL)));
        }
        "member_no_power" => {
            state.set_own_user(Some(fixtures::user(fixtures::CAROL)));
            let _ = state.update(PanelMessage::OpenPeople);
            let _ = state.update(PanelMessage::OpenMember(fixtures::user(fixtures::BOB)));
        }
        "member_invited" => {
            let _ = state.update(PanelMessage::OpenPeople);
            let _ = state.update(PanelMessage::OpenMember(fixtures::user(fixtures::DAVE)));
        }
        "member_power" => {
            state.set_own_user(Some(fixtures::user(fixtures::ALICE)));
            let _ = state.update(PanelMessage::OpenPeople);
            let _ = state.update(PanelMessage::OpenMember(fixtures::user(fixtures::CAROL)));
        }
        "self" => {
            let _ = state.update(PanelMessage::OpenPeople);
            let _ = state.update(PanelMessage::OpenMember(fixtures::user(fixtures::BOB)));
        }
        "kick_confirm" => {
            let _ = state.update(PanelMessage::OpenPeople);
            let _ = state.update(PanelMessage::OpenMember(fixtures::user(fixtures::CAROL)));
            let _ = state.update(PanelMessage::AskKick(fixtures::user(fixtures::CAROL)));
            let _ = state.update(PanelMessage::Reason("Spam in the room".to_owned()));
        }
        "error" => {
            let _ = state.update(PanelMessage::OpenPeople);
            let _ = state.update(PanelMessage::OpenMember(fixtures::user(fixtures::CAROL)));
            let _ = state.update(PanelMessage::AskKick(fixtures::user(fixtures::CAROL)));
            let _ = state.update(PanelMessage::ConfirmAction);
            if let Some(request) = find_request(&mut state, |command| match command {
                Command::Rooms(RoomsCmd::KickUser { request, .. }) => Some(*request),
                _ => None,
            }) {
                state.on_event(&Event::Error {
                    area: Area::Rooms,
                    request: Some(request),
                    kind: ErrorKind::Network,
                });
            }
        }
        "extensions" => {
            let _ = state.update(PanelMessage::OpenExtensions);
        }
        "pinned" | "pinned_empty" | "pinned_failed" | "pinned_loading" => {
            let _ = state.update(PanelMessage::OpenPinned);
            let request = find_request(&mut state, |command| match command {
                Command::Rooms(RoomsCmd::GetPinnedEvents { request, .. }) => Some(*request),
                _ => None,
            });
            if let Some(request) = request {
                match fixture {
                    "pinned" => state.on_event(&Event::Rooms(RoomsEvt::PinnedEvents {
                        request,
                        events: fixtures::pinned_events(),
                    })),
                    "pinned_empty" => state.on_event(&Event::Rooms(RoomsEvt::PinnedEvents {
                        request,
                        events: Vec::new(),
                    })),
                    "pinned_failed" => state.on_event(&Event::Error {
                        area: Area::Rooms,
                        request: Some(request),
                        kind: ErrorKind::Network,
                    }),
                    _ => {}
                }
            }
        }
        "threads_next_failed" => {
            let _ = state.update(PanelMessage::OpenThreads);
            let request = find_request(&mut state, |command| match command {
                Command::Timeline(TimelineCmd::ListThreads { request, .. }) => Some(*request),
                _ => None,
            });
            if let Some(request) = request {
                state.on_event(&Event::Timeline(TimelineEvt::Threads {
                    request,
                    room: fixtures::room_id(),
                    threads: fixtures::threads(),
                    next: Some("gallery-token".to_owned()),
                }));
                let _ = state.update(PanelMessage::LoadMoreThreads);
                let next = find_request(&mut state, |command| match command {
                    Command::Timeline(TimelineCmd::ListThreads { request, .. }) => Some(*request),
                    _ => None,
                });
                if let Some(next) = next {
                    state.on_event(&Event::Error {
                        area: Area::Timeline,
                        request: Some(next),
                        kind: ErrorKind::Network,
                    });
                }
            }
        }
        "threads_mine" => {
            let _ = state.update(PanelMessage::OpenThreads);
            let _ = state.take_outbox();
            let _ = state.update(PanelMessage::ThreadFilter(ThreadFilter::Mine));
            let request = find_request(&mut state, |command| match command {
                Command::Timeline(TimelineCmd::ListThreads { request, .. }) => Some(*request),
                _ => None,
            });
            if let Some(request) = request {
                state.on_event(&Event::Timeline(TimelineEvt::Threads {
                    request,
                    room: fixtures::room_id(),
                    threads: fixtures::threads_mine(),
                    next: None,
                }));
            }
        }
        "threads" | "threads_loading" | "threads_empty" | "threads_failed" | "threads_long" => {
            let _ = state.update(PanelMessage::OpenThreads);
            let request = find_request(&mut state, |command| match command {
                Command::Timeline(TimelineCmd::ListThreads { request, .. }) => Some(*request),
                _ => None,
            });
            if let Some(request) = request {
                let room = fixtures::room_id();
                match fixture {
                    "threads" => state.on_event(&Event::Timeline(TimelineEvt::Threads {
                        request,
                        room,
                        threads: fixtures::threads(),
                        next: None,
                    })),
                    "threads_long" => state.on_event(&Event::Timeline(TimelineEvt::Threads {
                        request,
                        room,
                        threads: fixtures::threads_long(),
                        next: Some("gallery-token".to_owned()),
                    })),
                    "threads_empty" => state.on_event(&Event::Timeline(TimelineEvt::Threads {
                        request,
                        room,
                        threads: Vec::new(),
                        next: None,
                    })),
                    "threads_failed" => state.on_event(&Event::Error {
                        area: Area::Timeline,
                        request: Some(request),
                        kind: ErrorKind::Network,
                    }),
                    _ => {}
                }
            }
        }
        "files" | "files_loading" | "files_empty" | "files_long" | "files_failed" => {
            let _ = state.update(PanelMessage::OpenFiles);
            let request = find_request(&mut state, |command| match command {
                Command::Timeline(TimelineCmd::ListFiles { request, .. }) => Some(*request),
                _ => None,
            });
            if let Some(request) = request {
                let room = fixtures::room_id();
                match fixture {
                    "files" => state.on_event(&Event::Timeline(TimelineEvt::Files {
                        request,
                        room,
                        files: fixtures::files(),
                        next: None,
                    })),
                    "files_long" => state.on_event(&Event::Timeline(TimelineEvt::Files {
                        request,
                        room,
                        files: fixtures::files_long(),
                        next: Some("gallery-token".to_owned()),
                    })),
                    "files_empty" => state.on_event(&Event::Timeline(TimelineEvt::Files {
                        request,
                        room,
                        files: Vec::new(),
                        next: None,
                    })),
                    "files_failed" => state.on_event(&Event::Error {
                        area: Area::Timeline,
                        request: Some(request),
                        kind: ErrorKind::Network,
                    }),
                    _ => {}
                }
            }
        }
        "notifications_mentions" | "notifications_mentions_empty" => {
            // The filter change starts the list for the highlights: the only request queued.
            let _ = state.update(PanelMessage::NotificationsFilter(true));
            let request = find_request(&mut state, |command| match command {
                Command::Rooms(RoomsCmd::ListNotifications {
                    request,
                    only_highlight: true,
                    ..
                }) => Some(*request),
                _ => None,
            });
            if let Some(request) = request {
                let items = match fixture {
                    "notifications_mentions" => fixtures::notifications_mentions(),
                    _ => Vec::new(),
                };
                state.on_event(&Event::Rooms(RoomsEvt::Notifications {
                    request,
                    items,
                    next: None,
                }));
            }
        }
        "notifications"
        | "notifications_loading"
        | "notifications_empty"
        | "notifications_long"
        | "notifications_unknown_room"
        | "notifications_failed" => {
            let _ = state.update(PanelMessage::OpenNotifications);
            let request = find_request(&mut state, |command| match command {
                Command::Rooms(RoomsCmd::ListNotifications { request, .. }) => Some(*request),
                _ => None,
            });
            if let Some(request) = request {
                match fixture {
                    "notifications" => state.on_event(&Event::Rooms(RoomsEvt::Notifications {
                        request,
                        items: fixtures::notifications(),
                        next: None,
                    })),
                    "notifications_long" => {
                        state.on_event(&Event::Rooms(RoomsEvt::Notifications {
                            request,
                            items: fixtures::notifications_long(),
                            next: Some("gallery-token".to_owned()),
                        }))
                    }
                    "notifications_unknown_room" => {
                        state.on_event(&Event::Rooms(RoomsEvt::Notifications {
                            request,
                            items: fixtures::notifications_unknown_room(),
                            next: None,
                        }))
                    }
                    "notifications_empty" => {
                        state.on_event(&Event::Rooms(RoomsEvt::Notifications {
                            request,
                            items: Vec::new(),
                            next: None,
                        }))
                    }
                    "notifications_failed" => state.on_event(&Event::Error {
                        area: Area::Rooms,
                        request: Some(request),
                        kind: ErrorKind::Network,
                    }),
                    _ => {}
                }
            }
        }
        "member_ignored" | "member_not_ignored" => {
            let _ = state.update(PanelMessage::OpenPeople);
            let _ = state.update(PanelMessage::OpenMember(fixtures::user(fixtures::CAROL)));
            let request = find_request(&mut state, |command| match command {
                Command::Rooms(RoomsCmd::GetIgnoredUsers { request }) => Some(*request),
                _ => None,
            });
            if let Some(request) = request {
                let users = match fixture {
                    "member_ignored" => vec![fixtures::user(fixtures::CAROL)],
                    _ => Vec::new(),
                };
                state.on_event(&Event::Rooms(RoomsEvt::IgnoredUsers { request, users }));
            }
        }
        _ => {}
    }
    let mut page = PanelPage {
        state,
        log: Vec::new(),
    };
    page.drain();
    Box::new(page)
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
                PanelIntent::OpenThread(root) => {
                    format!("intent: open thread {}", root.as_str())
                }
                PanelIntent::OpenRoom(room) => {
                    format!("intent: open room {}", room.as_str())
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
    fn summary_contains_the_room_name_and_topic() {
        let out = dump("summary");
        assert!(out.contains(fixtures::ROOM_NAME), "{out}");
        assert!(out.contains(fixtures::TOPIC), "{out}");
        assert!(out.contains("3 members"), "{out}");
    }

    #[test]
    fn summary_lists_pinned_extensions_and_settings() {
        let out = dump("summary");
        assert!(out.contains("Pinned messages"), "{out}");
        assert!(out.contains("Extensions"), "{out}");
        assert!(out.contains("Settings"), "{out}");
    }

    #[test]
    fn settings_row_is_hidden_without_a_summary() {
        let out = dump("no_summary");
        assert!(!out.contains("Settings"), "{out}");
    }

    #[test]
    fn no_room_says_no_room() {
        let out = dump("no_room");
        assert!(out.contains("No room selected"), "{out}");
    }

    #[test]
    fn no_summary_shows_the_room_id_as_the_name() {
        let out = dump("no_summary");
        assert!(out.contains(fixtures::ROOM_ID), "{out}");
        assert!(!out.contains(fixtures::TOPIC), "{out}");
        assert!(!out.contains("Invite"), "{out}");
    }

    #[test]
    fn loading_hides_the_member_count() {
        let out = dump("loading");
        assert!(out.contains("People"), "{out}");
        assert!(!out.contains("members"), "{out}");
        assert!(!out.contains("1 member"), "{out}");
    }

    #[test]
    fn people_lists_joined_then_invited_and_hides_banned() {
        let out = dump("people");
        assert!(out.contains("Alice"), "{out}");
        assert!(out.contains("Dave"), "{out}");
        assert!(!out.contains("Erin"), "{out}");
        let alice = out.find("Alice").expect("Alice is listed");
        let dave = out.find("Dave").expect("Dave is listed");
        assert!(alice < dave, "{out}");
    }

    #[test]
    fn filter_keeps_the_matching_rows() {
        let out = dump("filter");
        assert!(out.contains("Bob"), "{out}");
        assert!(!out.contains("Alice"), "{out}");
    }

    #[test]
    fn people_note_fixture_shows_a_note_icon_for_the_noted_member() {
        let out = dump("people_note");
        assert!(out.contains("Has a note"), "{out}");
    }

    #[test]
    fn member_note_fixture_shows_the_note_editor() {
        let out = dump("member_note");
        assert!(out.contains("Note"), "{out}");
        assert!(out.contains("Private note about this person"), "{out}");
    }

    #[test]
    fn no_matches_says_so() {
        let out = dump("no_matches");
        assert!(out.contains("No one matches this filter"), "{out}");
    }

    #[test]
    fn member_with_power_shows_remove_and_ban() {
        let out = dump("member");
        assert!(out.contains("Remove from room"), "{out}");
        assert!(out.contains("Ban from room"), "{out}");
    }

    #[test]
    fn member_shows_message_and_verify() {
        let out = dump("member");
        assert!(out.contains("Send message"), "{out}");
        assert!(out.contains("Verify"), "{out}");
    }

    #[test]
    fn self_hides_send_message_and_verify() {
        let out = dump("self");
        assert!(out.contains("Bob"), "{out}");
        assert!(!out.contains("Send message"), "{out}");
        assert!(!out.contains("Verify"), "{out}");
    }

    #[test]
    fn summary_offers_report_room() {
        let out = dump("summary");
        assert!(out.contains("Report room"), "{out}");
    }

    #[test]
    fn report_room_is_hidden_without_a_summary() {
        let out = dump("no_summary");
        assert!(!out.contains("Report room"), "{out}");
    }

    #[test]
    fn member_offers_report_user() {
        let out = dump("member");
        assert!(out.contains("Report"), "{out}");
    }

    #[test]
    fn self_hides_report_user() {
        let out = dump("self");
        assert!(!out.contains("Report"), "{out}");
    }

    #[test]
    fn member_without_power_hides_remove_and_ban() {
        let out = dump("member_no_power");
        assert!(!out.contains("Remove from room"), "{out}");
        assert!(!out.contains("Ban from room"), "{out}");
    }

    #[test]
    fn member_invited_has_no_message_action() {
        let out = dump("member_invited");
        assert!(!out.contains("Send message"), "{out}");
        // The panel says the member is invited, not joined.
        assert!(out.contains("Invited"), "{out}");
    }

    #[test]
    fn member_power_shows_the_power_dropdown() {
        let out = dump("member_power");
        assert!(out.contains("Power level"), "{out}");
        assert!(out.contains("Remove from room"), "{out}");
    }

    #[test]
    fn kick_confirm_asks_the_question_and_the_reason() {
        let out = dump("kick_confirm");
        // Carol has no display name: the question names her user ID.
        assert!(
            out.contains("Remove @carol:lattice.test from the room?"),
            "{out}"
        );
        // The fixture types a reason: the field shows it instead of its placeholder.
        assert!(out.contains("Spam in the room"), "{out}");
        assert!(out.contains("Confirm"), "{out}");
        assert!(out.contains("Cancel"), "{out}");
    }

    #[test]
    fn error_says_the_action_failed() {
        let out = dump("error");
        assert!(out.contains("The action failed"), "{out}");
    }

    #[test]
    fn extensions_is_a_placeholder() {
        let out = dump("extensions");
        assert!(out.contains("Extensions are not available yet."), "{out}");
    }

    #[test]
    fn pinned_lists_the_messages_and_their_senders() {
        let out = dump("pinned");
        assert!(out.contains("Sprint goals"), "{out}");
        assert!(out.contains("Meeting notes, week 42"), "{out}");
        assert!(out.contains("Message unavailable"), "{out}");
        assert!(out.contains("Alice"), "{out}");
        assert!(out.contains("3 pinned messages"), "{out}");
    }

    #[test]
    fn pinned_loading_says_loading() {
        let out = dump("pinned_loading");
        assert!(out.contains("Loading pinned messages"), "{out}");
    }

    #[test]
    fn pinned_empty_says_so() {
        let out = dump("pinned_empty");
        assert!(out.contains("No pinned messages"), "{out}");
    }

    #[test]
    fn pinned_failed_says_so() {
        let out = dump("pinned_failed");
        assert!(out.contains("Failed to load pinned messages"), "{out}");
    }

    #[test]
    fn summary_lists_threads_and_files() {
        let out = dump("summary");
        assert!(out.contains("Threads"), "{out}");
        assert!(out.contains("Files"), "{out}");
    }

    #[test]
    fn threads_lists_the_roots_and_their_replies() {
        let out = dump("threads");
        assert!(out.contains("Should we move the sprint review?"), "{out}");
        assert!(out.contains("3 replies"), "{out}");
        assert!(out.contains("Message unavailable"), "{out}");
        assert!(!out.contains("Load more"), "{out}");
    }

    #[test]
    fn threads_loading_says_loading() {
        let out = dump("threads_loading");
        assert!(out.contains("Loading threads"), "{out}");
    }

    #[test]
    fn threads_empty_says_so() {
        let out = dump("threads_empty");
        assert!(out.contains("No threads in this room"), "{out}");
    }

    #[test]
    fn threads_failed_says_so_and_retries() {
        let out = dump("threads_failed");
        assert!(out.contains("Failed to load threads"), "{out}");
        assert!(out.contains("Retry"), "{out}");
    }

    #[test]
    fn threads_long_offers_load_more() {
        let out = dump("threads_long");
        assert!(out.contains("Thread number 1 "), "{out}");
        assert!(out.contains("Load more"), "{out}");
    }

    #[test]
    fn files_lists_the_names_and_senders() {
        let out = dump("files");
        assert!(out.contains("agenda.pdf"), "{out}");
        assert!(out.contains("tiles.png"), "{out}");
        assert!(out.contains("notes.txt"), "{out}");
        assert!(out.contains("Alice"), "{out}");
    }

    #[test]
    fn files_empty_says_so() {
        let out = dump("files_empty");
        assert!(out.contains("No files in this room"), "{out}");
    }

    #[test]
    fn files_failed_says_so_and_retries() {
        let out = dump("files_failed");
        assert!(out.contains("Failed to load files"), "{out}");
        assert!(out.contains("Retry"), "{out}");
    }

    #[test]
    fn threads_next_failed_keeps_rows_and_retries() {
        let out = dump("threads_next_failed");
        assert!(out.contains("Should we move the sprint review?"), "{out}");
        assert!(out.contains("Failed to load threads"), "{out}");
        assert!(out.contains("Retry"), "{out}");
    }

    #[test]
    fn threads_mine_shows_the_tabs_and_the_mine_threads() {
        let out = dump("threads_mine");
        assert!(out.contains("All threads"), "{out}");
        assert!(out.contains("My threads"), "{out}");
        assert!(out.contains("Ship the tiles on Friday?"), "{out}");
        assert!(!out.contains("Should we move the sprint review?"), "{out}");
    }

    #[test]
    fn files_loading_says_loading() {
        let out = dump("files_loading");
        assert!(out.contains("Loading files"), "{out}");
    }

    #[test]
    fn files_long_offers_load_more() {
        let out = dump("files_long");
        assert!(out.contains("document-1.pdf"), "{out}");
        assert!(out.contains("Load more"), "{out}");
    }

    #[test]
    fn member_ignored_offers_to_stop_ignoring() {
        let out = dump("member_ignored");
        assert!(out.contains("Stop ignoring"), "{out}");
        assert!(!out.contains("Ignore"), "{out}");
    }

    #[test]
    fn member_not_ignored_offers_to_ignore() {
        let out = dump("member_not_ignored");
        assert!(out.contains("Ignore"), "{out}");
        assert!(!out.contains("Stop ignoring"), "{out}");
    }

    #[test]
    fn notifications_lists_rooms_senders_and_bodies() {
        let out = dump("notifications");
        assert!(out.contains("Notifications"), "{out}");
        assert!(out.contains(fixtures::ROOM_NAME), "{out}");
        assert!(out.contains(fixtures::TEAM_ROOM_NAME), "{out}");
        assert!(out.contains("Can we move the review to Friday?"), "{out}");
        assert!(out.contains("Bob"), "{out}");
        assert!(!out.contains("Load more"), "{out}");
    }

    #[test]
    fn notifications_empty_says_all_caught_up() {
        let out = dump("notifications_empty");
        assert!(out.contains("all caught up"), "{out}");
    }

    #[test]
    fn notifications_loading_says_loading() {
        let out = dump("notifications_loading");
        assert!(out.contains("Loading notifications"), "{out}");
    }

    #[test]
    fn notifications_failed_says_so_and_retries() {
        let out = dump("notifications_failed");
        assert!(out.contains("Failed to load notifications"), "{out}");
        assert!(out.contains("Retry"), "{out}");
    }

    #[test]
    fn notifications_long_offers_load_more() {
        let out = dump("notifications_long");
        assert!(out.contains("Notification number 1 in"), "{out}");
        assert!(out.contains("Load more"), "{out}");
    }

    #[test]
    fn notifications_mentions_shows_the_highlights_only() {
        let out = dump("notifications_mentions");
        assert!(out.contains("Mentions"), "{out}");
        assert!(out.contains("Bob, the tiles are ready for review"), "{out}");
        assert!(!out.contains("Can we move the review to Friday?"), "{out}");
    }

    #[test]
    fn notifications_mentions_empty_says_no_mentions() {
        let out = dump("notifications_mentions_empty");
        assert!(out.contains("You have no mentions."), "{out}");
        assert!(!out.contains("no visible notifications"), "{out}");
    }

    #[test]
    fn notifications_unknown_room_shows_the_raw_ids() {
        let out = dump("notifications_unknown_room");
        assert!(
            out.contains("!unknown-room-with-a-very-long-identifier"),
            "{out}"
        );
        assert!(
            out.contains("@unknown-sender-with-a-very-long-identifier"),
            "{out}"
        );
        assert!(
            out.contains("Hello from a room we have never joined"),
            "{out}"
        );
    }
}
