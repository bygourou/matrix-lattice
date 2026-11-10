//! Native mods (features tab, mod UIs) (W10).
//!
//! The screen never talks to the core. `update` and the events queue [`Command`]s, the app
//! sends what [`State::take_outbox`] returns, and the core's answers come back to
//! [`State::on_event`].

pub mod settings;

use std::collections::BTreeSet;

use iced::{Element, Task};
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
}

/// Screen messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// The user chose a settings page.
    SelectPage(SettingsPage),
    /// The user switched a feature on or off.
    Toggle(FeatureId, bool),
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
        self.outbox.push(Command::Extras(ExtrasCmd::GetFeatures {
            request: RequestId::next(),
        }));
    }

    /// Whether `feature` is on. False while the features are not loaded.
    pub fn is_enabled(&self, feature: FeatureId) -> bool {
        self.features
            .as_ref()
            .is_some_and(|enabled| enabled.contains(&feature))
    }

    /// Reads every core event; the mods keep what they need (features, room names, …).
    pub fn on_event(&mut self, event: &Event) {
        match event {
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
        }
        Task::none()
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
            [Command::Extras(ExtrasCmd::GetFeatures { .. })] => {}
            other => panic!("expected one GetFeatures, got {other:?}"),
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
}
