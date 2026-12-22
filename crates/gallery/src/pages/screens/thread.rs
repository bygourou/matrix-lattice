//! Gallery page of the thread view (W6, task 6.8). The page keeps the thread state: it opens the
//! fixture's thread, feeds it the replies, and applies the messages of the view to it. The
//! composer is a placeholder (an empty column). The commands and intents the state queues are
//! logged. Fixtures are plain `lattice_core::api` data; no network.

use iced::Element;
use iced::widget::Column;
use lattice_core::api::timeline::TimelineEvt;
use lattice_core::api::{Area, Command, ErrorKind, Event, ListDiff};
use ui::app;
use ui::extensions::{ExtCtx, Extensions};
use ui::screens::call;
use ui::screens::extras;
use ui::screens::thread::{Intent, State};

use crate::fixtures::screens::thread as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `loaded` (the root and three replies), `loading` (the replies not
/// received yet), `failed` (the pagination failed, nothing loaded), `empty` (the first
/// pagination answered with no replies) and `poll` (the loaded thread with a poll reply).
pub fn page() -> Page {
    Page {
        name: "thread",
        fixtures: &["loaded", "loading", "failed", "empty", "poll"],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut state = State::default();
    state.open(fixtures::room_id(), fixtures::root_id());
    let request = state
        .take_outbox()
        .into_iter()
        .find_map(|command| match command {
            Command::Timeline(lattice_core::api::timeline::TimelineCmd::PaginateThread {
                request,
                ..
            }) => Some(request),
            _ => None,
        });
    match (fixture, request) {
        ("loading", _) | (_, None) => {}
        ("failed", Some(request)) => {
            let _ = state.on_event(&Event::Error {
                area: Area::Timeline,
                request: Some(request),
                kind: ErrorKind::Network,
            });
        }
        ("empty", Some(request)) => {
            let _ = state.on_event(&Event::Timeline(TimelineEvt::Paginated {
                request,
                room: fixtures::room_id(),
                hit_start: true,
            }));
        }
        (_, Some(request)) => {
            let _ = state.on_diff(ListDiff::Reset(fixtures::items_of(fixture)));
            let _ = state.on_event(&Event::Timeline(TimelineEvt::Paginated {
                request,
                room: fixtures::room_id(),
                hit_start: true,
            }));
        }
    }
    let mut page = ThreadPage {
        state,
        ext: Extensions::new(),
        extras: extras::State::default(),
        call: call::State,
        log: Vec::new(),
    };
    page.drain();
    Box::new(page)
}

/// The page: the thread state, and the log of the commands and intents it queues.
struct ThreadPage {
    state: State,
    ext: Extensions,
    extras: extras::State,
    call: call::State,
    /// Commands and intents queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl ThreadPage {
    /// Moves the commands and intents of the state to the log.
    fn drain(&mut self) {
        for command in self.state.take_outbox() {
            self.log.push(format!("cmd: {command:?}"));
        }
        for intent in self.state.take_intents() {
            let line = match intent {
                Intent::Close => "intent: close".to_owned(),
                Intent::SaveMedia { name, .. } => format!("intent: save media {name}"),
                Intent::CopyImage(source) => format!("intent: copy image {}", source.uri.as_str()),
                Intent::OpenImage(picture) => format!("intent: open image {}", picture.name),
                Intent::OpenVideo(clip) => format!("intent: open video {}", clip.name),
                Intent::JumpTo(event) => format!("intent: jump to {}", event.as_str()),
                Intent::Reply(key) => format!("intent: reply {key:?}"),
                Intent::Edit(key) => format!("intent: edit {key:?}"),
                Intent::Quote(text) => format!("intent: quote {} bytes", text.len()),
                Intent::Forward(message) => {
                    format!("intent: forward {}", message.event.as_str())
                }
                Intent::ViewSource(message) => {
                    format!("intent: view source {}", message.event.as_str())
                }
                Intent::EditHistory(message) => {
                    format!("intent: edit history {}", message.event.as_str())
                }
                Intent::EndPoll(message) => {
                    format!("intent: end poll {}", message.event.as_str())
                }
                Intent::EditPoll(message) => {
                    format!("intent: edit poll {}", message.event.as_str())
                }
                Intent::JumpByChoice(choice) => format!("intent: jump by {choice:?}"),
                Intent::OpenEvent(room, event) => {
                    format!("intent: open event {} in {}", event.as_str(), room.as_str())
                }
                Intent::Report { message, .. } => {
                    format!("intent: report {}", message.event.as_str())
                }
            };
            self.log.push(line);
        }
    }
}

impl PageView for ThreadPage {
    fn view(&self) -> Element<'_, PageMsg> {
        let ctx = ExtCtx {
            extras: &self.extras,
            call: &self.call,
        };
        let composer: Element<'_, app::Message> = Column::new().into();
        self.state
            .view(&self.ext, &ctx, composer, false)
            .map(PageMsg::new)
    }

    /// Applies one of the thread's messages and logs it. The task it returns is not run (the
    /// gallery has no runtime).
    fn update(&mut self, msg: &PageMsg) {
        let Some(app::Message::Thread(message)) = msg.downcast::<app::Message>() else {
            return;
        };
        self.log.push(format!("thread: {message:?}"));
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
    use ui::screens::thread::Message as ThreadMessage;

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
    fn loaded_shows_the_root_and_the_replies() {
        let out = dump("loaded");
        assert!(out.contains("Thread"), "{out}");
        assert!(out.contains("Should we move the sync to Friday?"), "{out}");
        assert!(out.contains("Friday works for me"), "{out}");
        assert!(out.contains("Great, I will send the invite"), "{out}");
        assert!(!out.contains("Loading thread"), "{out}");
    }

    #[test]
    fn poll_shows_the_poll_reply_in_the_thread() {
        let out = dump("poll");
        for expected in ["Which day?", "Friday", "Monday", "Based on 3 votes"] {
            assert!(out.contains(expected), "{expected} missing in:\n{out}");
        }
    }

    #[test]
    fn loading_says_the_thread_is_loading() {
        let out = dump("loading");
        assert!(out.contains("Loading thread"), "{out}");
        assert!(!out.contains("Friday works for me"), "{out}");
    }

    #[test]
    fn failed_says_the_thread_could_not_be_loaded() {
        let out = dump("failed");
        assert!(out.contains("The thread could not be loaded."), "{out}");
        assert!(!out.contains("Loading thread"), "{out}");
    }

    #[test]
    fn empty_says_there_are_no_replies() {
        let out = dump("empty");
        assert!(out.contains("No replies yet."), "{out}");
        assert!(!out.contains("Loading thread"), "{out}");
        assert!(!out.contains("Friday works for me"), "{out}");
    }

    #[test]
    fn close_button_queues_the_close_intent() {
        let mut page = build("loaded");
        page.take_log();
        let msg = PageMsg::new(app::Message::Thread(ThreadMessage::Close));
        page.update(&msg);
        let log = page.take_log();
        assert!(log.iter().any(|line| line == "intent: close"), "{log:?}");
    }
}
