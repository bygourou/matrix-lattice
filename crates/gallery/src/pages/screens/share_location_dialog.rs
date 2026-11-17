//! Gallery page of the share location dialog (W11, F53): the empty form, the form with a place and
//! a description typed, and the form after the core refuses the location. The page keeps the
//! dialog state: its messages are applied to it, and the commands it queues are answered by a
//! fake core, as the app would answer them. Fixtures are plain `lattice_core::api` data; no
//! network. The dark look is the gallery's `--dark` flag.

use iced::Element;
use lattice_core::api::RoomId;
use ui::screens::message_dialogs::share_location::Message as ShareLocationMessage;
use ui::screens::message_dialogs::{Message, State};

use crate::fixtures::screens::message_dialogs as fixtures;
use crate::pages::screens::message_dialogs::{answer_ok, answer_refused, settle};
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `share_location` (the empty form), `share_location_filled` (a place
/// and a description typed) and `share_location_error` (the same form, sent, and the core
/// refuses the location).
pub fn page() -> Page {
    Page {
        name: "share_location_dialog",
        fixtures: &[
            "share_location",
            "share_location_filled",
            "share_location_error",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut state = State::default();
    let mut log = Vec::new();
    state.open_share_location(RoomId::from(fixtures::MESSAGE_ROOM), None);
    match fixture {
        "share_location_filled" => fill(&mut state),
        "share_location_error" => {
            fill(&mut state);
            state.update(Message::ShareLocation(ShareLocationMessage::Send));
            log = settle(&mut state, answer_refused);
        }
        _ => {}
    }
    Box::new(SharePage { state, log })
}

/// Types the place and the description of the form, as the user does.
fn fill(state: &mut State) {
    state.update(Message::ShareLocation(ShareLocationMessage::PlaceChanged(
        "48.8566, 2.3522".to_owned(),
    )));
    state.update(Message::ShareLocation(
        ShareLocationMessage::DescriptionChanged("Lunch spot".to_owned()),
    ));
}

/// The page: the dialog, and the log of its commands.
struct SharePage {
    state: State,
    /// Commands queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl PageView for SharePage {
    fn view(&self) -> Element<'_, PageMsg> {
        self.state.view().map(PageMsg::new)
    }

    /// Applies a dialog message, then answers the commands it queued (as the core would) and
    /// logs them.
    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        self.state.update(message.clone());
        let log = settle(&mut self.state, answer_ok);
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

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript(page.as_mut(), None).expect("dump")
    }

    #[test]
    fn empty_form_asks_for_a_place() {
        let out = dump("share_location");
        for wanted in ["Place", "Description (optional)", "Share location"] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
        assert!(!out.contains("could not be shared"), "{out}");
    }

    #[test]
    fn filled_form_keeps_the_typed_place() {
        let out = dump("share_location_filled");
        for wanted in ["48.8566, 2.3522", "Lunch spot"] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
        assert!(!out.contains("could not be shared"), "{out}");
    }

    #[test]
    fn error_form_keeps_the_place_with_an_error() {
        let out = dump("share_location_error");
        assert!(out.contains("The location could not be shared"), "{out}");
        assert!(out.contains("48.8566, 2.3522"), "{out}");
    }

    #[test]
    fn error_queues_the_location_once() {
        let mut page = build("share_location_error");
        let log = page.take_log();
        assert_eq!(
            log.iter()
                .filter(|line| line.starts_with("cmd: Timeline(SendLocation"))
                .count(),
            1,
            "{log:?}"
        );
    }
}
