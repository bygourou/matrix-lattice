//! Native mods (features tab, mod UIs) (W10).
//!
//! The screen never talks to the core. `update` and the events queue [`Command`]s, the app
//! sends what [`State::take_outbox`] returns, and the core's answers come back to
//! [`State::on_event`].

pub mod hidden_rooms;
pub mod settings;

use std::collections::BTreeSet;

use iced::{Element, Task};
use lattice_core::api::extras::HiddenRoom;
use lattice_core::api::{
    Area, Command, Event, EventId, ExtrasCmd, ExtrasEvt, FeatureId, RequestId, RoomId,
};

/// Screen state.
#[derive(Debug, Default)]
pub struct State {
    /// The enabled features, `None` until the core has answered the first read.
    features: Option<BTreeSet<FeatureId>>,
    /// The request awaited: the last `SetFeature`, whose failure is shown and reverted, or
    /// the refetch reverting it.
    pending: Option<RequestId>,
    /// Whether `pending` is the refetch queued after a failed change.
    reverting: bool,
    /// Whether the last change failed.
    error: bool,
    /// The hidden rooms, as the core last answered (or as changed since, by an unhide).
    hidden_rooms: Vec<HiddenRoom>,
    /// Whether the last hide, unhide or read of the hidden rooms failed.
    hidden_error: bool,
    /// The hide, unhide and read requests awaiting an answer.
    hidden_pending: Vec<RequestId>,
    /// Whether the core has sent the hidden rooms since the session started.
    hidden_loaded: bool,
    /// The read queued after a failed hide or unhide, to show the stored list again.
    hidden_refetch: Option<RequestId>,
    /// The settings page shown.
    page: SettingsPage,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
    /// Requests of the app waiting for it to act on them.
    intents: Vec<Intent>,
}

/// Temporary value-namespace alias so `extras::State` still builds in other workstreams'
/// tests (W9 removes the call sites).
#[allow(non_upper_case_globals)]
pub const State: State = State {
    features: None,
    pending: None,
    error: false,
    reverting: false,
    hidden_rooms: Vec::new(),
    hidden_error: false,
    hidden_pending: Vec::new(),
    hidden_loaded: false,
    hidden_refetch: None,
    page: SettingsPage::Features,
    outbox: Vec::new(),
    intents: Vec::new(),
};

/// The pages of the user settings' Extensions tab. Later mods add pages, shown only when
/// their feature is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SettingsPage {
    /// The list of native mods, with their toggles.
    #[default]
    Features,
    /// The rooms hidden by the user, with Unhide. Shown when the HideRoom feature is on.
    HiddenRooms,
}

/// Screen messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// The user chose a settings page.
    SelectPage(SettingsPage),
    /// The user switched a feature on or off.
    Toggle(FeatureId, bool),
    /// The user chose Hide room in a room menu.
    HideRoom(RoomId),
    /// The user chose Unhide on a hidden room.
    UnhideRoom(RoomId),
}

/// What the mods ask the app to do (drained by the app after each update).
#[derive(Debug, Clone, PartialEq)]
pub enum Intent {
    /// Opens a room (pinned room button).
    OpenRoom(RoomId),
    /// Opens a room scrolled to an event (saved message, subscription match).
    JumpToEvent {
        /// Room holding the event.
        room: RoomId,
        /// Event to show.
        event: EventId,
    },
}

impl State {
    /// Called when the shell is entered (after login): asks the core for the mods' state.
    pub fn init(&mut self) {
        // A new session: nothing of the previous account's state is kept.
        self.features = None;
        self.pending = None;
        self.reverting = false;
        self.error = false;
        self.hidden_rooms.clear();
        self.hidden_error = false;
        self.hidden_pending.clear();
        self.hidden_loaded = false;
        self.hidden_refetch = None;
        self.outbox.push(Command::Extras(ExtrasCmd::GetFeatures {
            request: RequestId::next(),
        }));
        self.queue_hidden(|request| ExtrasCmd::GetHiddenRooms { request });
    }

    /// Whether `feature` is on. False while the features are not loaded.
    pub fn is_enabled(&self, feature: FeatureId) -> bool {
        self.features
            .as_ref()
            .is_some_and(|enabled| enabled.contains(&feature))
    }

    /// Whether `room` is in the hidden rooms list.
    pub fn is_room_hidden(&self, room: &RoomId) -> bool {
        self.hidden_rooms.iter().any(|hidden| &hidden.room == room)
    }

    /// The settings pages shown: Features always, Hidden rooms while the HideRoom feature is on.
    pub fn settings_pages(&self) -> Vec<SettingsPage> {
        let mut pages = vec![SettingsPage::Features];
        if self.is_enabled(FeatureId::HideRoom) {
            pages.push(SettingsPage::HiddenRooms);
        }
        pages
    }

    /// Reads every core event; the mods keep what they need (features, room names, …).
    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::Extras(ExtrasEvt::HiddenRooms { request, rooms }) => {
                if let Some(request) = request {
                    self.hidden_pending.retain(|pending| pending != request);
                }
                // The error stays until the next hide or unhide: the refetch it queued and the
                // core's own pushes are answered at once.
                self.hidden_rooms = rooms.clone();
                self.hidden_loaded = true;
            }
            // An answer to an older toggle would undo a later one still in flight. The error
            // stays until the next toggle: the refetch it queued is answered at once.
            Event::Extras(ExtrasEvt::Features { request, enabled })
                if request.is_none() || self.pending.is_none() || *request == self.pending =>
            {
                if request.is_some() && *request == self.pending {
                    self.pending = None;
                    self.reverting = false;
                }
                self.features = Some(enabled.iter().copied().collect());
                self.leave_unavailable_page();
            }
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                ..
            } if self.hidden_pending.contains(request) => {
                self.hidden_pending.retain(|pending| pending != request);
                self.hidden_error = true;
                // Shows the stored list again (an unhide removed its row at once), once only.
                if self.hidden_refetch != Some(*request) {
                    let refetch = RequestId::next();
                    self.hidden_refetch = Some(refetch);
                    self.hidden_pending.push(refetch);
                    self.outbox.push(Command::Extras(ExtrasCmd::GetHiddenRooms {
                        request: refetch,
                    }));
                }
            }
            Event::Error {
                area: Area::Extras,
                request: Some(request),
                ..
            } if self.pending == Some(*request) => {
                self.error = true;
                if self.reverting {
                    // The refetch failed too: the switches can't be trusted, show them as
                    // loading until the core pushes the set again.
                    self.features = None;
                    self.pending = None;
                    self.reverting = false;
                    return;
                }
                // Reverts the optimistic change to the stored state.
                let refetch = RequestId::next();
                self.pending = Some(refetch);
                self.reverting = true;
                self.outbox
                    .push(Command::Extras(ExtrasCmd::GetFeatures { request: refetch }));
            }
            _ => {}
        }
    }

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Takes what the mods ask the app to do.
    pub fn take_intents(&mut self) -> Vec<Intent> {
        std::mem::take(&mut self.intents)
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::SelectPage(page) => self.page = page,
            Message::Toggle(feature, enabled) => self.toggle(feature, enabled),
            Message::HideRoom(room) => self.hide_room(room),
            Message::UnhideRoom(room) => self.unhide_room(room),
        }
        Task::none()
    }

    /// Queues the hide of `room`. The core resolves the name; the list is refreshed by its answer.
    fn hide_room(&mut self, room: RoomId) {
        self.hidden_error = false;
        self.queue_hidden(|request| ExtrasCmd::HideRoom {
            request,
            room,
            name: String::new(),
        });
    }

    /// Removes `room` from the list at once and queues the unhide.
    fn unhide_room(&mut self, room: RoomId) {
        self.hidden_rooms.retain(|hidden| hidden.room != room);
        self.hidden_error = false;
        self.queue_hidden(|request| ExtrasCmd::UnhideRoom { request, room });
    }

    /// Whether the hidden rooms list was received, so an empty list means none.
    pub fn hidden_loaded(&self) -> bool {
        self.hidden_loaded
    }

    /// Goes back to the Features page when the page shown is no longer offered.
    fn leave_unavailable_page(&mut self) {
        if !self.settings_pages().contains(&self.page) {
            self.page = SettingsPage::Features;
        }
    }

    /// Queues a hidden rooms command with a new request, and awaits its answer.
    fn queue_hidden(&mut self, command: impl FnOnce(RequestId) -> ExtrasCmd) {
        let request = RequestId::next();
        self.hidden_pending.push(request);
        self.outbox.push(Command::Extras(command(request)));
    }

    /// Applies a switch optimistically and queues the change for the core.
    fn toggle(&mut self, feature: FeatureId, enabled: bool) {
        // The switches are disabled until the set is loaded.
        let Some(set) = self.features.as_mut() else {
            return;
        };
        if enabled {
            set.insert(feature);
        } else {
            set.remove(&feature);
        }
        self.error = false;
        self.reverting = false;
        let request = RequestId::next();
        self.pending = Some(request);
        self.outbox.push(Command::Extras(ExtrasCmd::SetFeature {
            request,
            feature,
            enabled,
        }));
        self.leave_unavailable_page();
    }

    /// Renders the screen.
    pub fn view(&self) -> Element<'_, Message> {
        settings::view(self)
    }
}

#[cfg(test)]
mod tests {
    use lattice_core::api::FeatureId;

    use super::*;

    /// A state whose features were read, all off.
    fn loaded() -> State {
        let mut state = State::default();
        state.on_event(&features(&[]));
        state
    }

    fn features(enabled: &[FeatureId]) -> Event {
        Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled: enabled.to_vec(),
        })
    }

    /// The request of the single queued command, which must be a SetFeature.
    fn only_set(state: &mut State) -> (RequestId, FeatureId, bool) {
        match state.take_outbox().as_slice() {
            [
                Command::Extras(ExtrasCmd::SetFeature {
                    request,
                    feature,
                    enabled,
                }),
            ] => (*request, *feature, *enabled),
            other => panic!("expected one SetFeature, got {other:?}"),
        }
    }

    #[test]
    fn init_queues_get_features() {
        let mut state = State::default();
        state.init();
        match state.take_outbox().as_slice() {
            [
                Command::Extras(ExtrasCmd::GetFeatures { .. }),
                Command::Extras(ExtrasCmd::GetHiddenRooms { .. }),
            ] => {}
            other => panic!("expected GetFeatures then GetHiddenRooms, got {other:?}"),
        }
    }

    #[test]
    fn toggle_updates_set_and_queues_set_feature() {
        let mut state = loaded();
        let _ = state.update(Message::Toggle(FeatureId::PinRooms, true));
        assert!(state.is_enabled(FeatureId::PinRooms));
        let (_, feature, enabled) = only_set(&mut state);
        assert_eq!((feature, enabled), (FeatureId::PinRooms, true));

        let _ = state.update(Message::Toggle(FeatureId::PinRooms, false));
        assert!(!state.is_enabled(FeatureId::PinRooms));
        let (_, feature, enabled) = only_set(&mut state);
        assert_eq!((feature, enabled), (FeatureId::PinRooms, false));
    }

    #[test]
    fn features_event_replaces_set() {
        let mut state = loaded();
        let _ = state.update(Message::Toggle(FeatureId::HideRoom, true));
        state.on_event(&features(&[FeatureId::Themes]));
        assert!(state.is_enabled(FeatureId::Themes));
        assert!(!state.is_enabled(FeatureId::HideRoom));
    }

    #[test]
    fn error_for_pending_request_sets_error_and_refetches() {
        let mut state = loaded();
        let _ = state.update(Message::Toggle(FeatureId::HideRoom, true));
        let (request, _, _) = only_set(&mut state);
        state.on_event(&Event::Error {
            area: Area::Extras,
            request: Some(request),
            kind: lattice_core::api::ErrorKind::Network,
        });
        assert!(state.error);
        let refetch = match state.take_outbox().as_slice() {
            [Command::Extras(ExtrasCmd::GetFeatures { request })] => *request,
            other => panic!("expected one GetFeatures, got {other:?}"),
        };
        // The refetch answer reverts the switch and keeps the error shown.
        state.on_event(&Event::Extras(ExtrasEvt::Features {
            request: Some(refetch),
            enabled: Vec::new(),
        }));
        assert!(!state.is_enabled(FeatureId::HideRoom));
        assert!(state.error);
    }

    #[test]
    fn toggle_before_load_queues_nothing() {
        let mut state = State::default();
        let _ = state.update(Message::Toggle(FeatureId::HideRoom, true));
        assert!(!state.is_enabled(FeatureId::HideRoom));
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn answer_releases_guard_for_later_reads() {
        let mut state = loaded();
        let _ = state.update(Message::Toggle(FeatureId::HideRoom, true));
        let (request, _, _) = only_set(&mut state);
        state.on_event(&Event::Extras(ExtrasEvt::Features {
            request: Some(request),
            enabled: vec![FeatureId::HideRoom],
        }));
        state.on_event(&Event::Extras(ExtrasEvt::Features {
            request: Some(RequestId(u64::MAX)),
            enabled: vec![FeatureId::Themes],
        }));
        assert!(state.is_enabled(FeatureId::Themes));
    }

    #[test]
    fn failed_refetch_shows_switches_as_loading() {
        let mut state = loaded();
        let _ = state.update(Message::Toggle(FeatureId::HideRoom, true));
        let (request, _, _) = only_set(&mut state);
        let error = |request| Event::Error {
            area: Area::Extras,
            request: Some(request),
            kind: lattice_core::api::ErrorKind::Network,
        };
        state.on_event(&error(request));
        let refetch = match state.take_outbox().as_slice() {
            [Command::Extras(ExtrasCmd::GetFeatures { request })] => *request,
            other => panic!("expected one GetFeatures, got {other:?}"),
        };
        state.on_event(&error(refetch));
        assert!(state.error);
        assert!(state.features.is_none());
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn answer_to_older_toggle_is_ignored() {
        let mut state = loaded();
        let _ = state.update(Message::Toggle(FeatureId::HideRoom, true));
        let (first, _, _) = only_set(&mut state);
        let _ = state.update(Message::Toggle(FeatureId::Themes, true));
        let _ = only_set(&mut state);
        state.on_event(&Event::Extras(ExtrasEvt::Features {
            request: Some(first),
            enabled: vec![FeatureId::HideRoom],
        }));
        assert!(state.is_enabled(FeatureId::Themes));
    }

    #[test]
    fn error_for_other_request_is_ignored() {
        let mut state = loaded();
        let _ = state.update(Message::Toggle(FeatureId::HideRoom, true));
        let _ = only_set(&mut state);
        state.on_event(&Event::Error {
            area: Area::Extras,
            request: Some(RequestId(u64::MAX)),
            kind: lattice_core::api::ErrorKind::Network,
        });
        assert!(!state.error);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn is_enabled_false_while_not_loaded() {
        let state = State::default();
        for feature in FeatureId::ALL {
            assert!(!state.is_enabled(feature));
        }
    }

    fn hidden(room: &str, name: &str) -> HiddenRoom {
        HiddenRoom {
            room: RoomId::from(room),
            name: name.to_owned(),
        }
    }

    /// The single queued extras command, a hidden rooms one.
    fn only_hidden(state: &mut State) -> ExtrasCmd {
        match state.take_outbox().as_slice() {
            [Command::Extras(command)] => command.clone(),
            other => panic!("expected one extras command, got {other:?}"),
        }
    }

    #[test]
    fn hide_room_queues_command_with_empty_name() {
        let mut state = loaded();
        let _ = state.update(Message::HideRoom(RoomId::from("!a:example.org")));
        match only_hidden(&mut state) {
            ExtrasCmd::HideRoom { room, name, .. } => {
                assert_eq!(room, RoomId::from("!a:example.org"));
                assert!(name.is_empty());
            }
            other => panic!("expected HideRoom, got {other:?}"),
        }
    }

    #[test]
    fn unhide_removes_optimistically_and_queues() {
        let mut state = loaded();
        state.on_event(&Event::Extras(ExtrasEvt::HiddenRooms {
            request: None,
            rooms: vec![hidden("!a:example.org", "A"), hidden("!b:example.org", "B")],
        }));
        let _ = state.update(Message::UnhideRoom(RoomId::from("!a:example.org")));
        assert!(!state.is_room_hidden(&RoomId::from("!a:example.org")));
        assert!(state.is_room_hidden(&RoomId::from("!b:example.org")));
        match only_hidden(&mut state) {
            ExtrasCmd::UnhideRoom { room, .. } => {
                assert_eq!(room, RoomId::from("!a:example.org"));
            }
            other => panic!("expected UnhideRoom, got {other:?}"),
        }
    }

    #[test]
    fn hidden_rooms_event_replaces_list() {
        let mut state = loaded();
        state.on_event(&Event::Extras(ExtrasEvt::HiddenRooms {
            request: None,
            rooms: vec![hidden("!a:example.org", "A")],
        }));
        state.on_event(&Event::Extras(ExtrasEvt::HiddenRooms {
            request: None,
            rooms: vec![hidden("!b:example.org", "B")],
        }));
        assert!(!state.is_room_hidden(&RoomId::from("!a:example.org")));
        assert!(state.is_room_hidden(&RoomId::from("!b:example.org")));
        assert_eq!(state.hidden_rooms, vec![hidden("!b:example.org", "B")]);
    }

    #[test]
    fn hidden_error_for_pending_request_sets_error() {
        let mut state = loaded();
        let _ = state.update(Message::HideRoom(RoomId::from("!a:example.org")));
        let request = match only_hidden(&mut state) {
            ExtrasCmd::HideRoom { request, .. } => request,
            other => panic!("expected HideRoom, got {other:?}"),
        };
        state.on_event(&Event::Error {
            area: Area::Extras,
            request: Some(request),
            kind: lattice_core::api::ErrorKind::Network,
        });
        assert!(state.hidden_error);
        // The stored list is read again, once; its answer keeps the error shown.
        let refetch = match only_hidden(&mut state) {
            ExtrasCmd::GetHiddenRooms { request } => request,
            other => panic!("expected GetHiddenRooms, got {other:?}"),
        };
        state.on_event(&Event::Extras(ExtrasEvt::HiddenRooms {
            request: Some(refetch),
            rooms: Vec::new(),
        }));
        assert!(state.hidden_error);
        assert!(state.hidden_loaded());
    }

    #[test]
    fn failed_refetch_of_hidden_rooms_is_not_retried() {
        let mut state = loaded();
        let _ = state.update(Message::UnhideRoom(RoomId::from("!a:example.org")));
        let error = |request| Event::Error {
            area: Area::Extras,
            request: Some(request),
            kind: lattice_core::api::ErrorKind::Network,
        };
        let ExtrasCmd::UnhideRoom { request, .. } = only_hidden(&mut state) else {
            panic!("expected UnhideRoom");
        };
        state.on_event(&error(request));
        let ExtrasCmd::GetHiddenRooms { request: refetch } = only_hidden(&mut state) else {
            panic!("expected GetHiddenRooms");
        };
        state.on_event(&error(refetch));
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn turning_hide_room_off_leaves_hidden_rooms_page() {
        let mut state = loaded();
        state.on_event(&features(&[FeatureId::HideRoom]));
        let _ = state.update(Message::SelectPage(SettingsPage::HiddenRooms));
        state.on_event(&features(&[]));
        assert_eq!(state.page, SettingsPage::Features);
    }

    #[test]
    fn init_queues_get_hidden_rooms() {
        let mut state = State::default();
        state.hidden_rooms.push(hidden("!a:example.org", "A"));
        state.init();
        let commands = state.take_outbox();
        assert!(
            commands.iter().any(|command| matches!(
                command,
                Command::Extras(ExtrasCmd::GetHiddenRooms { .. })
            )),
            "{commands:?}"
        );
        assert!(state.hidden_rooms.is_empty());
    }

    #[test]
    fn hidden_rooms_page_only_when_feature_on() {
        let mut state = loaded();
        assert_eq!(state.settings_pages(), vec![SettingsPage::Features]);
        state.on_event(&features(&[FeatureId::HideRoom]));
        assert_eq!(
            state.settings_pages(),
            vec![SettingsPage::Features, SettingsPage::HiddenRooms]
        );
    }
}
