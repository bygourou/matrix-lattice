use core_api::extras::ModChoice;

use super::*;

fn choices(default: &str, remember: &str, last: &str) -> Event {
    Event::Extras(ExtrasEvt::Choices {
        request: None,
        choices: vec![
            (ModChoice::PlaybackSpeedDefault, default.to_owned()),
            (ModChoice::PlaybackSpeedRemember, remember.to_owned()),
            (ModChoice::PlaybackSpeedLast, last.to_owned()),
        ],
    })
}

fn playback_state(default: &str, remember: &str, last: &str) -> State {
    let mut state = loaded();
    state.on_event(&features(&[FeatureId::PlaybackSpeed]));
    state.on_event(&choices(default, remember, last));
    state
}

#[test]
fn playback_speed_is_none_while_the_feature_is_off() {
    let mut state = loaded();
    state.on_event(&choices("2", "off", "2"));
    assert_eq!(state.playback_speed(), None);
    assert_eq!(state.cycle_playback_speed(), None);
    assert!(state.take_outbox().is_empty());
}

#[test]
fn cycle_goes_normal_fast_double_half_and_back() {
    let mut state = playback_state("1", "off", "1");
    assert_eq!(state.playback_speed(), Some(1.0));
    assert_eq!(state.cycle_playback_speed(), Some(1.5));
    assert_eq!(state.cycle_playback_speed(), Some(2.0));
    assert_eq!(state.cycle_playback_speed(), Some(0.5));
    assert_eq!(state.cycle_playback_speed(), Some(1.0));
    // Not remembered: no choice is written.
    assert!(state.take_outbox().is_empty());
}

#[test]
fn remember_uses_the_last_speed_and_persists_the_cycle() {
    let mut state = playback_state("1", "on", "2");
    assert_eq!(state.playback_speed(), Some(2.0));
    assert_eq!(state.cycle_playback_speed(), Some(0.5));
    match state.take_outbox().as_slice() {
        [
            Command::Extras(ExtrasCmd::SetChoice {
                choice: ModChoice::PlaybackSpeedLast,
                value,
                ..
            }),
        ] => assert_eq!(value, "0.5"),
        other => panic!("expected SetChoice for the last speed, got {other:?}"),
    }
}

#[test]
fn choosing_the_default_updates_the_speed_when_not_remembered() {
    let mut state = playback_state("1", "off", "1");
    let _ = state.update(Message::SetPlaybackSpeedDefault(
        playback_speed::PlaybackSpeed::Fast,
    ));
    assert_eq!(state.playback_speed(), Some(1.5));
    match state.take_outbox().as_slice() {
        [
            Command::Extras(ExtrasCmd::SetChoice {
                choice: ModChoice::PlaybackSpeedDefault,
                value,
                ..
            }),
        ] => assert_eq!(value, "1.5"),
        other => panic!("expected SetChoice for the default speed, got {other:?}"),
    }
}

#[test]
fn switching_remember_on_keeps_the_current_speed_and_off_returns_to_default() {
    let mut state = playback_state("1", "off", "1");
    assert_eq!(state.cycle_playback_speed(), Some(1.5));
    let _ = state.update(Message::SetPlaybackSpeedRemember(true));
    assert!(state.playback_speed_remember());
    assert_eq!(state.playback_speed(), Some(1.5));
    let out = state.take_outbox();
    assert!(out.iter().any(|c| matches!(
        c,
        Command::Extras(ExtrasCmd::SetChoice {
            choice: ModChoice::PlaybackSpeedLast,
            value,
            ..
        }) if value == "1.5"
    )));
    let _ = state.update(Message::SetPlaybackSpeedRemember(false));
    assert_eq!(state.playback_speed(), Some(1.0));
}

#[test]
fn a_failed_default_save_reverts_the_session_speed_on_the_choices_answer() {
    let mut state = playback_state("1", "off", "1");
    let _ = state.update(Message::SetPlaybackSpeedDefault(
        playback_speed::PlaybackSpeed::Fast,
    ));
    assert_eq!(state.playback_speed(), Some(1.5));
    let set = match state.take_outbox().as_slice() {
        [Command::Extras(ExtrasCmd::SetChoice { request, .. })] => *request,
        other => panic!("expected one SetChoice, got {other:?}"),
    };
    state.on_event(&Event::Error {
        area: core_api::Area::Extras,
        request: Some(set),
        kind: core_api::ErrorKind::Network,
    });
    let refetch = match state.take_outbox().as_slice() {
        [Command::Extras(ExtrasCmd::GetChoices { request })] => *request,
        other => panic!("expected one GetChoices, got {other:?}"),
    };
    state.on_event(&Event::Extras(ExtrasEvt::Choices {
        request: Some(refetch),
        choices: vec![
            (ModChoice::PlaybackSpeedDefault, "1".to_owned()),
            (ModChoice::PlaybackSpeedRemember, "off".to_owned()),
            (ModChoice::PlaybackSpeedLast, "1".to_owned()),
        ],
    }));
    assert_eq!(state.playback_speed(), Some(1.0));
    assert!(state.take_outbox().is_empty());
}
