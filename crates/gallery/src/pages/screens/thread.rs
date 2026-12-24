//! Gallery page of the thread view (W6, task 6.8). The page keeps the thread state: it opens the
//! fixture's thread, feeds it the replies, and applies the messages of the view to it. The
//! composer is a placeholder (an empty column). The commands and intents the state queues are
//! logged. Fixtures are plain `core_api` data; no network.

use core_api::timeline::TimelineEvt;
use core_api::{Area, Command, ErrorKind, Event, ListDiff};
use iced::Element;
use iced::widget::Column;
use ui::app;
use ui::extensions::{ExtCtx, Extensions};
use ui::screens::extras;
use ui::screens::thread::{Intent, State};

use crate::fixtures::screens::thread as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `loaded` (the root and three replies), `loading` (the replies not
/// received yet), `failed` (the pagination failed, nothing loaded), `empty` (the first
/// pagination answered with no replies), `poll` (the loaded thread with a poll reply) and `long`
/// (the loaded thread with a reply that wraps: its right padding is checked).
pub fn page() -> Page {
    Page {
        name: "thread",
        fixtures: &["loaded", "loading", "failed", "empty", "poll", "long"],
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
            Command::Timeline(core_api::timeline::TimelineCmd::PaginateThread {
                request, ..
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
        ext: ui::extensions::new(),
        extras: extras::State::default(),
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
        let ctx = ExtCtx::new(&self.extras);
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

    /// The bounds `[x,y WxH]` at the end of a dumped line, when it has one.
    fn line_bounds(line: &str) -> Option<(f32, f32, f32, f32)> {
        let start = line.rfind('[')?;
        let end = line[start..].find(']')? + start;
        let (xy, wh) = line[start + 1..end].split_once(' ')?;
        let (x, y) = xy.split_once(',')?;
        let (w, h) = wh.split_once('x')?;
        Some((
            x.parse().ok()?,
            y.parse().ok()?,
            w.parse().ok()?,
            h.parse().ok()?,
        ))
    }

    #[test]
    fn long_reply_keeps_the_horizontal_padding_before_the_right_edge() {
        let out = dump("long");
        let line = out
            .lines()
            .find(|line| line.contains("This thread reply is long enough"))
            .unwrap_or_else(|| panic!("long reply missing from:\n{out}"));
        let (x, _y, width, _height) = line_bounds(line.trim_start()).expect("text bounds");
        assert!(x >= 16.0, "reply starts without left padding: {line}");
        assert!(
            x + width <= 800.0 - 16.0 + 0.5,
            "reply reaches the right edge ({}): {line}",
            x + width
        );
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
