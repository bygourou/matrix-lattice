//! Share location dialog (W11, F53): asks for a place and an optional description, then sends a
//! pinned location to the room (or to the thread). The place is typed as `lat, lon`, as a `geo:`
//! URI, or as an OpenStreetMap or Google Maps link. A failed send keeps the form filled in.

use iced::widget::{Space, column, row, text};
use iced::{Element, Length};
use lattice_core::api::timeline::TimelineCmd;
use lattice_core::api::{Command, Event, EventId, RequestId, RoomId, timeline::TimelineEvt};
use url::Url;

use crate::screens::room::tiles::location::{Coordinates, parse_geo_uri};
use crate::t;
use crate::theme;
use crate::widgets::button;
use crate::widgets::text_field::text_field;

/// Reads a place typed by the user: `lat, lon`, a `geo:` URI, or an OpenStreetMap or Google Maps
/// link. `None` when the text is none of these, or when the place is not on the Earth.
pub fn parse_place(input: &str) -> Option<Coordinates> {
    let input = input.trim();
    if input
        .get(..4)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("geo:"))
    {
        return parse_geo_uri(input);
    }
    match Url::parse(input) {
        Ok(url) if matches!(url.scheme(), "http" | "https") => parse_map_url(&url),
        Ok(_) => None,
        Err(_) => parse_pair(input),
    }
}

/// `lat, lon`: two decimal degrees, separated by a comma.
fn parse_pair(text: &str) -> Option<Coordinates> {
    let (latitude, longitude) = text.split_once(',')?;
    Coordinates::new(
        latitude.trim().parse().ok()?,
        longitude.trim().parse().ok()?,
    )
}

/// The place a map link points to: the `mlat`/`mlon` query or the `#map=zoom/lat/lon` fragment of
/// OpenStreetMap, the `/@lat,lon` path or the `q` query of Google Maps.
fn parse_map_url(url: &Url) -> Option<Coordinates> {
    let host = url.host_str()?;
    if host.ends_with("openstreetmap.org") {
        let (mut latitude, mut longitude) = (None, None);
        for (key, value) in url.query_pairs() {
            match key.as_ref() {
                "mlat" => latitude = value.parse::<f64>().ok(),
                "mlon" => longitude = value.parse::<f64>().ok(),
                _ => {}
            }
        }
        if let (Some(latitude), Some(longitude)) = (latitude, longitude) {
            return Coordinates::new(latitude, longitude);
        }
        let mut parts = url.fragment()?.strip_prefix("map=")?.split('/');
        parts.next()?;
        let latitude = parts.next()?.parse::<f64>().ok()?;
        let longitude = parts.next()?.parse::<f64>().ok()?;
        return Coordinates::new(latitude, longitude);
    }
    if host.contains("google.") {
        if let Some((_, after)) = url.path().split_once("/@") {
            let mut parts = after.split(',');
            let latitude = parts.next()?.parse::<f64>().ok()?;
            let longitude = parts.next()?.parse::<f64>().ok()?;
            return Coordinates::new(latitude, longitude);
        }
        let query = url
            .query_pairs()
            .find(|(key, _)| key.as_ref() == "q")
            .map(|(_, value)| value.into_owned())?;
        return parse_pair(&query);
    }
    None
}

/// Dialog state.
#[derive(Debug, Default)]
pub struct State {
    /// The room the location is sent to, `None` while the dialog is closed.
    room: Option<RoomId>,
    /// The thread root the location is sent in, `None` for the main timeline.
    thread: Option<EventId>,
    /// The place typed.
    place: String,
    /// The description typed.
    description: String,
    /// The user tried to send a place that cannot be read.
    invalid: bool,
    /// Where the send stands.
    phase: Phase,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
}

/// Where the send stands.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// The form is filled in by the user.
    #[default]
    Editing,
    /// Sent; the core's answer awaited.
    Sending(RequestId),
    /// The core failed to queue the location: the form is shown again with an error.
    Failed,
    /// The core queued the location: the dialog is done.
    Done,
}

/// Dialog messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// The user typed the place.
    PlaceChanged(String),
    /// The user typed the description.
    DescriptionChanged(String),
    /// The location is shared (Enter in a field, or the share button).
    Send,
    /// The cancel button was pressed. The parent closes the dialog.
    Cancel,
}

impl State {
    /// Opens the dialog for a location in `room` (in the thread `thread` when it is given).
    pub fn open(&mut self, room: RoomId, thread: Option<EventId>) {
        self.reset();
        self.room = Some(room);
        self.thread = thread;
    }

    /// Closes the dialog. Commands already queued are still sent.
    pub fn close(&mut self) {
        self.reset();
    }

    /// Whether the location was queued, so the dialog closes.
    pub fn is_done(&self) -> bool {
        self.phase == Phase::Done
    }

    /// Applies a core event: the answer to the location sent.
    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::Timeline(TimelineEvt::Queued { request, .. })
                if self.phase == Phase::Sending(*request) =>
            {
                self.phase = Phase::Done;
            }
            Event::Timeline(TimelineEvt::Done { request })
                if self.phase == Phase::Sending(*request) =>
            {
                self.phase = Phase::Done;
            }
            Event::Error {
                request: Some(request),
                ..
            } if self.phase == Phase::Sending(*request) => self.phase = Phase::Failed,
            _ => {}
        }
    }

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) {
        match message {
            Message::PlaceChanged(place) => {
                self.place = place;
                self.invalid = false;
                self.back_to_editing();
            }
            Message::DescriptionChanged(description) => {
                self.description = description;
                self.back_to_editing();
            }
            Message::Send => self.send(),
            // The parent closes the dialog.
            Message::Cancel => {}
        }
    }

    /// Leaves the failed phase when the user edits the form after a failure.
    fn back_to_editing(&mut self) {
        if self.phase == Phase::Failed {
            self.phase = Phase::Editing;
        }
    }

    /// Renders the dialog body: the place, the description, and the buttons.
    pub fn view(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let colors = &tokens.colors;
        let sending = matches!(self.phase, Phase::Sending(_));

        let place_label = t!("w11-location-place");
        let place_help = t!("w11-location-place-help");
        let mut place = text_field(Some(&place_label), &self.place, "", Message::PlaceChanged)
            .help(&place_help);
        if self.invalid {
            let invalid = t!("w11-location-invalid");
            place = place.error(&invalid);
        }
        place = if sending {
            place.disabled()
        } else {
            place.on_submit(Message::Send)
        };

        let description_label = t!("w11-location-description");
        let mut description = text_field(
            Some(&description_label),
            &self.description,
            "",
            Message::DescriptionChanged,
        );
        description = if sending {
            description.disabled()
        } else {
            description.on_submit(Message::Send)
        };

        let mut body =
            column![Element::from(place), Element::from(description)].spacing(tokens.space.x3);
        if self.phase == Phase::Failed {
            body = body
                .push(text(t!("w11-location-share-failed")).color(colors.text_critical_primary));
        }

        let actions = row![
            Space::new().width(Length::Fill),
            button::secondary(&t!("w11-location-cancel"), Some(Message::Cancel)),
            button::primary(
                &t!("w11-location-share"),
                (!sending).then_some(Message::Send)
            ),
        ]
        .spacing(tokens.space.x2);

        body.push(actions).into()
    }

    /// Queues the location, unless one is being sent or the dialog is done. A place that cannot
    /// be read is refused, and the form asks for another one.
    fn send(&mut self) {
        if matches!(self.phase, Phase::Sending(_) | Phase::Done) {
            return;
        }
        let Some(room) = self.room.clone() else {
            return;
        };
        let Some(place) = parse_place(&self.place) else {
            self.invalid = true;
            return;
        };
        let description = Some(self.description.trim())
            .filter(|text| !text.is_empty())
            .map(str::to_owned);
        let request = RequestId::next();
        self.outbox
            .push(Command::Timeline(TimelineCmd::SendLocation {
                request,
                room,
                thread: self.thread.clone(),
                latitude: place.latitude,
                longitude: place.longitude,
                description,
            }));
        self.phase = Phase::Sending(request);
        self.invalid = false;
    }

    /// Clears the dialog for the next opening. Queued commands are kept.
    fn reset(&mut self) {
        self.room = None;
        self.thread = None;
        self.place.clear();
        self.description.clear();
        self.invalid = false;
        self.phase = Phase::Editing;
    }
}

#[cfg(test)]
mod tests {
    use lattice_core::api::{Area, ErrorKind};

    use super::*;

    fn room() -> RoomId {
        RoomId::from("!room:example.org")
    }

    fn open() -> State {
        let mut state = State::default();
        state.open(room(), None);
        state
    }

    /// The send command of the outbox: its request, coordinates and description.
    fn send_of(state: &mut State) -> (RequestId, f64, f64, Option<String>) {
        let commands = state.take_outbox();
        assert_eq!(commands.len(), 1, "one command expected: {commands:?}");
        match &commands[0] {
            Command::Timeline(TimelineCmd::SendLocation {
                request,
                latitude,
                longitude,
                description,
                ..
            }) => (*request, *latitude, *longitude, description.clone()),
            other => panic!("unexpected command {other:?}"),
        }
    }

    fn fill(state: &mut State, place: &str, description: &str) {
        state.update(Message::PlaceChanged(place.to_owned()));
        state.update(Message::DescriptionChanged(description.to_owned()));
    }

    #[test]
    fn place_reads_lat_lon_and_geo_uri() {
        let paris = Some(Coordinates {
            latitude: 48.8566,
            longitude: 2.3522,
        });
        assert_eq!(parse_place("48.8566, 2.3522"), paris);
        assert_eq!(parse_place("  48.8566,2.3522 "), paris);
        assert_eq!(parse_place("geo:48.8566,2.3522"), paris);
        assert_eq!(parse_place("GEO:48.8566,2.3522;u=20"), paris);
    }

    #[test]
    fn place_reads_openstreetmap_links() {
        let paris = Some(Coordinates {
            latitude: 48.8566,
            longitude: 2.3522,
        });
        assert_eq!(
            parse_place(
                "https://www.openstreetmap.org/?mlat=48.8566&mlon=2.3522#map=17/48.8566/2.3522"
            ),
            paris
        );
        assert_eq!(
            parse_place("https://www.openstreetmap.org/#map=17/48.8566/2.3522"),
            paris
        );
    }

    #[test]
    fn place_reads_google_maps_links() {
        let paris = Some(Coordinates {
            latitude: 48.8566,
            longitude: 2.3522,
        });
        assert_eq!(
            parse_place("https://www.google.com/maps/@48.8566,2.3522,15z"),
            paris
        );
        assert_eq!(
            parse_place("https://maps.google.com/?q=48.8566,2.3522"),
            paris
        );
    }

    #[test]
    fn place_refuses_what_is_not_a_place() {
        for input in [
            "",
            "Paris",
            "48.8566",
            "91, 0",
            "0, 181",
            "a, b",
            "https://example.org/?q=48.8566,2.3522",
            "https://www.google.com/maps/search/cafe",
            "https://www.openstreetmap.org/#map=17/x/y",
        ] {
            assert_eq!(parse_place(input), None, "{input}");
        }
    }

    #[test]
    fn share_queues_the_place_with_its_description() {
        let mut state = open();
        fill(&mut state, "48.8566, 2.3522", "  Cafe  ");
        state.update(Message::Send);
        let (_, latitude, longitude, description) = send_of(&mut state);
        assert_eq!((latitude, longitude), (48.8566, 2.3522));
        assert_eq!(description, Some("Cafe".to_owned()));
    }

    #[test]
    fn blank_description_is_sent_as_none() {
        let mut state = open();
        fill(&mut state, "geo:-33.5,151.25", "   ");
        state.update(Message::Send);
        let (_, _, _, description) = send_of(&mut state);
        assert_eq!(description, None);
    }

    #[test]
    fn share_in_a_thread_sends_the_thread() {
        let mut state = State::default();
        state.open(room(), Some(EventId::from("$root")));
        fill(&mut state, "1, 2", "");
        state.update(Message::Send);
        let commands = state.take_outbox();
        match &commands[..] {
            [Command::Timeline(TimelineCmd::SendLocation { thread, .. })] => {
                assert_eq!(thread, &Some(EventId::from("$root")));
            }
            other => panic!("unexpected commands {other:?}"),
        }
    }

    #[test]
    fn unreadable_place_is_refused_until_edited() {
        let mut state = open();
        fill(&mut state, "Paris", "");
        state.update(Message::Send);
        assert!(state.take_outbox().is_empty());
        assert!(state.invalid);

        state.update(Message::PlaceChanged("1, 2".to_owned()));
        assert!(!state.invalid, "an edit clears the error");
        state.update(Message::Send);
        assert_eq!(state.take_outbox().len(), 1);
    }

    #[test]
    fn queued_closes_the_dialog() {
        let mut state = open();
        fill(&mut state, "1, 2", "");
        state.update(Message::Send);
        let (request, _, _, _) = send_of(&mut state);
        state.on_event(&Event::Timeline(TimelineEvt::Queued {
            request,
            room: room(),
        }));
        assert!(state.is_done());
    }

    #[test]
    fn error_keeps_the_form_for_a_retry() {
        let mut state = open();
        fill(&mut state, "1, 2", "Cafe");
        state.update(Message::Send);
        let (request, _, _, _) = send_of(&mut state);
        state.on_event(&Event::Error {
            area: Area::Timeline,
            request: Some(request),
            kind: ErrorKind::Network,
        });
        assert!(!state.is_done());
        assert_eq!(state.phase, Phase::Failed);
        assert_eq!(state.place, "1, 2");
        state.update(Message::Send);
        let (_, latitude, _, description) = send_of(&mut state);
        assert_eq!(latitude, 1.0);
        assert_eq!(description, Some("Cafe".to_owned()));
    }

    #[test]
    fn a_second_send_while_sending_is_ignored() {
        let mut state = open();
        fill(&mut state, "1, 2", "");
        state.update(Message::Send);
        state.update(Message::Send);
        assert_eq!(state.take_outbox().len(), 1);
    }
}
