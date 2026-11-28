//! Gallery page of the schedule message dialog (W16.1): the presets, a custom date and time, and a
//! schedule the core refused. The page keeps the dialog state; the commands it queues are logged and
//! not answered (the fixture `refused` answers the one it makes with an error, as the core would).
//! The times the dialog shows follow the clock, so the tests check the labels, not the times.

use iced::widget::Space;
use iced::{Element, Length};
use lattice_core::api::timeline::{TextFormat, TextMessage};
use lattice_core::api::{Area, Command, ErrorKind, Event, RequestId, RoomId, ScheduledCmd};
use ui::screens::dialogs::schedule::{Message, Preset, State};
use ui::widgets::modal;

use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `picker` (the presets, one hour picked), `custom` (a typed day and time,
/// in the future) and `refused` (the core refused the schedule: the dialog says so).
pub fn page() -> Page {
    Page {
        name: "schedule_dialog",
        fixtures: &["picker", "custom", "refused"],
        build,
    }
}

/// Height of the base the dialog is centred over, in logical pixels.
const BASE_HEIGHT: f32 = 640.0;

/// The room the message goes to, and the message.
const ROOM: &str = "!design:lattice.test";
const BODY: &str = "Lunch at noon?";

fn build(fixture: &str) -> Box<dyn PageView> {
    Box::new(open(fixture))
}

/// The page for `fixture`, opened and driven as the fixture says.
fn open(fixture: &str) -> SchedulePage {
    let mut state = State::default();
    let message = TextMessage {
        body: BODY.to_owned(),
        format: TextFormat::Plain,
        kind: Default::default(),
        emoticons: Vec::new(),
    };
    state.open(RoomId::from(ROOM), message, false);
    let mut log = Vec::new();
    match fixture {
        "custom" => {
            state.update(Message::Pick(Preset::Custom));
            state.update(Message::Date("2099-01-01".to_owned()));
            state.update(Message::Time("09:00".to_owned()));
        }
        "refused" => {
            state.update(Message::Confirm);
            if let Some(request) = settle(&mut state, &mut log) {
                state.on_event(&Event::Error {
                    area: Area::Scheduled,
                    request: Some(request),
                    kind: ErrorKind::Network,
                });
            }
        }
        _ => {}
    }
    SchedulePage { state, log }
}

/// Logs the commands the dialog queued. Returns the request of the schedule, if one was queued.
fn settle(state: &mut State, log: &mut Vec<String>) -> Option<RequestId> {
    let mut request = None;
    for command in state.take_outbox() {
        log.push(format!("cmd: {command:?}"));
        if let Command::Scheduled(ScheduledCmd::Schedule { request: sent, .. }) = command {
            request = Some(sent);
        }
    }
    request
}

/// The page: the dialog over an empty base, its messages wrapped as [`PageMsg`], and the log of
/// what the dialog asked and queued.
struct SchedulePage {
    state: State,
    /// Commands since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl PageView for SchedulePage {
    fn view(&self) -> Element<'_, PageMsg> {
        // The base gives the page its height: the dialog is centred over it.
        modal::modal(
            Space::new().width(Length::Fill).height(BASE_HEIGHT).into(),
            self.state.dialog(PageMsg::new),
            None,
        )
    }

    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        self.state.update(message.clone());
        let _ = settle(&mut self.state, &mut self.log);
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

    /// The radio labels of the presets are drawn by the radio widget, which the dump does not
    /// list: the picker is checked on its title, its preview and its actions.
    #[test]
    fn picker_fixture_shows_the_title_the_preview_and_the_actions() {
        let out = dump("picker");
        for wanted in ["Schedule message", "Sends", "Schedule", "Close"] {
            assert!(out.contains(wanted), "missing {wanted:?} in:\n{out}");
        }
    }

    #[test]
    fn custom_fixture_shows_the_typed_day_and_time() {
        let out = dump("custom");
        for wanted in ["Date", "Time", "2099-01-01", "09:00", "Sends"] {
            assert!(out.contains(wanted), "missing {wanted:?} in:\n{out}");
        }
    }

    #[test]
    fn refused_fixture_says_the_message_was_not_scheduled() {
        let out = dump("refused");
        assert!(
            out.contains("The message could not be scheduled"),
            "missing the refusal in:\n{out}"
        );
    }
}
