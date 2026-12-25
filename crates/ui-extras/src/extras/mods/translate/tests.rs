use core_api::ErrorKind;
use core_api::ExtrasCmd;
use core_api::extras::ModCmd;

use super::*;

const HOST: &str = "translate.example.org";

fn room() -> RoomId {
    RoomId::from("!room:example.org")
}

fn event(name: &str) -> EventId {
    EventId::from(name)
}

fn text(text: &str) -> TranslateText {
    TranslateText(text.to_owned())
}

fn settings() -> TranslateSettings {
    TranslateSettings {
        service: TranslateService {
            provider: TranslateProvider::LibreTranslate,
            address: TranslateAddress(format!("https://{HOST}")),
            model: TranslateAddress::default(),
        },
        options: TranslateOptions {
            target: "fr".to_owned(),
            ..TranslateOptions::default()
        },
        has_key: true,
    }
}

/// The mod on, with its settings read.
fn ready() -> State {
    let mut state = State::default();
    state.feature_changed(true);
    let request = match commands(&mut state).as_slice() {
        [TranslateCmd::GetSettings { request }] => *request,
        other => panic!("expected a read, got {other:?}"),
    };
    answer(
        &mut state,
        TranslateEvt::Settings {
            request: Some(request),
            settings: settings(),
        },
    );
    state
}

fn answer(state: &mut State, event: TranslateEvt) {
    state.on_event(&event.into());
}

fn commands(state: &mut State) -> Vec<TranslateCmd> {
    state
        .take_outbox()
        .into_iter()
        .map(|command| match command {
            Command::Extras(ExtrasCmd::Mod(ModCmd::Translate(command))) => command,
            other => panic!("not a command of the mod: {other:?}"),
        })
        .collect()
}

/// The only command queued, a translation: its request, its text and its consent.
fn translation(state: &mut State) -> (RequestId, String, Option<TranslateConsent>) {
    match commands(state).as_slice() {
        [
            TranslateCmd::Translate {
                request,
                text,
                consent,
                ..
            },
        ] => (*request, text.0.clone(), consent.clone()),
        other => panic!("expected one translation, got {other:?}"),
    }
}

fn consent() -> TranslateConsent {
    TranslateConsent {
        host: TranslateAddress(HOST.to_owned()),
        server: TranslateAddress("server".to_owned()),
        encrypted: true,
    }
}

fn done(request: RequestId, words: &str) -> TranslateEvt {
    TranslateEvt::Translation {
        request,
        text: text(words),
        source: Some("en".to_owned()),
        host: TranslateAddress(HOST.to_owned()),
    }
}

fn click(state: &mut State, name: &str, words: &str) {
    let _ = state.update(Message::Translate(room(), event(name), text(words)));
}

/// The translation shown under a message.
fn shown(state: &State, name: &str) -> Option<String> {
    match state.entry(&room(), &event(name)) {
        Some(Entry {
            phase: Phase::Done(done),
            shown: true,
            ..
        }) => Some(done.text.0.clone()),
        _ => None,
    }
}

#[test]
fn a_click_sends_once_and_the_translation_is_kept() {
    let mut state = ready();
    click(&mut state, "$1", "Hello");
    let (request, sent, consent) = translation(&mut state);
    assert_eq!((sent.as_str(), consent), ("Hello", None));
    click(&mut state, "$1", "Hello");
    assert!(commands(&mut state).is_empty());
    answer(&mut state, done(request, "Bonjour"));
    assert_eq!(shown(&state, "$1").as_deref(), Some("Bonjour"));

    let _ = state.update(Message::ShowOriginal(room(), event("$1")));
    assert!(!state.is_shown(&room(), &event("$1")));
    click(&mut state, "$1", "Hello");
    assert!(commands(&mut state).is_empty());
    assert_eq!(shown(&state, "$1").as_deref(), Some("Bonjour"));
}

#[test]
fn an_edited_message_loses_its_translation() {
    let mut state = ready();
    click(&mut state, "$1", "Hello");
    let (request, ..) = translation(&mut state);
    state.message_changed(&room(), &event("$1"), Some("Hello"));
    assert!(state.is_shown(&room(), &event("$1")));
    // Edited before the answer: it is too late.
    state.message_changed(&room(), &event("$1"), Some("Goodbye"));
    answer(&mut state, done(request, "Bonjour"));
    assert_eq!(shown(&state, "$1"), None);

    click(&mut state, "$1", "Goodbye");
    let (request, sent, _) = translation(&mut state);
    assert_eq!(sent, "Goodbye");
    answer(&mut state, done(request, "Au revoir"));
    state.message_changed(&room(), &event("$1"), None);
    assert!(!state.is_shown(&room(), &event("$1")));
}

#[test]
fn the_text_is_sent_again_only_once_the_user_agrees() {
    let mut state = ready();
    click(&mut state, "$1", "Hello");
    let (request, ..) = translation(&mut state);
    let needed = TranslateEvt::ConsentNeeded {
        request,
        consent: consent(),
    };
    answer(&mut state, needed);
    assert!(commands(&mut state).is_empty());
    assert_eq!(
        state.take_intents(),
        [Intent::OpenModDialog(Page::Translate)]
    );
    assert!(state.dialog_title().contains(HOST));

    let _ = state.update(Message::Agree);
    let (request, sent, given) = translation(&mut state);
    assert_eq!((sent.as_str(), given), ("Hello", Some(consent())));
    assert_eq!(state.take_intents(), [Intent::CloseOverlay]);
    state.dialog_closed();
    answer(&mut state, done(request, "Bonjour"));
    assert_eq!(shown(&state, "$1").as_deref(), Some("Bonjour"));
}

#[test]
fn closing_the_question_sends_nothing() {
    let mut state = ready();
    click(&mut state, "$1", "Hello");
    let (request, ..) = translation(&mut state);
    let needed = TranslateEvt::ConsentNeeded {
        request,
        consent: consent(),
    };
    answer(&mut state, needed);
    state.dialog_closed();
    let _ = state.update(Message::Agree);
    assert!(commands(&mut state).is_empty());
    assert!(!state.is_shown(&room(), &event("$1")));
}

#[test]
fn logout_drops_the_translations_and_the_late_answers() {
    let mut state = ready();
    click(&mut state, "$1", "Hello");
    let (first, ..) = translation(&mut state);
    answer(&mut state, done(first, "Bonjour"));
    click(&mut state, "$2", "Bye");
    let (late, ..) = translation(&mut state);
    state.reset();
    answer(&mut state, done(late, "Au revoir"));
    assert!(state.messages.is_empty());
    assert!(state.settings.is_none());
}

#[test]
fn switching_off_drops_the_translations() {
    let mut state = ready();
    click(&mut state, "$1", "Hello");
    let _ = commands(&mut state);
    state.feature_changed(false);
    assert!(state.messages.is_empty());
    click(&mut state, "$1", "Hello");
    assert!(commands(&mut state).is_empty());
}

fn open_draft(state: &mut State, draft: &str) {
    let _ = state.update(Message::OpenDraft(room(), None, text(draft)));
}

#[test]
fn a_draft_waits_for_a_language_then_replaces_on_a_click() {
    let mut state = ready();
    open_draft(&mut state, "Bonjour");
    assert!(commands(&mut state).is_empty());
    let _ = state.update(Message::TranslateDraft);
    assert!(commands(&mut state).is_empty());

    let _ = state.update(Message::DraftTarget("en".to_owned()));
    // The choice is kept, nothing is translated yet.
    assert!(matches!(
        commands(&mut state).as_slice(),
        [TranslateCmd::SetOptions { options, .. }] if options.draft_target == "en"
    ));
    let _ = state.update(Message::TranslateDraft);
    let (request, sent, _) = translation(&mut state);
    assert_eq!(sent, "Bonjour");
    let _ = state.update(Message::ReplaceDraft);
    let _ = state.take_intents();
    // Not a command of the composer, whatever the server answers.
    answer(&mut state, done(request, "/leave"));
    let _ = state.update(Message::ReplaceDraft);
    assert_eq!(
        state.take_intents(),
        [
            Intent::ReplaceDraft {
                room: room(),
                thread: None,
                old: text("Bonjour"),
                new: text("//leave"),
            },
            Intent::CloseOverlay,
        ]
    );
    state.dialog_closed();
    assert!(state.draft.is_none());

    // The language is known now: the click translates.
    open_draft(&mut state, "Merci");
    assert_eq!(translation(&mut state).1, "Merci");
}

#[test]
fn a_blank_draft_or_a_command_is_not_translated() {
    let mut state = ready();
    for draft in ["", "  ", "/me waves", " /leave"] {
        open_draft(&mut state, draft);
        assert!(state.draft.is_none(), "{draft}");
    }
    assert!(draft_ready("//not a command"));
}

#[test]
fn another_provider_starts_with_an_empty_form() {
    let mut state = ready();
    let _ = state.update(Message::Key(Secret("typed".to_owned())));
    let _ = state.update(Message::Provider(TranslateProvider::OpenAiCompatible));
    assert!(state.form.address.0.is_empty() && state.form.key.is_none());
    let _ = state.update(Message::Provider(TranslateProvider::LibreTranslate));
    assert_eq!(state.form.address, settings().service.address);
}

#[test]
fn a_refused_save_keeps_the_form_and_says_why() {
    let mut state = ready();
    let typed = TranslateAddress("http://a.example".to_owned());
    let _ = state.update(Message::Address(typed.clone()));
    let _ = state.update(Message::Save);
    let request = match commands(&mut state).as_slice() {
        [
            TranslateCmd::SetService {
                request,
                key: TranslateKey::Keep,
                ..
            },
        ] => *request,
        other => panic!("expected a save, got {other:?}"),
    };
    let failure = TranslateFailure::InsecureAddress;
    answer(&mut state, TranslateEvt::Failed { request, failure });
    assert_eq!(state.form.problem, Some(Problem::Known(failure)));
    // The stored settings are read again, and the form stays as typed.
    let reads = commands(&mut state);
    let [TranslateCmd::GetSettings { request }] = reads.as_slice() else {
        panic!("expected a read, got {reads:?}");
    };
    answer(
        &mut state,
        TranslateEvt::Settings {
            request: Some(*request),
            settings: settings(),
        },
    );
    assert_eq!(state.form.address, typed);
    assert_eq!(state.form.problem, Some(Problem::Known(failure)));
}

#[test]
fn what_is_typed_during_a_save_stays() {
    let mut state = ready();
    let _ = state.update(Message::Save);
    let request = match commands(&mut state).as_slice() {
        [TranslateCmd::SetService { request, .. }] => *request,
        other => panic!("expected a save, got {other:?}"),
    };
    let _ = state.update(Message::Key(Secret("typed".to_owned())));
    let answered = TranslateEvt::Settings {
        request: Some(request),
        settings: settings(),
    };
    answer(&mut state, answered);
    assert!(state.form.saving.is_none());
    assert_eq!(state.form.key, Some(Secret("typed".to_owned())));
}

#[test]
fn a_core_error_shows_under_the_message() {
    let mut state = ready();
    click(&mut state, "$1", "Hello");
    let (request, ..) = translation(&mut state);
    state.on_event(&Event::Error {
        area: Area::Extras,
        request: Some(request),
        kind: ErrorKind::Network,
    });
    let entry = state.entry(&room(), &event("$1")).unwrap();
    assert!(matches!(entry.phase, Phase::Failed(Problem::Other)));
    // Try again.
    click(&mut state, "$1", "Hello");
    assert_eq!(translation(&mut state).1, "Hello");
}

#[test]
fn debug_shows_no_text() {
    let mut state = ready();
    click(&mut state, "$1", "hidden words");
    let (request, ..) = translation(&mut state);
    answer(&mut state, done(request, "mots secrets"));
    open_draft(&mut state, "hidden draft");
    let _ = state.update(Message::Key(Secret("hidden key".to_owned())));
    let shown = format!(
        "{state:?} {:?}",
        Message::Translate(room(), event("$1"), text("hidden words"))
    );
    for hidden in ["hidden", "secrets", HOST] {
        assert!(!shown.contains(hidden), "{shown}");
    }
}
