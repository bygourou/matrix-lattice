use super::*;

/// A state whose features were read, with the StatusControl feature on.
pub(super) fn status_loaded() -> State {
    let mut state = State::default();
    state.on_event(&features(&[FeatureId::StatusControl]));
    state.take_intents();
    state
}

/// The single queued extras command, a status mode one.
pub(super) fn only_status(state: &mut State) -> ExtrasCmd {
    match state.take_outbox().as_slice() {
        [Command::Extras(command)] => command.clone(),
        other => panic!("expected one extras command, got {other:?}"),
    }
}

#[test]
fn set_status_mode_pushes_presence_and_queues_command() {
    let mut state = status_loaded();
    let _ = state.update(Message::SetStatusMode(StatusMode::Away));
    assert_eq!(state.status_mode(), StatusMode::Away);
    match only_status(&mut state) {
        ExtrasCmd::SetStatusMode { mode, .. } => assert_eq!(mode, StatusMode::Away),
        other => panic!("expected SetStatusMode, got {other:?}"),
    }
    assert_eq!(
        state.take_intents(),
        vec![Intent::ApplyPresence(Some((
            PresenceState::Unavailable,
            None
        )))]
    );
}

#[test]
fn set_status_mode_ignored_while_feature_off() {
    let mut state = loaded();
    let _ = state.update(Message::SetStatusMode(StatusMode::Busy));
    assert_eq!(state.status_mode(), StatusMode::Automatic);
    assert!(state.take_outbox().is_empty());
    assert!(state.take_intents().is_empty());
}

#[test]
fn applied_presence_is_offline_while_ghost() {
    let mut state = status_loaded();
    let _ = state.update(Message::SetStatusMode(StatusMode::Busy));
    let _ = state.take_outbox();
    let _ = state.take_intents();
    state.on_event(&features(&[FeatureId::StatusControl, FeatureId::GhostMode]));
    assert_eq!(
        state.take_intents(),
        vec![Intent::ApplyPresence(Some((PresenceState::Offline, None)))]
    );
    assert_eq!(state.status_mode(), StatusMode::Busy);
}

#[test]
fn ghost_presence_is_offline_without_status_control() {
    let mut state = loaded();
    state.on_event(&features(&[FeatureId::GhostMode]));
    assert_eq!(
        state.applied_presence(),
        Some((PresenceState::Offline, None))
    );
    assert_eq!(state.status_mode(), StatusMode::Automatic);
}

#[test]
fn ghost_toggle_pushes_apply_presence_both_ways() {
    let mut state = loaded();
    let _ = state.update(Message::Toggle(FeatureId::GhostMode, true));
    let (_, feature, enabled) = only_set(&mut state);
    assert_eq!((feature, enabled), (FeatureId::GhostMode, true));
    assert_eq!(
        state.take_intents(),
        vec![Intent::ApplyPresence(Some((PresenceState::Offline, None)))]
    );
    let _ = state.update(Message::Toggle(FeatureId::GhostMode, false));
    let (_, feature, enabled) = only_set(&mut state);
    assert_eq!((feature, enabled), (FeatureId::GhostMode, false));
    assert_eq!(state.take_intents(), vec![Intent::ApplyPresence(None)]);
}

#[test]
fn ghost_stays_on_when_the_features_cannot_be_read() {
    let mut state = loaded();
    state.on_event(&features(&[FeatureId::GhostMode]));
    assert!(state.ghost_mode_on());
    // A change of another feature fails, and so does the refetch that reverts it.
    let _ = state.update(Message::Toggle(FeatureId::HideRoom, true));
    let (request, _, _) = only_set(&mut state);
    state.on_event(&Event::Error {
        area: Area::Extras,
        request: Some(request),
        kind: lattice_core::api::ErrorKind::Network,
    });
    let refetch = match state.take_outbox().as_slice() {
        [Command::Extras(ExtrasCmd::GetFeatures { request })] => *request,
        other => panic!("expected one GetFeatures, got {other:?}"),
    };
    state.on_event(&Event::Error {
        area: Area::Extras,
        request: Some(refetch),
        kind: lattice_core::api::ErrorKind::Network,
    });
    assert!(!state.features_loaded());
    assert!(state.ghost_mode_on(), "the last known value is kept");
}

#[test]
fn ghost_is_unknown_until_the_features_are_read() {
    let mut state = State::default();
    state.init();
    let read = state
        .take_outbox()
        .into_iter()
        .find_map(|command| match command {
            Command::Extras(ExtrasCmd::GetFeatures { request }) => Some(request),
            _ => None,
        })
        .expect("init reads the features");
    assert!(state.ghost_unknown());
    assert!(!state.ghost_mode_on());

    state.on_event(&Event::Extras(ExtrasEvt::Features {
        request: Some(read),
        enabled: vec![FeatureId::GhostMode],
    }));
    assert!(!state.ghost_unknown());
    assert!(state.ghost_mode_on());
}

#[test]
fn ghost_is_off_when_the_read_fails_for_good() {
    let mut state = State::default();
    state.init();
    let read = state
        .take_outbox()
        .into_iter()
        .find_map(|command| match command {
            Command::Extras(ExtrasCmd::GetFeatures { request }) => Some(request),
            _ => None,
        })
        .expect("init reads the features");
    state.on_event(&Event::Error {
        area: Area::Extras,
        request: Some(read),
        kind: lattice_core::api::ErrorKind::Network,
    });
    assert!(!state.ghost_unknown());
    assert!(!state.ghost_mode_on());
}

#[test]
fn login_push_applies_the_stored_mode() {
    let mut state = status_loaded();
    state.on_event(&Event::Extras(ExtrasEvt::StatusMode {
        request: None,
        mode: StatusMode::Online,
    }));
    assert_eq!(state.status_mode(), StatusMode::Online);
    assert_eq!(
        state.take_intents(),
        vec![Intent::ApplyPresence(Some((PresenceState::Online, None)))]
    );
}

#[test]
fn turning_status_control_off_gives_presence_back() {
    let mut state = status_loaded();
    let _ = state.update(Message::SetStatusMode(StatusMode::Offline));
    let _ = state.take_intents();
    state.on_event(&features(&[]));
    assert_eq!(state.take_intents(), vec![Intent::ApplyPresence(None)]);
}

#[test]
fn turning_status_control_on_applies_the_stored_mode() {
    let mut state = loaded();
    state.on_event(&Event::Extras(ExtrasEvt::StatusMode {
        request: None,
        mode: StatusMode::Away,
    }));
    assert!(state.take_intents().is_empty());
    state.on_event(&features(&[FeatureId::StatusControl]));
    assert_eq!(
        state.take_intents(),
        vec![Intent::ApplyPresence(Some((
            PresenceState::Unavailable,
            None
        )))]
    );
}

#[test]
fn answer_to_older_status_change_is_ignored() {
    let mut state = status_loaded();
    let _ = state.update(Message::SetStatusMode(StatusMode::Away));
    let first = match only_status(&mut state) {
        ExtrasCmd::SetStatusMode { request, .. } => request,
        other => panic!("expected SetStatusMode, got {other:?}"),
    };
    let _ = state.update(Message::SetStatusMode(StatusMode::Busy));
    let _ = only_status(&mut state);
    state.on_event(&Event::Extras(ExtrasEvt::StatusMode {
        request: Some(first),
        mode: StatusMode::Online,
    }));
    assert_eq!(state.status_mode(), StatusMode::Busy);
}

#[test]
fn failed_status_change_reverts_via_one_refetch() {
    let mut state = status_loaded();
    let _ = state.update(Message::SetStatusMode(StatusMode::Away));
    let request = match only_status(&mut state) {
        ExtrasCmd::SetStatusMode { request, .. } => request,
        other => panic!("expected SetStatusMode, got {other:?}"),
    };
    state.on_event(&Event::Error {
        area: Area::Extras,
        request: Some(request),
        kind: lattice_core::api::ErrorKind::Network,
    });
    assert!(state.status_failed());
    let refetch = match only_status(&mut state) {
        ExtrasCmd::GetStatusMode { request } => request,
        other => panic!("expected GetStatusMode, got {other:?}"),
    };
    state.on_event(&Event::Extras(ExtrasEvt::StatusMode {
        request: Some(refetch),
        mode: StatusMode::Automatic,
    }));
    assert_eq!(state.status_mode(), StatusMode::Automatic);
    assert!(state.status_failed());
}

/// A state whose features were read, with the BlurMedia feature on, and the first choices
/// read taken into account (the scope read as `scope`).
pub(super) fn blur_loaded(scope: &str) -> State {
    let mut state = State::default();
    state.on_event(&features(&[FeatureId::BlurMedia]));
    state.take_intents();
    state.on_event(&Event::Extras(ExtrasEvt::Choices {
        request: None,
        choices: vec![(ModChoice::BlurMediaScope, scope.to_owned())],
    }));
    state
}

/// The single queued extras command, a set choice one: its request and value.
pub(super) fn only_set_choice(state: &mut State) -> (RequestId, String) {
    match state.take_outbox().as_slice() {
        [
            Command::Extras(ExtrasCmd::SetChoice {
                request,
                choice: ModChoice::BlurMediaScope,
                value,
            }),
        ] => (*request, value.clone()),
        other => panic!("expected one SetChoice, got {other:?}"),
    }
}

#[test]
fn blur_scope_defaults_to_everywhere_until_read() {
    let state = State::default();
    assert_eq!(state.blur_scope(), blur_media::BlurScope::Everywhere);
    assert!(!state.blur_scope_loaded());
    assert!(!state.blur_media(false));
}

#[test]
fn blur_scope_change_queues_set_choice() {
    let mut state = blur_loaded("everywhere");
    let _ = state.update(Message::SetBlurMediaScope(blur_media::BlurScope::NonDm));
    assert_eq!(state.blur_scope(), blur_media::BlurScope::NonDm);
    let (_, value) = only_set_choice(&mut state);
    assert_eq!(value, "non-dm");
}

#[test]
fn blur_scope_change_ignored_while_feature_off() {
    let mut state = State::default();
    state.on_event(&features(&[]));
    state.on_event(&Event::Extras(ExtrasEvt::Choices {
        request: None,
        choices: vec![(ModChoice::BlurMediaScope, "everywhere".to_owned())],
    }));
    let _ = state.update(Message::SetBlurMediaScope(blur_media::BlurScope::NonDm));
    assert_eq!(state.blur_scope(), blur_media::BlurScope::Everywhere);
    assert!(state.take_outbox().is_empty());
}

#[test]
fn blur_flag_follows_scope_and_dm() {
    let mut state = blur_loaded("everywhere");
    assert!(state.blur_media(true));
    assert!(state.blur_media(false));
    state.on_event(&Event::Extras(ExtrasEvt::Choices {
        request: None,
        choices: vec![(ModChoice::BlurMediaScope, "non-dm".to_owned())],
    }));
    assert!(!state.blur_media(true));
    assert!(state.blur_media(false));
    state.on_event(&features(&[]));
    assert!(!state.blur_media(false));
}

#[test]
fn answer_to_older_blur_change_is_ignored() {
    let mut state = blur_loaded("everywhere");
    let _ = state.update(Message::SetBlurMediaScope(blur_media::BlurScope::NonDm));
    let (first, _) = only_set_choice(&mut state);
    let _ = state.update(Message::SetBlurMediaScope(
        blur_media::BlurScope::Everywhere,
    ));
    let _ = only_set_choice(&mut state);
    state.on_event(&Event::Extras(ExtrasEvt::Choices {
        request: Some(first),
        choices: vec![(ModChoice::BlurMediaScope, "non-dm".to_owned())],
    }));
    assert_eq!(state.blur_scope(), blur_media::BlurScope::Everywhere);
}

#[test]
fn failed_blur_change_reverts_via_one_refetch() {
    let mut state = blur_loaded("everywhere");
    let _ = state.update(Message::SetBlurMediaScope(blur_media::BlurScope::NonDm));
    let (request, _) = only_set_choice(&mut state);
    state.on_event(&Event::Error {
        area: Area::Extras,
        request: Some(request),
        kind: lattice_core::api::ErrorKind::Network,
    });
    assert!(state.blur_scope_failed());
    let refetch = match state.take_outbox().as_slice() {
        [Command::Extras(ExtrasCmd::GetChoices { request })] => *request,
        other => panic!("expected one GetChoices, got {other:?}"),
    };
    state.on_event(&Event::Extras(ExtrasEvt::Choices {
        request: Some(refetch),
        choices: vec![(ModChoice::BlurMediaScope, "everywhere".to_owned())],
    }));
    assert_eq!(state.blur_scope(), blur_media::BlurScope::Everywhere);
    assert!(state.blur_scope_failed());
}

/// A state whose features were read with PreloadOnHover on, and the preload aggressiveness
/// read as `level`.
fn preload_loaded(level: &str) -> State {
    let mut state = State::default();
    state.on_event(&features(&[FeatureId::PreloadOnHover]));
    state.take_intents();
    state.on_event(&Event::Extras(ExtrasEvt::Choices {
        request: None,
        choices: vec![
            (ModChoice::BlurMediaScope, "everywhere".to_owned()),
            (ModChoice::PreloadOnHoverAggressiveness, level.to_owned()),
        ],
    }));
    state
}

#[test]
fn preload_aggressiveness_defaults_to_balanced_until_read() {
    let state = State::default();
    assert_eq!(
        state.preload_aggressiveness(),
        PreloadAggressiveness::Balanced
    );
    assert!(!state.preload_aggressiveness_loaded());
}

#[test]
fn preload_aggressiveness_change_queues_set_choice() {
    let mut state = preload_loaded("balanced");
    let _ = state.update(Message::SetPreloadAggressiveness(
        PreloadAggressiveness::Aggressive,
    ));
    assert_eq!(
        state.preload_aggressiveness(),
        PreloadAggressiveness::Aggressive
    );
    match state.take_outbox().as_slice() {
        [Command::Extras(ExtrasCmd::SetChoice {
            choice,
            value,
            ..
        })] => {
            assert_eq!(*choice, ModChoice::PreloadOnHoverAggressiveness);
            assert_eq!(value.as_str(), "aggressive");
        }
        other => panic!("expected one SetChoice, got {other:?}"),
    }
}

#[test]
fn preload_aggressiveness_change_ignored_while_feature_off() {
    let mut state = State::default();
    state.on_event(&features(&[]));
    state.on_event(&Event::Extras(ExtrasEvt::Choices {
        request: None,
        choices: vec![(
            ModChoice::PreloadOnHoverAggressiveness,
            "balanced".to_owned(),
        )],
    }));
    let _ = state.update(Message::SetPreloadAggressiveness(
        PreloadAggressiveness::Light,
    ));
    assert_eq!(
        state.preload_aggressiveness(),
        PreloadAggressiveness::Balanced
    );
    assert!(state.take_outbox().is_empty());
}

#[test]
fn logout_resets_blur_scope() {
    let mut state = blur_loaded("non-dm");
    state.on_event(&Event::Session(SessionEvt::LoggedOut { request: None }));
    assert_eq!(state.blur_scope(), blur_media::BlurScope::Everywhere);
    assert!(!state.blur_scope_loaded());
}

#[test]
fn init_resets_status_mode_to_automatic() {
    let mut state = status_loaded();
    let _ = state.update(Message::SetStatusMode(StatusMode::Busy));
    state.init();
    assert_eq!(state.status_mode(), StatusMode::Automatic);
    assert!(!state.status_failed());
}

#[test]
fn toggling_status_control_off_while_busy_gives_presence_back_once() {
    let mut state = status_loaded();
    let _ = state.update(Message::SetStatusMode(StatusMode::Busy));
    let _ = state.take_outbox();
    let _ = state.take_intents();
    let _ = state.update(Message::Toggle(FeatureId::StatusControl, false));
    assert_eq!(state.take_intents(), vec![Intent::ApplyPresence(None)]);
    state.on_event(&features(&[]));
    assert!(state.take_intents().is_empty());
}

#[test]
fn toggling_status_control_on_applies_the_stored_away_once() {
    let mut state = loaded();
    state.on_event(&Event::Extras(ExtrasEvt::StatusMode {
        request: None,
        mode: StatusMode::Away,
    }));
    assert!(state.take_intents().is_empty());
    let _ = state.update(Message::Toggle(FeatureId::StatusControl, true));
    assert_eq!(
        state.take_intents(),
        vec![Intent::ApplyPresence(Some((
            PresenceState::Unavailable,
            None
        )))]
    );
    state.on_event(&features(&[FeatureId::StatusControl]));
    assert!(state.take_intents().is_empty());
}

#[test]
fn failed_status_control_toggle_restores_presence_once() {
    let mut state = status_loaded();
    let _ = state.update(Message::SetStatusMode(StatusMode::Busy));
    let _ = state.take_outbox();
    let _ = state.take_intents();
    let _ = state.update(Message::Toggle(FeatureId::StatusControl, false));
    let request = match state.take_outbox().as_slice() {
        [Command::Extras(ExtrasCmd::SetFeature { request, .. })] => *request,
        other => panic!("expected SetFeature, got {other:?}"),
    };
    assert_eq!(state.take_intents(), vec![Intent::ApplyPresence(None)]);
    state.on_event(&Event::Error {
        area: Area::Extras,
        request: Some(request),
        kind: lattice_core::api::ErrorKind::Network,
    });
    assert!(state.take_intents().is_empty());
    let refetch = match state.take_outbox().as_slice() {
        [Command::Extras(ExtrasCmd::GetFeatures { request })] => *request,
        other => panic!("expected GetFeatures, got {other:?}"),
    };
    state.on_event(&Event::Extras(ExtrasEvt::Features {
        request: Some(refetch),
        enabled: vec![FeatureId::StatusControl],
    }));
    assert_eq!(
        state.take_intents(),
        vec![Intent::ApplyPresence(Some((
            PresenceState::Unavailable,
            Some("Busy".to_owned())
        )))]
    );
}

#[test]
fn logout_resets_status_and_ignores_the_answers_in_flight() {
    let mut state = status_loaded();
    let _ = state.update(Message::SetStatusMode(StatusMode::Busy));
    let request = match state.take_outbox().as_slice() {
        [Command::Extras(ExtrasCmd::SetStatusMode { request, .. })] => *request,
        other => panic!("expected SetStatusMode, got {other:?}"),
    };
    let _ = state.take_intents();
    state.on_event(&Event::Session(SessionEvt::LoggedOut { request: None }));
    assert_eq!(state.status_mode(), StatusMode::Automatic);
    assert!(state.take_intents().is_empty());

    state.on_event(&Event::Extras(ExtrasEvt::StatusMode {
        request: None,
        mode: StatusMode::Automatic,
    }));
    assert_eq!(state.status_mode(), StatusMode::Automatic);
    assert!(state.take_intents().is_empty());
    assert!(state.take_outbox().is_empty());

    state.on_event(&Event::Extras(ExtrasEvt::StatusMode {
        request: Some(request),
        mode: StatusMode::Busy,
    }));
    assert_eq!(state.status_mode(), StatusMode::Automatic);
    assert!(state.take_intents().is_empty());

    state.on_event(&Event::Error {
        area: Area::Extras,
        request: Some(request),
        kind: lattice_core::api::ErrorKind::Network,
    });
    assert!(state.take_outbox().is_empty());
    assert!(state.take_intents().is_empty());
    assert!(!state.status_failed());
}
