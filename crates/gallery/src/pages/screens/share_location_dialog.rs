//! Gallery page of the share location dialog (W11, F53; W10, M5c): the empty form, the form with a
//! place and a description typed, the form after the core refuses the location, and the own and
//! live ways with the device position in each of its states. The page keeps the dialog state: its
//! messages are applied to it, and the commands it queues are answered by a fake core, as the app
//! would answer them. The device position is answered by the fixture, as the host would. Fixtures
//! are plain `lattice_core::api` and `ui::host` data; no network. The dark look is the gallery's
//! `--dark` flag.

use iced::Element;
use lattice_core::api::timeline::{TimelineCmd, TimelineEvt};
use lattice_core::api::{Command, Event, RoomId};
use ui::host::{GeoPosition, MapTiles, PositionError};
use ui::screens::message_dialogs::location_picker::Msg as MapMsg;
use ui::screens::message_dialogs::share_location::{Choice, Message as ShareLocationMessage};
use ui::screens::message_dialogs::{Message, State};

use crate::fixtures::screens::message_dialogs as fixtures;
use crate::pages::screens::message_dialogs::{answer_ok, answer_refused, settle};
use crate::registry::{Page, PageMsg, PageView};

/// The answer the fake host gives to a device position asked. `None` leaves the request
/// unanswered, as a host that has not answered yet.
type PositionAnswer = Option<Result<GeoPosition, PositionError>>;

/// The page, with fixtures `share_location` (the empty form), `share_location_filled` (a place
/// and a description typed), `share_location_error` (the same form, sent, and the core refuses
/// the location), `own_locating` (the own way, the position not answered yet), `own_found` (the
/// own way, the position found), `own_denied` (the own way, the position refused) and `live_found`
/// (the live way, the position found, the durations offered), `pin_map` (the pin way with a tile
/// server configured: the map, nothing dropped yet) and `pin_map_placed` (the same, after a click on
/// the map dropped the pin). The tiles are not answered: the map is drawn as it is while they load.
pub fn page() -> Page {
    Page {
        name: "share_location_dialog",
        fixtures: &[
            "share_location",
            "share_location_filled",
            "share_location_error",
            "own_locating",
            "own_found",
            "own_denied",
            "live_found",
            "pin_map",
            "pin_map_placed",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut state = State::default();
    let mut log = Vec::new();
    let position = match fixture {
        "own_found" | "live_found" => Some(Ok(here())),
        "own_denied" => Some(Err(PositionError::Denied)),
        _ => None,
    };
    if fixture.starts_with("pin_map") {
        state.set_map_tiles(Some(MapTiles {
            url_template: "https://tiles.example.org/{z}/{x}/{y}.png".to_owned(),
            attribution: "© Example map contributors".to_owned(),
        }));
    }
    state.open_share_location(RoomId::from(fixtures::MESSAGE_ROOM), None);
    match fixture {
        "pin_map_placed" => click_map(&mut state),
        "share_location_filled" => fill(&mut state),
        "share_location_error" => {
            fill(&mut state);
            state.update(Message::ShareLocation(ShareLocationMessage::Send));
            log = settle(&mut state, answer_refused);
        }
        "own_locating" | "own_found" | "own_denied" => {
            choose(&mut state, Choice::Own, position);
        }
        "live_found" => choose(&mut state, Choice::Live, position),
        _ => {}
    }
    Box::new(SharePage {
        state,
        log,
        position,
    })
}

/// Zooms the map in on Paris, then clicks its centre, as the user does.
fn click_map(state: &mut State) {
    state.update(Message::ShareLocation(ShareLocationMessage::PlaceChanged(
        "48.8566, 2.3522".to_owned(),
    )));
    state.update(Message::ShareLocation(ShareLocationMessage::Map(
        MapMsg::Moved(iced::Point::new(190.0, 130.0)),
    )));
    state.update(Message::ShareLocation(ShareLocationMessage::Map(
        MapMsg::Pressed,
    )));
    state.update(Message::ShareLocation(ShareLocationMessage::Map(
        MapMsg::Released,
    )));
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

/// Picks a way, as the user does, then has the host answer the position asked, if it does.
fn choose(state: &mut State, choice: Choice, position: PositionAnswer) {
    state.update(Message::ShareLocation(
        ShareLocationMessage::ChoiceSelected(choice),
    ));
    answer_position(state, position);
}

/// Answers the device position the dialog asked the host for, when the fixture has an answer.
fn answer_position(state: &mut State, position: PositionAnswer) {
    let wanted = state.take_position_request();
    if let (Some(ask), Some(answer)) = (wanted, position) {
        state.on_position(ask, answer);
    }
}

/// The device position of the fixtures: a Paris street, with a 12 m accuracy.
fn here() -> GeoPosition {
    GeoPosition {
        latitude: 48.8566,
        longitude: 2.3522,
        accuracy_m: Some(12.0),
    }
}

/// The core's answers: as [`answer_ok`], and the live share starts.
fn answer_live(command: &Command) -> Option<Event> {
    match command {
        Command::Timeline(TimelineCmd::StartLiveLocation { request, .. }) => {
            Some(Event::Timeline(TimelineEvt::LiveLocationAnswer {
                request: *request,
                result: Ok(()),
            }))
        }
        _ => answer_ok(command),
    }
}

/// The page: the dialog, the device position the fake host answers, and the log of the dialog's
/// commands.
struct SharePage {
    state: State,
    /// Commands queued since the last [`PageView::take_log`].
    log: Vec<String>,
    /// The answer the fake host gives to the position asks of the dialog.
    position: PositionAnswer,
}

impl PageView for SharePage {
    fn view(&self) -> Element<'_, PageMsg> {
        self.state.view().map(PageMsg::new)
    }

    /// Applies a dialog message, answers the position it asked, then answers the commands it
    /// queued (as the core would) and logs them.
    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        self.state.update(message.clone());
        answer_position(&mut self.state, self.position);
        let log = settle(&mut self.state, answer_live);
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

    #[test]
    fn locating_own_form_waits_for_the_position() {
        let out = dump("own_locating");
        assert!(out.contains("Finding your location"), "{out}");
        assert!(!out.contains("Latitude"), "{out}");
    }

    #[test]
    fn found_own_form_shows_the_position() {
        let out = dump("own_found");
        for wanted in [
            "Latitude 48.85660",
            "longitude 2.35220",
            "Accuracy: about 12 m",
        ] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
    }

    #[test]
    fn denied_own_form_says_why_and_offers_a_retry() {
        let out = dump("own_denied");
        assert!(
            out.contains("was denied permission to fetch your location"),
            "{out}"
        );
        assert!(out.contains("Find my location"), "{out}");
    }

    #[test]
    fn live_form_offers_the_durations() {
        let out = dump("live_found");
        for wanted in ["15 minutes", "1 hour", "8 hours", "Share for 15 minutes"] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
    }

    #[test]
    fn map_form_invites_a_pin_and_credits_the_tiles() {
        let out = dump("pin_map");
        for wanted in ["Select a location", "Zoom in", "Zoom out", "© Example map"] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
        assert!(!out.contains("No map is configured"), "{out}");
    }

    #[test]
    fn map_form_after_a_click_fills_the_place_and_offers_to_move_the_pin() {
        let out = dump("pin_map_placed");
        assert!(out.contains("Select a new location"), "{out}");
        assert!(!out.contains("Select a location\n"), "{out}");
    }

    #[test]
    fn form_without_a_tile_server_keeps_the_coordinates_field() {
        let out = dump("share_location");
        assert!(out.contains("No map is configured"), "{out}");
        assert!(!out.contains("Zoom in"), "{out}");
    }
}
