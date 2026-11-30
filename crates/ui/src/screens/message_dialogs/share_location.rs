//! Share location dialog (W11, F53; W10, M5c). The location is shared in a room, or in a thread,
//! in one of three ways, as in Element:
//!
//! - "Drop a Pin": a place typed by the user, sent as a pinned location;
//! - "My current location": the device position, asked of the OS once, sent once;
//! - "My live location": the device position, shared live for 15 minutes, 1 hour or 8 hours.
//!   Not offered in a thread, as in Element.
//!
//! The device position is asked of the host by the app: [`State::take_position_request`] gives the
//! sequence number of the ask, and the app hands the answer back to [`State::on_position`] with
//! it. An answer to an ask that is no longer awaited is dropped. A live share is handed to the
//! app ([`State::take_live_start`]) only once the core has confirmed it. A failed send keeps the
//! form filled in. A place is read as `lat, lon`, as a `geo:` URI, or as an OpenStreetMap or
//! Google Maps link.

use crate::theme::fonts::text;
use iced::widget::{Space, column, responsive, row};
use iced::{Element, Length};
use lattice_core::api::timeline::{TimelineCmd, TimelineEvt};
use lattice_core::api::{Command, Event, EventId, RequestId, RoomId};
use url::Url;

use crate::host::{GeoPosition, MapTiles, PositionError};
use crate::screens::message_dialogs::location_picker::{self, Picker};
use crate::screens::room::tiles::location::{Coordinates, parse_geo_uri};
use crate::t;
use crate::theme::{self, Tokens};
use crate::widgets::button;
use crate::widgets::error_text::error_text;
use crate::widgets::text_field::text_field;

/// Average width of a label glyph, in em, to estimate whether the ways fit side by side.
const GLYPH_EM: f32 = 0.6;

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

/// The way the location is shared.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// A place typed by the user, sent as a pinned location.
    #[default]
    Pin,
    /// The device position, sent once.
    Own,
    /// The device position, shared live for the chosen duration.
    Live,
}

/// How long a live share lasts.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum LiveDuration {
    /// 15 minutes: the default.
    #[default]
    Minutes15,
    /// One hour.
    Hour1,
    /// Eight hours.
    Hours8,
}

impl LiveDuration {
    /// The durations offered, shortest first.
    pub const ALL: [LiveDuration; 3] = [
        LiveDuration::Minutes15,
        LiveDuration::Hour1,
        LiveDuration::Hours8,
    ];

    /// The length of the share, in milliseconds.
    pub fn millis(self) -> u64 {
        const MINUTE: u64 = 60_000;
        match self {
            LiveDuration::Minutes15 => 15 * MINUTE,
            LiveDuration::Hour1 => 60 * MINUTE,
            LiveDuration::Hours8 => 8 * 60 * MINUTE,
        }
    }

    /// The name of the duration, as its button and the share button show it.
    fn label(self) -> String {
        match self {
            LiveDuration::Minutes15 => t!("w10-location-duration-15min"),
            LiveDuration::Hour1 => t!("w10-location-duration-1h"),
            LiveDuration::Hours8 => t!("w10-location-duration-8h"),
        }
    }
}

/// Where the device position stands, for the own and live ways.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum PositionState {
    /// Not asked.
    #[default]
    Idle,
    /// Asked of the host, not answered yet.
    Locating,
    /// The device position.
    Found(GeoPosition),
    /// The host gave no position.
    Failed(PositionError),
}

/// A live share the core confirmed. The app starts the beacon timer from it.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveStart {
    /// The request of the `StartLiveLocation` command.
    pub request: RequestId,
    /// The room the share is in.
    pub room: RoomId,
    /// How long the share lasts, in milliseconds.
    pub duration_ms: u64,
    /// The position the share starts from.
    pub first: GeoPosition,
}

/// Dialog state.
#[derive(Debug, Default)]
pub struct State {
    /// The room the location is sent to, `None` while the dialog is closed.
    room: Option<RoomId>,
    /// The thread root the location is sent in, `None` for the main timeline.
    thread: Option<EventId>,
    /// The place typed, or clicked on the map.
    place: String,
    /// The map of the pin way, drawn when a tile server is configured.
    picker: Picker,
    /// The description typed.
    description: String,
    /// The user tried to send a place that cannot be read.
    invalid: bool,
    /// Where the send stands.
    phase: Phase,
    /// The way the location is shared.
    choice: Choice,
    /// The duration of a live share.
    duration: LiveDuration,
    /// The device position, for the own and live ways.
    position: PositionState,
    /// The number of position asks made so far. Each ask gets the next number.
    asks: u64,
    /// The ask whose answer is awaited, `None` when no answer is awaited.
    awaited_ask: Option<u64>,
    /// The ask not yet taken by the app, with its number.
    position_wanted: Option<u64>,
    /// The live share sent, not yet confirmed by the core.
    awaiting_live: Option<LiveStart>,
    /// The live shares the core confirmed, not yet taken by the app.
    confirmed_live: Vec<LiveStart>,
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
    /// The user used the map of the pin way: pan, zoom, or a click that drops the pin.
    Map(location_picker::Msg),
    /// The user picked a way to share the location.
    ChoiceSelected(Choice),
    /// The user picked the duration of the live share.
    DurationSelected(LiveDuration),
    /// The user asks for the device position again, after a failure.
    FindMyLocation,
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
        self.picker.reset();
        let tiles = self.picker.sync();
        self.outbox.extend(tiles);
    }

    /// Sets the tile server of the map of the pin way: `None` leaves the place to be typed.
    pub fn set_map_tiles(&mut self, tiles: Option<MapTiles>) {
        self.picker.set_config(tiles);
    }

    /// Applies a media event to the map: the tiles it asked for. The returned task decodes them off
    /// the UI thread and answers with a [`Message::Map`].
    pub fn on_media(&mut self, event: &Event) -> iced::Task<Message> {
        match event {
            Event::Media(evt) => self.picker.on_evt(evt).map(Message::Map),
            Event::Error {
                request: Some(request),
                ..
            } => {
                self.picker.on_error(request);
                iced::Task::none()
            }
            _ => iced::Task::none(),
        }
    }

    /// Closes the dialog. Commands already queued are still sent, and a live share still awaited
    /// is still confirmed.
    pub fn close(&mut self) {
        self.reset();
    }

    /// Whether the location was queued, so the dialog closes.
    pub fn is_done(&self) -> bool {
        self.phase == Phase::Done
    }

    /// The position ask the app must make, if one is wanted: its number, which the answer carries
    /// back to [`State::on_position`].
    pub fn take_position_request(&mut self) -> Option<u64> {
        self.position_wanted.take()
    }

    /// Applies the host's answer to the position ask number `ask`. An answer to an ask that is no
    /// longer awaited (the user left the way, closed the dialog, or asked again) is dropped.
    pub fn on_position(&mut self, ask: u64, result: Result<GeoPosition, PositionError>) {
        if self.awaited_ask != Some(ask) {
            return;
        }
        self.awaited_ask = None;
        self.position = match result {
            Ok(position) => PositionState::Found(position),
            Err(error) => PositionState::Failed(error),
        };
    }

    /// The next live share the core confirmed, if the app has not taken it yet. A share the core
    /// refused gives nothing.
    pub fn take_live_start(&mut self) -> Option<LiveStart> {
        if self.confirmed_live.is_empty() {
            None
        } else {
            Some(self.confirmed_live.remove(0))
        }
    }

    /// Applies a core event: the answer to the location sent. A live share answer is applied even
    /// when the dialog is closed, so a confirmed share is not lost.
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
            Event::Timeline(TimelineEvt::LiveLocationAnswer { request, result }) => {
                self.on_live_answer(*request, result.is_ok());
            }
            Event::Error {
                request: Some(request),
                ..
            } if self.phase == Phase::Sending(*request) => self.phase = Phase::Failed,
            _ => {}
        }
    }

    /// Applies the core's answer to a live share: confirmed when `ok`, dropped otherwise. An
    /// answer for another request is ignored.
    fn on_live_answer(&mut self, request: RequestId, ok: bool) {
        let Some(start) = self.awaiting_live.take_if(|start| start.request == request) else {
            return;
        };
        if ok {
            self.confirmed_live.push(start);
        }
        if self.phase == Phase::Sending(request) {
            self.phase = if ok { Phase::Done } else { Phase::Failed };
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
                // A place typed moves the map to it.
                if self.picker.is_on()
                    && let Some(place) = parse_place(&self.place)
                {
                    self.picker.center_on(place);
                    let tiles = self.picker.sync();
                    self.outbox.extend(tiles);
                }
            }
            Message::Map(message) => {
                let clicked = self.picker.update(message);
                if let Some(place) = clicked
                    && !self.locked()
                {
                    // The full precision of the click, as Element sends it.
                    self.place = format!("{}, {}", place.latitude, place.longitude);
                    self.invalid = false;
                    self.back_to_editing();
                }
                let tiles = self.picker.sync();
                self.outbox.extend(tiles);
            }
            Message::DescriptionChanged(description) => {
                self.description = description;
                self.back_to_editing();
            }
            Message::ChoiceSelected(choice) => self.choose(choice),
            Message::DurationSelected(duration) => {
                if self.locked() {
                    return;
                }
                self.duration = duration;
                self.back_to_editing();
            }
            Message::FindMyLocation => {
                if matches!(self.position, PositionState::Failed(error) if offers_retry(error)) {
                    self.ask_position();
                }
            }
            Message::Send => self.send(),
            // The parent closes the dialog.
            Message::Cancel => {}
        }
    }

    /// Whether a send is awaited: the form is locked, and Cancel too, until the outcome is known.
    fn sending(&self) -> bool {
        matches!(self.phase, Phase::Sending(_)) || self.awaiting_live.is_some()
    }

    /// Whether the form cannot change: a send is awaited, or the location was queued.
    fn locked(&self) -> bool {
        self.sending() || self.phase == Phase::Done
    }

    /// Whether the share button is enabled: the form is not locked, and the way has what it needs
    /// (the device position found, for the own and live ways).
    pub fn can_share(&self) -> bool {
        if self.locked() {
            return false;
        }
        match self.choice {
            Choice::Pin => true,
            Choice::Own | Choice::Live => matches!(self.position, PositionState::Found(_)),
        }
    }

    /// Whether the cancel button is enabled: not while a send is awaited.
    pub fn can_cancel(&self) -> bool {
        !self.sending()
    }

    /// Whether the live way is offered: not in a thread, as in Element.
    fn offers_live(&self) -> bool {
        self.thread.is_none()
    }

    /// Switches to the way `choice`. The device position is asked once, when the way needs it and
    /// no position is known yet. Ignored while the location is locked.
    fn choose(&mut self, choice: Choice) {
        if self.locked() {
            return;
        }
        if choice == Choice::Live && !self.offers_live() {
            return;
        }
        self.back_to_editing();
        self.choice = choice;
        match choice {
            Choice::Pin => self.leave_locating(),
            Choice::Own | Choice::Live => {
                if matches!(
                    self.position,
                    PositionState::Idle | PositionState::Failed(_)
                ) {
                    self.ask_position();
                }
            }
        }
    }

    /// Asks the host for the device position: the answer is awaited, and carries the number of
    /// this ask.
    fn ask_position(&mut self) {
        self.asks += 1;
        self.awaited_ask = Some(self.asks);
        self.position_wanted = Some(self.asks);
        self.position = PositionState::Locating;
    }

    /// Leaves the locating state: the answer still due is no longer awaited.
    fn leave_locating(&mut self) {
        if self.position == PositionState::Locating {
            self.awaited_ask = None;
            self.position = PositionState::Idle;
        }
    }

    /// Leaves the failed phase when the user edits the form after a failure.
    fn back_to_editing(&mut self) {
        if self.phase == Phase::Failed {
            self.phase = Phase::Editing;
        }
    }

    /// Renders the dialog body: the ways, the way's fields, the description, and the buttons.
    pub fn view(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let sending = self.locked();

        let mut body = column![self.choices_view(sending)].spacing(tokens.space.x3);
        match self.choice {
            Choice::Pin => body = body.push(self.place_view(sending)),
            Choice::Own | Choice::Live => {
                if let Some(found) = self.position_found_view() {
                    body = body.push(found);
                }
            }
        }
        if self.choice == Choice::Live {
            body = body.push(self.duration_view(sending));
        }

        let description_label = t!("w11-location-description");
        let mut description = text_field(
            Some(description_label.as_str()),
            &self.description,
            "",
            Message::DescriptionChanged,
        );
        description = if sending {
            description.disabled()
        } else {
            description.on_submit(Message::Send)
        };
        body = body.push(Element::from(description));

        if self.phase == Phase::Failed {
            let failed = if self.choice == Choice::Live {
                t!("w10-location-live-error")
            } else {
                t!("w11-location-share-failed")
            };
            body = body.push(error_text(failed));
        }

        let share_label = match self.choice {
            Choice::Live => t!("w10-location-live-share", duration = self.duration.label()),
            Choice::Pin | Choice::Own => t!("w11-location-share"),
        };
        let actions = row![
            Space::new().width(Length::Fill),
            button::secondary(
                &t!("w11-location-cancel"),
                self.can_cancel().then_some(Message::Cancel),
            ),
            button::primary(&share_label, self.can_share().then_some(Message::Send),),
        ]
        .spacing(tokens.space.x2);

        let body = body.push(actions);
        match self.position_status_view() {
            Some(status) => body.push(status).into(),
            None => body.into(),
        }
    }

    /// The ways to share, as buttons: the selected one is primary. Live is left out in a thread.
    /// The ways sit side by side when their labels fit the dialog, and stack otherwise, so none
    /// is clipped at a narrow width.
    fn choices_view(&self, sending: bool) -> Element<'_, Message> {
        responsive(move |size| self.choice_options(sending, size.width)).into()
    }

    /// The ways to share at `width`: side by side when they fit, else one per line.
    fn choice_options(&self, sending: bool, width: f32) -> Element<'_, Message> {
        let tokens = theme::active();
        let mut ways = vec![
            (Choice::Pin, t!("w10-location-type-pin")),
            (Choice::Own, t!("w10-location-type-own")),
        ];
        if self.offers_live() {
            ways.push((Choice::Live, t!("w10-location-type-live")));
        }
        let labels: Vec<&str> = ways.iter().map(|(_, label)| label.as_str()).collect();
        let side_by_side = choices_fit_row(&labels, width, &tokens);
        let options: Vec<Element<'_, Message>> = ways
            .iter()
            .map(|(way, label)| {
                option_button(
                    label,
                    self.choice == *way,
                    (!sending).then_some(Message::ChoiceSelected(*way)),
                    !side_by_side,
                )
            })
            .collect();
        if side_by_side {
            row(options).spacing(tokens.space.x2).into()
        } else {
            column(options)
                .spacing(tokens.space.x2)
                .width(Length::Fill)
                .into()
        }
    }

    /// The place field of the pin way.
    fn place_view(&self, sending: bool) -> Element<'_, Message> {
        let place_label = t!("w11-location-place");
        let place_help = t!("w11-location-place-help");
        let mut place = text_field(
            Some(place_label.as_str()),
            &self.place,
            "",
            Message::PlaceChanged,
        )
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
        // With a tile server the map is drawn above the field; without one the place is typed: say so
        // instead of showing nothing.
        let Some(map) = self.picker.view(parse_place(&self.place)) else {
            let no_map =
                text(t!("w11-location-no-map")).color(theme::active().colors.text_secondary);
            return column![Element::from(place), Element::from(no_map)]
                .spacing(theme::active().space.x2)
                .into();
        };
        column![map.map(Message::Map), Element::from(place)]
            .spacing(theme::active().space.x2)
            .into()
    }

    /// The device position of the own and live ways, once found: the coordinates and accuracy.
    fn position_found_view(&self) -> Option<Element<'_, Message>> {
        let PositionState::Found(position) = self.position else {
            return None;
        };
        let tokens = theme::active();
        let colors = &tokens.colors;
        let coordinates = t!(
            "w10-location-coordinates",
            latitude = format!("{:.5}", position.latitude),
            longitude = format!("{:.5}", position.longitude),
        );
        let mut lines = column![text(coordinates)].spacing(tokens.space.x2);
        if let Some(metres) = position.accuracy_m {
            let accuracy = t!("w10-location-accuracy", metres = format!("{metres:.0}"));
            lines = lines.push(text(accuracy).color(colors.text_secondary));
        }
        Some(lines.into())
    }

    /// Why the own or live share cannot start while no position is found, under the buttons: the
    /// message, and a retry button when the host gave a retryable error. `None` for the pin way and
    /// once a position is found.
    fn position_status_view(&self) -> Option<Element<'_, Message>> {
        if self.choice == Choice::Pin {
            return None;
        }
        let message = position_status_text(self.position)?;
        let tokens = theme::active();
        match self.position {
            PositionState::Failed(error) => {
                let mut lines = column![error_text(message)].spacing(tokens.space.x2);
                if offers_retry(error) {
                    lines = lines.push(button::secondary(
                        &t!("w10-location-find"),
                        Some(Message::FindMyLocation),
                    ));
                }
                Some(lines.into())
            }
            PositionState::Idle | PositionState::Locating | PositionState::Found(_) => {
                Some(text(message).color(tokens.colors.text_secondary).into())
            }
        }
    }

    /// The duration of the live share: one button per duration, and the privacy note.
    fn duration_view(&self, sending: bool) -> Element<'_, Message> {
        let tokens = theme::active();
        let colors = &tokens.colors;
        let mut options = row![].spacing(tokens.space.x2);
        for duration in LiveDuration::ALL {
            let label = duration.label();
            options = options.push(option_button(
                &label,
                self.duration == duration,
                (!sending).then_some(Message::DurationSelected(duration)),
                false,
            ));
        }
        let note = text(t!("w10-location-live-note")).color(colors.text_secondary);
        column![Element::from(options), Element::from(note)]
            .spacing(tokens.space.x2)
            .into()
    }

    /// Queues the location, when the form may be sent (see [`State::can_share`]). A place that
    /// cannot be read is refused, and the form asks for another one. The own and live ways send
    /// the device position, once it is found. A live share is awaited until the core confirms it.
    fn send(&mut self) {
        if !self.can_share() {
            return;
        }
        let Some(room) = self.room.clone() else {
            return;
        };
        let description = Some(self.description.trim())
            .filter(|text| !text.is_empty())
            .map(str::to_owned);
        let request = RequestId::next();
        let command = match self.choice {
            Choice::Pin => {
                let Some(place) = parse_place(&self.place) else {
                    self.invalid = true;
                    return;
                };
                TimelineCmd::SendLocation {
                    request,
                    room,
                    thread: self.thread.clone(),
                    latitude: place.latitude,
                    longitude: place.longitude,
                    description,
                }
            }
            Choice::Own => {
                let PositionState::Found(position) = self.position else {
                    return;
                };
                TimelineCmd::SendLocation {
                    request,
                    room,
                    thread: self.thread.clone(),
                    latitude: position.latitude,
                    longitude: position.longitude,
                    description,
                }
            }
            Choice::Live => {
                let PositionState::Found(position) = self.position else {
                    return;
                };
                if !self.offers_live() {
                    return;
                }
                let duration_ms = self.duration.millis();
                self.awaiting_live = Some(LiveStart {
                    request,
                    room: room.clone(),
                    duration_ms,
                    first: position,
                });
                TimelineCmd::StartLiveLocation {
                    request,
                    room,
                    duration_ms,
                    description,
                }
            }
        };
        self.outbox.push(Command::Timeline(command));
        self.phase = Phase::Sending(request);
        self.invalid = false;
    }

    /// Clears the form for the next opening. Queued commands, and a live share awaited or
    /// confirmed, are kept for the app. A position answer still due is no longer awaited.
    fn reset(&mut self) {
        self.leave_locating();
        self.room = None;
        self.thread = None;
        self.place.clear();
        self.description.clear();
        self.invalid = false;
        self.phase = Phase::Editing;
        self.choice = Choice::Pin;
        self.duration = LiveDuration::default();
        self.position = PositionState::Idle;
    }
}

/// A button of the ways or durations: primary when `selected`. `None` disables it.
fn option_button<'a, M: Clone + 'a>(
    label: &str,
    selected: bool,
    on_press: Option<M>,
    full_width: bool,
) -> Element<'a, M> {
    let kind = if selected {
        button::Kind::Primary
    } else {
        button::Kind::Secondary
    };
    if full_width {
        button::wide(kind, label, on_press, button::Size::Medium).into()
    } else {
        button::sized(kind, label, on_press, button::Size::Medium).into()
    }
}

/// Whether the ways with `labels` fit side by side in `width` px: each label at about
/// [`GLYPH_EM`] em per glyph, with its side padding, and the gaps between the buttons.
fn choices_fit_row(labels: &[&str], width: f32, tokens: &Tokens) -> bool {
    let glyph = tokens.font.size_body_md * GLYPH_EM;
    let side = 2.0 * tokens.space.x4;
    let gaps = tokens.space.x2 * labels.len().saturating_sub(1) as f32;
    let needed: f32 = labels
        .iter()
        .map(|label| label.chars().count() as f32 * glyph + side)
        .sum();
    needed + gaps <= width
}

/// Whether the device position can be asked again after `error`: not when this build cannot read
/// the position at all.
fn offers_retry(error: PositionError) -> bool {
    error != PositionError::Unsupported
}

/// The line that says why no position is found yet, `None` once one is found.
fn position_status_text(position: PositionState) -> Option<String> {
    match position {
        PositionState::Found(_) => None,
        PositionState::Idle | PositionState::Locating => Some(t!("w10-location-locating")),
        PositionState::Failed(error) => Some(position_error_text(error)),
    }
}

/// The message for a position the host did not give.
fn position_error_text(error: PositionError) -> String {
    match error {
        PositionError::Unsupported => t!("w10-location-not-available"),
        PositionError::Denied => t!("w10-location-denied", brand = brand::APP_NAME),
        PositionError::Timeout => t!("w10-location-timeout"),
        PositionError::Unavailable => t!("w10-location-failed"),
    }
}

#[cfg(test)]
mod tests {
    use lattice_core::api::timeline::LiveLocationError;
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

    /// The position the host gives in the tests.
    fn here() -> GeoPosition {
        GeoPosition {
            latitude: 48.8566,
            longitude: 2.3522,
            accuracy_m: Some(12.0),
        }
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

    /// The live share command of the outbox: its request and duration.
    fn live_of(state: &mut State) -> (RequestId, u64) {
        let commands = state.take_outbox();
        match &commands[..] {
            [
                Command::Timeline(TimelineCmd::StartLiveLocation {
                    request,
                    duration_ms,
                    ..
                }),
            ] => (*request, *duration_ms),
            other => panic!("unexpected commands {other:?}"),
        }
    }

    fn fill(state: &mut State, place: &str, description: &str) {
        state.update(Message::PlaceChanged(place.to_owned()));
        state.update(Message::DescriptionChanged(description.to_owned()));
    }

    /// Chooses the own way, then answers the position ask with `answer`.
    fn locate(state: &mut State, answer: Result<GeoPosition, PositionError>) {
        state.update(Message::ChoiceSelected(Choice::Own));
        let ask = state.take_position_request().expect("a position is asked");
        state.on_position(ask, answer);
    }

    /// Chooses the live way, then answers the position ask with `answer`.
    fn locate_live(state: &mut State, answer: Result<GeoPosition, PositionError>) {
        state.update(Message::ChoiceSelected(Choice::Live));
        let ask = state.take_position_request().expect("a position is asked");
        state.on_position(ask, answer);
    }

    /// The core confirms (or refuses) the live share `request`.
    fn live_answer(state: &mut State, request: RequestId, result: Result<(), LiveLocationError>) {
        state.on_event(&Event::Timeline(TimelineEvt::LiveLocationAnswer {
            request,
            result,
        }));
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

    fn with_map() -> State {
        let mut state = State::default();
        state.set_map_tiles(Some(MapTiles {
            url_template: "https://tiles.example.org/{z}/{x}/{y}.png".to_owned(),
            attribution: "© Example".to_owned(),
        }));
        state.open(room(), None);
        state
    }

    /// The tile fetches in `commands`.
    fn tile_fetches(commands: &[Command]) -> usize {
        commands
            .iter()
            .filter(|command| matches!(command, Command::Media(_)))
            .count()
    }

    /// A click on the map at `point`.
    fn click_map(state: &mut State, point: iced::Point) {
        use location_picker::Msg;
        state.update(Message::Map(Msg::Moved(point)));
        state.update(Message::Map(Msg::Pressed));
        state.update(Message::Map(Msg::Released));
    }

    #[test]
    fn map_dialog_asks_its_tiles_on_open() {
        let mut state = with_map();
        assert!(tile_fetches(&state.take_outbox()) > 0);
    }

    #[test]
    fn no_map_without_a_tile_server_and_no_tile_request() {
        let mut state = open();
        assert!(state.take_outbox().is_empty());
        state.update(Message::Map(location_picker::Msg::Zoom(1)));
        state.update(Message::PlaceChanged("48.8566, 2.3522".to_owned()));
        assert!(state.take_outbox().is_empty());
        assert!(state.picker.view(None).is_none());
    }

    #[test]
    fn click_on_the_map_fills_the_place_and_sends_it_at_full_precision() {
        let mut state = with_map();
        state.take_outbox();
        click_map(&mut state, iced::Point::new(100.3, 77.7));
        let (latitude, longitude) = {
            let place = parse_place(&state.place).expect("the click is a place");
            (place.latitude, place.longitude)
        };
        assert!(state.place.split(',').all(|part| part.trim().len() > 8));
        state.update(Message::Send);
        let commands = state.take_outbox();
        let sent = commands
            .iter()
            .find_map(|command| match command {
                Command::Timeline(TimelineCmd::SendLocation {
                    latitude,
                    longitude,
                    ..
                }) => Some((*latitude, *longitude)),
                _ => None,
            })
            .expect("a location is sent");
        assert_eq!(sent, (latitude, longitude), "the click is not rounded");
    }

    #[test]
    fn second_click_moves_the_pin() {
        let mut state = with_map();
        click_map(&mut state, iced::Point::new(50.0, 50.0));
        let first = state.place.clone();
        click_map(&mut state, iced::Point::new(200.0, 150.0));
        assert_ne!(state.place, first);
    }

    #[test]
    fn dragging_the_map_does_not_drop_the_pin() {
        use location_picker::Msg;
        let mut state = with_map();
        state.update(Message::Map(Msg::Moved(iced::Point::new(100.0, 100.0))));
        state.update(Message::Map(Msg::Pressed));
        state.update(Message::Map(Msg::Moved(iced::Point::new(160.0, 130.0))));
        state.update(Message::Map(Msg::Released));
        assert!(state.place.is_empty());
    }

    #[test]
    fn typed_place_moves_the_map_and_asks_the_tiles_there() {
        let mut state = with_map();
        state.take_outbox();
        state.update(Message::PlaceChanged("48.8566, 2.3522".to_owned()));
        assert!(tile_fetches(&state.take_outbox()) > 0);
    }

    #[test]
    fn click_is_ignored_while_the_send_is_awaited() {
        let mut state = with_map();
        state.update(Message::PlaceChanged("1, 2".to_owned()));
        state.update(Message::Send);
        click_map(&mut state, iced::Point::new(10.0, 10.0));
        assert_eq!(state.place, "1, 2");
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

    #[test]
    fn own_location_requests_position_once() {
        let mut state = open();
        state.update(Message::ChoiceSelected(Choice::Own));
        let ask = state.take_position_request().expect("a position is asked");
        assert_eq!(state.position, PositionState::Locating);

        state.update(Message::ChoiceSelected(Choice::Own));
        assert_eq!(
            state.take_position_request(),
            None,
            "already waiting for the host"
        );

        state.on_position(ask, Ok(here()));
        assert_eq!(state.position, PositionState::Found(here()));
        state.update(Message::ChoiceSelected(Choice::Own));
        assert_eq!(
            state.take_position_request(),
            None,
            "a found position is kept"
        );
    }

    #[test]
    fn stale_position_ignored_after_switch_to_pin() {
        let mut state = open();
        state.update(Message::ChoiceSelected(Choice::Own));
        let first = state.take_position_request().expect("asked");
        state.update(Message::ChoiceSelected(Choice::Pin));

        state.on_position(first, Ok(here()));
        assert_eq!(state.position, PositionState::Idle);

        // Back to the own way: a new ask, and only its answer is applied.
        state.update(Message::ChoiceSelected(Choice::Own));
        let second = state.take_position_request().expect("asked again");
        let other = GeoPosition {
            latitude: 1.0,
            longitude: 2.0,
            accuracy_m: None,
        };
        state.on_position(first, Ok(here()));
        assert_eq!(state.position, PositionState::Locating);
        state.on_position(second, Ok(other));
        assert_eq!(state.position, PositionState::Found(other));
    }

    #[test]
    fn out_of_order_answers_apply_latest_only() {
        let mut state = open();
        state.update(Message::ChoiceSelected(Choice::Own));
        let first = state.take_position_request().expect("asked");
        state.update(Message::ChoiceSelected(Choice::Pin));
        state.update(Message::ChoiceSelected(Choice::Own));
        let second = state.take_position_request().expect("asked again");

        state.on_position(second, Ok(here()));
        assert_eq!(state.position, PositionState::Found(here()));

        let older = GeoPosition {
            latitude: 1.0,
            longitude: 2.0,
            accuracy_m: None,
        };
        state.on_position(first, Ok(older));
        assert_eq!(
            state.position,
            PositionState::Found(here()),
            "the older answer does not replace the latest"
        );
    }

    #[test]
    fn reopen_then_new_answer_applies() {
        let mut state = open();
        state.update(Message::ChoiceSelected(Choice::Own));
        let before_close = state.take_position_request().expect("asked");
        state.close();
        state.open(room(), None);
        state.update(Message::ChoiceSelected(Choice::Own));
        let after_reopen = state.take_position_request().expect("asked again");

        let other = GeoPosition {
            latitude: 1.0,
            longitude: 2.0,
            accuracy_m: None,
        };
        state.on_position(before_close, Ok(other));
        assert_eq!(state.position, PositionState::Locating);
        state.on_position(after_reopen, Ok(here()));
        assert_eq!(state.position, PositionState::Found(here()));
    }

    #[test]
    fn denied_position_shows_message() {
        let mut state = open();
        locate(&mut state, Err(PositionError::Denied));
        assert_eq!(state.position, PositionState::Failed(PositionError::Denied));
        // The view shows the message of the error, and offers a retry for it.
        let message = position_error_text(PositionError::Denied);
        assert!(
            message.contains("was denied permission to fetch your location"),
            "{message}"
        );
        assert!(offers_retry(PositionError::Denied));
        assert!(!offers_retry(PositionError::Unsupported));
    }

    #[test]
    fn no_position_says_why_and_offers_no_retry() {
        let mut state = open();
        locate(&mut state, Err(PositionError::Unsupported));
        assert!(!state.can_share());
        assert_eq!(
            position_status_text(state.position),
            Some(t!("w10-location-not-available"))
        );
        state.update(Message::FindMyLocation);
        assert!(state.take_position_request().is_none(), "no retry asked");
    }

    #[test]
    fn unavailable_position_says_why_and_retries() {
        let mut state = open();
        locate_live(&mut state, Err(PositionError::Unavailable));
        assert!(!state.can_share());
        assert_eq!(
            position_status_text(state.position),
            Some(t!("w10-location-failed"))
        );
        assert!(offers_retry(PositionError::Unavailable));
        state.update(Message::FindMyLocation);
        assert_eq!(state.position, PositionState::Locating);
        assert_eq!(
            position_status_text(state.position),
            Some(t!("w10-location-locating"))
        );
    }

    #[test]
    fn status_clears_once_position_is_found() {
        let mut state = open();
        locate(&mut state, Err(PositionError::Timeout));
        assert!(position_status_text(state.position).is_some());
        state.update(Message::FindMyLocation);
        let ask = state.take_position_request().expect("a position is asked");
        state.on_position(ask, Ok(here()));
        assert!(state.can_share());
        assert_eq!(position_status_text(state.position), None);
    }

    #[test]
    fn own_share_sends_location() {
        let mut state = open();
        state.update(Message::ChoiceSelected(Choice::Own));
        state.update(Message::Send);
        assert!(
            state.take_outbox().is_empty(),
            "nothing is sent before a position"
        );

        let ask = state.take_position_request().expect("asked");
        state.on_position(ask, Ok(here()));
        state.update(Message::DescriptionChanged("Here".to_owned()));
        state.update(Message::Send);
        let (_, latitude, longitude, description) = send_of(&mut state);
        assert_eq!((latitude, longitude), (48.8566, 2.3522));
        assert_eq!(description, Some("Here".to_owned()));
    }

    #[test]
    fn share_disabled_while_locating_own() {
        let mut state = open();
        state.update(Message::ChoiceSelected(Choice::Own));
        assert!(!state.can_share(), "no share while the position is awaited");
        state.update(Message::Send);
        assert!(state.take_outbox().is_empty());

        let ask = state.take_position_request().expect("asked");
        state.on_position(ask, Ok(here()));
        assert!(state.can_share());
    }

    #[test]
    fn share_disabled_while_locating_live() {
        let mut state = open();
        state.update(Message::ChoiceSelected(Choice::Live));
        assert!(!state.can_share(), "no share while the position is awaited");
        state.update(Message::Send);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn live_share_starts_with_duration() {
        assert_eq!(LiveDuration::default().millis(), 15 * 60_000);

        let mut state = open();
        locate_live(&mut state, Ok(here()));
        state.update(Message::DurationSelected(LiveDuration::Hour1));
        state.update(Message::Send);
        let (request, duration_ms) = live_of(&mut state);
        assert_eq!(duration_ms, 60 * 60_000);
        assert_eq!(
            state.take_live_start(),
            None,
            "not before the core confirms"
        );

        live_answer(&mut state, request, Ok(()));
        let start = state
            .take_live_start()
            .expect("the live share is confirmed");
        assert_eq!(start.request, request);
        assert_eq!(start.duration_ms, 60 * 60_000);
        assert_eq!(start.first, here());
        assert_eq!(state.take_live_start(), None, "taken once");
    }

    #[test]
    fn live_choice_hidden_in_thread() {
        let mut state = State::default();
        state.open(room(), Some(EventId::from("$root")));
        assert!(!state.offers_live());
        state.update(Message::ChoiceSelected(Choice::Live));
        assert_eq!(state.choice, Choice::Pin);
        assert_eq!(state.take_position_request(), None);
    }

    #[test]
    fn live_error_keeps_dialog_open() {
        let mut state = open();
        locate_live(&mut state, Ok(here()));
        state.update(Message::Send);
        let (request, _) = live_of(&mut state);
        live_answer(
            &mut state,
            request,
            Err(LiveLocationError::Failed("network".to_owned())),
        );
        assert!(!state.is_done());
        assert_eq!(state.phase, Phase::Failed);
    }

    #[test]
    fn live_ok_closes() {
        let mut state = open();
        locate_live(&mut state, Ok(here()));
        state.update(Message::Send);
        let (request, _) = live_of(&mut state);
        live_answer(&mut state, request, Ok(()));
        assert!(state.is_done());
    }

    #[test]
    fn err_answer_starts_no_beacon() {
        let mut state = open();
        locate_live(&mut state, Ok(here()));
        state.update(Message::Send);
        let (request, _) = live_of(&mut state);
        live_answer(&mut state, request, Err(LiveLocationError::NotLive));
        assert_eq!(state.take_live_start(), None);
        assert!(state.awaiting_live.is_none());
    }

    #[test]
    fn ok_answer_yields_one_start() {
        let mut state = open();
        locate_live(&mut state, Ok(here()));
        state.update(Message::Send);
        let (request, _) = live_of(&mut state);
        live_answer(&mut state, request, Ok(()));
        assert!(state.take_live_start().is_some());
        assert!(state.take_live_start().is_none());
    }

    #[test]
    fn double_share_sends_once() {
        let mut state = open();
        locate_live(&mut state, Ok(here()));
        state.update(Message::Send);
        assert_eq!(state.take_outbox().len(), 1);

        // The second press sends nothing while the first share is awaited.
        state.update(Message::Send);
        assert!(state.take_outbox().is_empty());
        // Reopening the dialog does not lift the lock: the share is still awaited.
        state.close();
        state.open(room(), None);
        state.update(Message::Send);
        assert!(state.take_outbox().is_empty());
        assert!(!state.can_share());
    }

    #[test]
    fn live_share_survives_close() {
        let mut state = open();
        locate_live(&mut state, Ok(here()));
        state.update(Message::Send);
        let (request, _) = live_of(&mut state);
        state.close();
        live_answer(&mut state, request, Ok(()));
        assert!(
            state.take_live_start().is_some(),
            "the confirmed share is kept"
        );
    }

    #[test]
    fn cancel_disabled_while_sending() {
        let mut state = open();
        fill(&mut state, "1, 2", "");
        assert!(state.can_cancel());
        state.update(Message::Send);
        assert!(!state.can_cancel(), "a send is awaited");
        let (request, _, _, _) = send_of(&mut state);
        state.on_event(&Event::Error {
            area: Area::Timeline,
            request: Some(request),
            kind: ErrorKind::Network,
        });
        assert!(state.can_cancel(), "the outcome is known");
    }

    #[test]
    fn cancel_disabled_while_live_share_awaited() {
        let mut state = open();
        locate_live(&mut state, Ok(here()));
        state.update(Message::Send);
        assert!(!state.can_cancel(), "the live share is awaited");
        let (request, _) = live_of(&mut state);
        live_answer(&mut state, request, Ok(()));
        assert!(state.is_done());
    }

    #[test]
    fn duration_change_ignored_while_sending() {
        let mut state = open();
        locate_live(&mut state, Ok(here()));
        state.update(Message::Send);
        let _ = live_of(&mut state);
        state.update(Message::DurationSelected(LiveDuration::Hours8));
        assert_eq!(state.duration, LiveDuration::Minutes15);
    }

    #[test]
    fn closing_while_waiting_drops_the_answer() {
        let mut state = open();
        state.update(Message::ChoiceSelected(Choice::Own));
        let ask = state.take_position_request().expect("asked");
        state.close();
        state.open(room(), None);
        state.on_position(ask, Ok(here()));
        assert_eq!(state.position, PositionState::Idle);
    }

    #[test]
    fn position_debug_does_not_show_coordinates() {
        let found = format!("{:?}", PositionState::Found(here()));
        assert!(!found.contains("48.8566"), "{found}");
        let start = format!(
            "{:?}",
            LiveStart {
                request: RequestId::next(),
                room: room(),
                duration_ms: 1,
                first: here(),
            }
        );
        assert!(!start.contains("48.8566"), "{start}");
    }

    #[test]
    fn the_three_ways_stack_when_they_do_not_fit_a_narrow_dialog() {
        let tokens = theme::active();
        let labels = ["Drop a Pin", "My current location", "My live location"];
        // A narrow dialog (a 700 px window) leaves too little for three ways in a row.
        assert!(!choices_fit_row(&labels, 400.0, &tokens));
        assert!(choices_fit_row(&labels, 900.0, &tokens));
    }
}
