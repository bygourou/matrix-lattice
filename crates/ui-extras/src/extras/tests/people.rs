use core_api::extras::{ModChoice, USER_NOTES_LOCAL, USER_NOTES_SYNCED};

use super::*;

fn choices(value: &str) -> Event {
    Event::Extras(ExtrasEvt::Choices {
        request: None,
        choices: vec![
            (ModChoice::BlurMediaScope, "everywhere".to_owned()),
            (
                ModChoice::PreloadOnHoverAggressiveness,
                "balanced".to_owned(),
            ),
            (ModChoice::UserNotesLocalOnly, value.to_owned()),
        ],
    })
}

#[test]
fn user_notes_local_setting_queues_the_choice() {
    let mut state = loaded();
    state.on_event(&features(&[FeatureId::UserNotes]));
    state.on_event(&choices(USER_NOTES_SYNCED));
    assert!(state.user_notes_on());
    assert!(state.user_notes_local_only_loaded());
    assert!(!state.user_notes_local_only());

    let _ = state.update(Message::SetUserNotesLocalOnly(true));
    assert!(state.user_notes_local_only());
    match state.take_outbox().as_slice() {
        [Command::Extras(ExtrasCmd::SetChoice {
            choice,
            value,
            ..
        })] => {
            assert_eq!(*choice, ModChoice::UserNotesLocalOnly);
            assert_eq!(value, USER_NOTES_LOCAL);
        }
        other => panic!("expected SetChoice, got {other:?}"),
    }
}
