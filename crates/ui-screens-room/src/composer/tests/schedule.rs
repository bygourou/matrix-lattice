use super::emoticons::{open_with_packs, pick_zorb, zorb};
use super::*;

/// The composer open on the room with `text` typed.
fn typed(text: &str) -> State {
    let mut state = open();
    type_text(&mut state, text);
    state
}

#[test]
fn schedule_menu_entry_asks_for_the_typed_text_in_the_room() {
    let mut state = typed("lunch at noon?");
    let _ = state.update(Message::ToggleScheduleMenu);
    let _ = state.update(Message::ScheduleMessage);

    let intents = state.take_intents();

    assert!(matches!(
        intents.as_slice(),
        [Intent::Schedule { room: sent_room, message }]
            if *sent_room == room() && message.body == "lunch at noon?"
    ));
}

/// The message the schedule menu asks to schedule, if it asks for one.
fn scheduled(state: &mut State) -> Option<TextMessage> {
    let _ = state.update(Message::ToggleScheduleMenu);
    let _ = state.update(Message::ScheduleMessage);
    state
        .take_intents()
        .into_iter()
        .find_map(|intent| match intent {
            Intent::Schedule { message, .. } => Some(message),
            _ => None,
        })
}

#[test]
fn scheduled_plain_pill_is_an_html_link_with_its_label() {
    let mut state = open();
    state.set_prefs(DisplayPrefs {
        use_markdown: false,
        ..DisplayPrefs::default()
    });
    pick_alice(&mut state, "hi @al");

    let message = scheduled(&mut state).expect("a schedule");

    assert_eq!(message.format, TextFormat::Html);
    assert_eq!(
        message.body,
        "hi <a href=\"https://matrix.to/#/@alice:example.org\">Alice</a>"
    );
}

#[test]
fn scheduled_markdown_pill_is_a_markdown_link() {
    let mut state = open();
    state.set_prefs(DisplayPrefs {
        use_markdown: true,
        ..DisplayPrefs::default()
    });
    pick_alice(&mut state, "hi @al");

    let message = scheduled(&mut state).expect("a schedule");

    assert_eq!(message.format, TextFormat::Markdown);
    assert_eq!(
        message.body,
        "hi [Alice](https://matrix.to/#/@alice:example.org)"
    );
}

#[test]
fn scheduled_me_is_an_emote() {
    let mut state = typed("/me waves");

    let message = scheduled(&mut state).expect("a schedule");

    assert_eq!(message.kind, TextKind::Emote);
    assert_eq!(message.body, "waves");
}

#[test]
fn scheduled_message_keeps_its_custom_emoji() {
    let mut state = open_with_packs();
    type_text(&mut state, "hey ");
    pick_zorb(&mut state);

    let message = scheduled(&mut state).expect("a schedule");

    assert_eq!(message.emoticons, vec![zorb()]);
}

#[test]
fn scheduled_rich_text_is_its_html() {
    let mut state = open();
    let _ = state.update(Message::ToggleRich);
    type_text(&mut state, "hi");

    let message = scheduled(&mut state).expect("a schedule");

    assert_eq!(message.format, TextFormat::Html);
    assert!(message.body.contains("hi"), "{message:?}");
}

#[test]
fn action_command_cannot_be_scheduled() {
    let mut state = typed("/invite @bob:example.org");

    assert!(!state.schedulable(), "the menu is disabled");
    assert_eq!(scheduled(&mut state), None);
}

#[test]
fn picking_the_entry_closes_the_menu() {
    let mut state = typed("later");
    let _ = state.update(Message::ToggleScheduleMenu);
    assert!(state.schedule_open);

    let _ = state.update(Message::ScheduleMessage);

    assert!(!state.schedule_open);
}

#[test]
fn schedule_menu_does_not_open_in_a_thread() {
    let mut state = typed("in a thread");
    state.set_thread(Some(room()), Some(EventId::from("$root:example.org")));

    let _ = state.update(Message::ToggleScheduleMenu);

    assert!(!state.schedule_open);
}

#[test]
fn nothing_is_scheduled_from_a_blank_composer() {
    let mut state = open();
    let _ = state.update(Message::ToggleScheduleMenu);
    let _ = state.update(Message::ScheduleMessage);

    assert!(
        state
            .take_intents()
            .iter()
            .all(|intent| !matches!(intent, Intent::Schedule { .. }))
    );
}

#[test]
fn banner_asks_for_the_room_scheduled_messages() {
    let mut state = open();
    state.set_scheduled(2);

    let _ = state.update(Message::OpenScheduled);

    assert!(matches!(
        state.take_intents().as_slice(),
        [Intent::OpenScheduled(sent_room)] if *sent_room == room()
    ));
}

/// A rich composer open on the room with `text` typed.
fn typed_rich(text: &str) -> State {
    let mut state = open();
    let _ = state.update(Message::ToggleRich);
    type_text(&mut state, text);
    state
}

#[test]
fn rich_text_is_schedulable_unless_blank() {
    assert!(typed_rich("hi there").schedulable());
    assert!(!typed_rich("").schedulable());
    assert!(!typed_rich("   ").schedulable());
}

#[test]
fn schedulable_stays_cheap_on_a_2000_letter_word_in_rich_mode() {
    // The view asks `schedulable` on every frame. Building the HTML of the word made the rich
    // model re-read it letter by letter (seconds), so each frame (each `tree`) took seconds.
    let state = typed_rich(&"x".repeat(2000));
    let start = std::time::Instant::now();
    for _ in 0..20 {
        assert!(state.schedulable());
    }
    let took = start.elapsed();
    assert!(
        took < std::time::Duration::from_millis(100),
        "20 asks took {took:?}"
    );
}
