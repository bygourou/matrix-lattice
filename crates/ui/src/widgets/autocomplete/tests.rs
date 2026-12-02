use super::*;
use crate::widgets::composer::{Decoration, Severity, Stroke};
use iced::widget::text_editor::{Action, Motion};
use lattice_core::api::MxcUri;

fn users(names: &[&str]) -> Vec<Item> {
    names
        .iter()
        .map(|name| Item::new(format!("@{name}:example.org"), *name))
        .collect()
}

fn query(kind: Kind, query: &str) -> Suggestions {
    Suggestions {
        kind,
        query: query.to_owned(),
        items: Vec::new(),
    }
}

/// The composer-side text after a `on_text` at its end.
fn type_at_end(state: &mut State, text: &str) {
    state.on_text(text, text.len());
}

#[test]
fn a_user_trigger_asks_for_its_query_and_shows_no_rows_yet() {
    let mut state = State::default();
    type_at_end(&mut state, "hi @al");
    assert!(state.is_open());
    assert!(!state.wants_keys());
    assert_eq!(
        state.take_outbox(),
        vec![Out::Query {
            kind: Kind::User,
            query: "al".to_owned()
        }]
    );
}

#[test]
fn an_answer_for_the_current_query_shows_rows() {
    let mut state = State::default();
    type_at_end(&mut state, "@al");
    let _ = state.take_outbox();
    state.set_suggestions(Suggestions {
        items: users(&["alice", "alfred"]),
        ..query(Kind::User, "al")
    });
    assert!(state.wants_keys());
    assert_eq!(state.items().len(), 2);
    assert_eq!(state.selected(), 0);
}

#[test]
fn an_answer_for_an_older_query_is_ignored() {
    let mut state = State::default();
    type_at_end(&mut state, "@a");
    type_at_end(&mut state, "@al");
    let _ = state.take_outbox();
    state.set_suggestions(Suggestions {
        items: users(&["alice", "albert", "anna"]),
        ..query(Kind::User, "a")
    });
    assert!(state.items().is_empty());
    assert!(!state.wants_keys());
}

#[test]
fn an_answer_for_another_kind_is_ignored() {
    let mut state = State::default();
    type_at_end(&mut state, "@al");
    let _ = state.take_outbox();
    state.set_suggestions(Suggestions {
        items: users(&["alice"]),
        ..query(Kind::Room, "al")
    });
    assert!(state.items().is_empty());
}

#[test]
fn an_answer_with_no_trigger_is_ignored() {
    let mut state = State::default();
    state.set_suggestions(Suggestions {
        items: users(&["alice"]),
        ..query(Kind::User, "")
    });
    assert!(!state.is_open());
    assert!(!state.wants_keys());
}

fn open_with_twelve_users() -> State {
    let mut state = State::default();
    type_at_end(&mut state, "@");
    let _ = state.take_outbox();
    let names: Vec<String> = (0..12).map(|i| format!("user{i}")).collect();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    state.set_suggestions(Suggestions {
        items: users(&refs),
        ..query(Kind::User, "")
    });
    state
}

/// A popup open on `/` with twelve commands `/cmd0` to `/cmd11`.
fn open_with_twelve_commands() -> State {
    let mut state = State::default();
    type_at_end(&mut state, "/");
    let _ = state.take_outbox();
    let items = (0..12)
        .map(|i| Item::new(format!("/cmd{i}"), format!("cmd{i}")))
        .collect();
    state.set_suggestions(Suggestions {
        items,
        ..query(Kind::Command, "")
    });
    state
}

#[test]
fn user_answers_are_cut_to_max_rows() {
    let state = open_with_twelve_users();
    assert_eq!(state.items().len(), MAX_ROWS);
    assert_eq!(state.visible(), 0..MAX_ROWS);
}

#[test]
fn every_command_row_is_kept_and_a_window_is_shown() {
    let state = open_with_twelve_commands();
    assert_eq!(state.items().len(), 12);
    assert_eq!(state.visible(), 0..MAX_ROWS);
}

#[test]
fn selection_past_visible_rows_scrolls() {
    let mut state = open_with_twelve_commands();
    for _ in 0..MAX_ROWS {
        state.update(Message::Key(Key::Down));
    }
    assert_eq!(state.selected(), MAX_ROWS);
    assert_eq!(
        state.visible(),
        1..MAX_ROWS + 1,
        "the chosen row is in view"
    );
    // Up back to the first row, then once more: it wraps to the last row and the window
    // follows it to the bottom.
    for _ in 0..=MAX_ROWS {
        state.update(Message::Key(Key::Up));
    }
    assert_eq!(state.selected(), 11);
    assert_eq!(state.visible(), 12 - MAX_ROWS..12);
}

#[test]
fn the_wheel_moves_the_window_and_the_choice_stays_in_it() {
    let mut state = open_with_twelve_commands();
    state.update(Message::ScrollBy(3));
    assert_eq!(state.visible(), 3..11);
    assert_eq!(
        state.selected(),
        3,
        "row 0 left the window, so the choice moved in"
    );
    state.update(Message::ScrollBy(100));
    assert_eq!(state.visible(), 4..12, "never past the last row");
    assert_eq!(state.selected(), 4);
    state.update(Message::ScrollBy(-100));
    assert_eq!(state.visible(), 0..MAX_ROWS);
    assert_eq!(state.selected(), 4, "a row still in view keeps the choice");
    assert!(state.take_outbox().is_empty());
}

#[test]
fn enter_after_the_wheel_takes_a_drawn_row() {
    let mut state = open_with_twelve_commands();
    state.update(Message::ScrollBy(3));
    state.update(Message::Key(Key::Accept));
    let outbox = state.take_outbox();
    assert!(
        matches!(
            outbox.as_slice(),
            [Out::Accepted { item, .. }] if item.label == "cmd3"
        ),
        "{outbox:?}"
    );
}

#[test]
fn the_pixel_wheel_steps_one_row_per_row_height() {
    let mut state = open_with_twelve_commands();
    state.update(Message::ScrollPixels(ROW_HEIGHT * 0.5));
    assert_eq!(state.visible(), 0..MAX_ROWS, "half a row is kept for later");
    state.update(Message::ScrollPixels(ROW_HEIGHT * 0.5));
    assert_eq!(state.visible(), 1..MAX_ROWS + 1);
    state.update(Message::ScrollPixels(ROW_HEIGHT * 2.5));
    assert_eq!(state.visible(), 3..MAX_ROWS + 3, "a fling moves a few rows");
    state.update(Message::ScrollPixels(-ROW_HEIGHT * 10.0));
    assert_eq!(state.visible(), 0..MAX_ROWS);
    assert!(state.take_outbox().is_empty());
}

#[test]
fn a_pixel_delta_that_is_not_finite_is_ignored() {
    let mut state = open_with_twelve_commands();
    state.update(Message::ScrollPixels(f32::NAN));
    assert_eq!(state.visible(), 0..MAX_ROWS);
}

#[test]
fn an_empty_answer_is_open_without_keys() {
    let mut state = State::default();
    type_at_end(&mut state, "@zz");
    let _ = state.take_outbox();
    state.set_suggestions(query(Kind::User, "zz"));
    assert!(state.is_open());
    assert!(!state.wants_keys());
    state.update(Message::Key(Key::Accept));
    assert!(state.take_outbox().is_empty());
}

#[test]
fn emoji_are_answered_at_once_by_the_built_in_provider() {
    let mut state = State::default();
    type_at_end(&mut state, "ok :wa");
    assert!(state.wants_keys());
    assert!(state.take_outbox().is_empty(), "no query for emoji");
    assert!(state.items().len() <= MAX_ROWS);
    assert!(state.items().iter().any(|item| item.detail == ":wave:"));
}

#[test]
fn the_emoji_provider_inserts_the_glyph() {
    let items = provider::emoji("wave");
    let first = items.first().expect("a match");
    assert_eq!(glyph_of(first), Some(first.text.as_str()));
    assert_eq!(first.detail, ":wave:");
}

/// The glyph of an emoji row, when it has one.
fn glyph_of(item: &Item) -> Option<&str> {
    match &item.leading {
        Leading::Glyph(glyph) => Some(glyph.as_str()),
        _ => None,
    }
}

#[test]
fn the_emoji_provider_is_capped() {
    assert!(provider::emoji("a").len() <= MAX_ROWS);
    assert!(provider::emoji("").is_empty());
}

fn emoticon(shortcode: &str) -> Emoticon {
    Emoticon {
        shortcode: shortcode.to_owned(),
        mxc: MxcUri::from(format!("mxc://h/{shortcode}")),
        body: None,
    }
}

#[test]
fn autocomplete_offers_custom_after_standard() {
    let mut state = State::default();
    state.set_custom_emoji(vec![emoticon("waveparrot")]);
    type_at_end(&mut state, "ok :wave");
    let items = state.items();
    let custom_at = items
        .iter()
        .position(|item| item.emoticon.is_some())
        .expect("a custom row");
    assert!(custom_at > 0, "the standard emoji come first");
    assert!(
        items[..custom_at]
            .iter()
            .all(|item| item.emoticon.is_none())
    );
    assert_eq!(items[custom_at].text, ":waveparrot:");
}

#[test]
fn custom_rows_are_capped_and_refresh_an_open_popup() {
    let mut state = State::default();
    type_at_end(&mut state, "ok :zorb");
    assert!(state.items().is_empty());
    let many: Vec<Emoticon> = (0..15).map(|n| emoticon(&format!("zorb{n}"))).collect();
    state.set_custom_emoji(many);
    let custom = state
        .items()
        .iter()
        .filter(|i| i.emoticon.is_some())
        .count();
    assert_eq!(custom, MAX_CUSTOM_ROWS);
}

#[test]
fn a_bare_colon_offers_no_custom_row() {
    let mut state = State::default();
    state.set_custom_emoji(vec![emoticon("zorbcat")]);
    type_at_end(&mut state, "ok :");
    assert!(state.items().iter().all(|item| item.emoticon.is_none()));
}

#[test]
fn refreshing_custom_rows_keeps_the_chosen_row_in_range() {
    let mut state = State::default();
    let many: Vec<Emoticon> = (0..15).map(|n| emoticon(&format!("zorb{n}"))).collect();
    state.set_custom_emoji(many);
    type_at_end(&mut state, "ok :zorb");
    for _ in 0..3 {
        state.update(Message::Key(Key::Down));
    }
    assert_eq!(state.selected(), 3);
    state.set_custom_emoji(vec![emoticon("zorb0"), emoticon("zorb1")]);
    assert_eq!(state.items().len(), 2);
    assert_eq!(state.selected(), 1, "the chosen row is the last one left");
    assert!(state.visible().contains(&state.selected()));
}

#[test]
fn autocomplete_accept_custom_records_emoticon() {
    let mut state = State::default();
    state.set_custom_emoji(vec![emoticon("zorbcat")]);
    let mut composer = composer::State::new();
    composer.set_text("hi :zorb");
    let caret = composer.text().len();
    state.on_text(&composer.text(), caret);
    let index = state
        .items()
        .iter()
        .position(|item| item.emoticon.is_some())
        .expect("a custom row");
    state.update(Message::Pick(index));
    let outbox = state.take_outbox();
    let [Out::Accepted { trigger, item }] = outbox.as_slice() else {
        panic!("one acceptance expected, got {outbox:?}");
    };
    assert_eq!(item.emoticon, Some(emoticon("zorbcat")));
    assert!(apply(&mut composer, trigger, item));
    assert!(
        composer.text().starts_with("hi :zorbcat:"),
        "{}",
        composer.text()
    );
}

#[test]
fn a_command_asks_for_its_query_with_an_empty_one_allowed() {
    let mut state = State::default();
    type_at_end(&mut state, "/");
    assert_eq!(
        state.take_outbox(),
        vec![Out::Query {
            kind: Kind::Command,
            query: String::new()
        }]
    );
}

#[test]
fn down_and_up_wrap_around() {
    let mut state = open_with_three_users();
    state.update(Message::Key(Key::Up));
    assert_eq!(state.selected(), 2);
    state.update(Message::Key(Key::Down));
    assert_eq!(state.selected(), 0);
    state.update(Message::Key(Key::Down));
    state.update(Message::Key(Key::Down));
    assert_eq!(state.selected(), 2);
    state.update(Message::Key(Key::Down));
    assert_eq!(state.selected(), 0);
}

fn open_with_three_users() -> State {
    let mut state = State::default();
    type_at_end(&mut state, "@a");
    let _ = state.take_outbox();
    state.set_suggestions(Suggestions {
        items: users(&["alice", "alfred", "albert"]),
        ..query(Kind::User, "a")
    });
    state
}

#[test]
fn accept_sends_the_chosen_row_and_closes() {
    let mut state = open_with_three_users();
    state.update(Message::Key(Key::Down));
    state.update(Message::Key(Key::Accept));
    assert!(!state.is_open());
    let outbox = state.take_outbox();
    let [Out::Accepted { trigger, item }] = outbox.as_slice() else {
        panic!("one acceptance expected, got {outbox:?}");
    };
    assert_eq!(trigger.range, 0..2);
    assert_eq!(item.text, "@alfred:example.org");
}

#[test]
fn a_pick_chooses_that_row() {
    let mut state = open_with_three_users();
    state.update(Message::Pick(2));
    let outbox = state.take_outbox();
    let [Out::Accepted { item, .. }] = outbox.as_slice() else {
        panic!("one acceptance expected, got {outbox:?}");
    };
    assert_eq!(item.label, "albert");
}

#[test]
fn a_pick_out_of_range_does_nothing() {
    let mut state = open_with_three_users();
    state.update(Message::Pick(9));
    assert!(state.wants_keys());
    assert!(state.take_outbox().is_empty());
}

#[test]
fn navigation_keys_do_nothing_without_rows() {
    let mut state = State::default();
    type_at_end(&mut state, "@zz");
    let _ = state.take_outbox();
    state.update(Message::Key(Key::Up));
    state.update(Message::Key(Key::Down));
    assert_eq!(state.selected(), 0);
    assert!(state.take_outbox().is_empty());
}

#[test]
fn escape_closes_and_the_same_token_stays_closed() {
    let mut state = open_with_three_users();
    state.update(Message::Key(Key::Dismiss));
    assert!(!state.is_open());
    type_at_end(&mut state, "@alic");
    assert!(!state.is_open(), "typing in the same token keeps it closed");
    assert!(state.take_outbox().is_empty());
}

#[test]
fn a_new_trigger_after_a_dismissal_opens_again() {
    let mut state = open_with_three_users();
    state.update(Message::Key(Key::Dismiss));
    type_at_end(&mut state, "@alice @b");
    assert!(state.is_open());
    assert_eq!(
        state.take_outbox(),
        vec![Out::Query {
            kind: Kind::User,
            query: "b".to_owned()
        }]
    );
}

#[test]
fn the_dismissal_ends_when_the_token_is_gone() {
    let mut state = open_with_three_users();
    state.update(Message::Key(Key::Dismiss));
    type_at_end(&mut state, "hi");
    type_at_end(&mut state, "hi @a");
    assert!(state.is_open());
}

#[test]
fn dismiss_is_a_no_op_when_closed() {
    let mut state = State::default();
    state.dismiss();
    assert!(!state.is_open());
    assert!(state.take_outbox().is_empty());
}

#[test]
fn moving_the_caret_within_the_same_query_keeps_the_rows() {
    let mut state = open_with_three_users();
    state.update(Message::Key(Key::Down));
    state.on_text("@alice", 2);
    assert!(state.wants_keys());
    assert_eq!(state.items().len(), 3);
    assert_eq!(state.selected(), 1, "the choice is kept");
    assert!(state.take_outbox().is_empty(), "no new query");
}

#[test]
fn leaving_the_trigger_closes_the_popup() {
    let mut state = open_with_three_users();
    type_at_end(&mut state, "@a ");
    assert!(!state.is_open());
}

#[test]
fn accepting_applies_the_text_with_a_trailing_space() {
    let mut composer = composer::State::new();
    composer.set_text("hello @al");
    let mut state = State::default();
    let caret = composer.text().len();
    state.on_text(&composer.text(), caret);
    let _ = state.take_outbox();
    state.set_suggestions(Suggestions {
        items: users(&["alice"]),
        ..query(Kind::User, "al")
    });
    state.update(Message::Key(Key::Accept));
    let outbox = state.take_outbox();
    let [Out::Accepted { trigger, item }] = outbox.as_slice() else {
        panic!("one acceptance expected, got {outbox:?}");
    };
    assert!(apply(&mut composer, trigger, item));
    assert_eq!(composer.text(), "hello @alice:example.org ");
    assert_eq!(composer.caret_byte(), composer.text().len());
}

#[test]
fn applying_to_a_disabled_composer_changes_nothing() {
    let mut composer = composer::State::new();
    composer.set_text("@al");
    composer.set_enabled(false);
    let trigger = Trigger {
        kind: Kind::User,
        range: 0..3,
        text: "@al".to_owned(),
        query: "al".to_owned(),
    };
    assert!(!apply(
        &mut composer,
        &trigger,
        &Item::new("@alice:x", "alice")
    ));
    assert_eq!(composer.text(), "@al");
}

/// The trigger the caret is in at the end of `text`, as the popup saw it.
fn trigger_at_end(text: &str) -> Trigger {
    detect(text, text.len()).expect("a trigger")
}

#[test]
fn a_stale_choice_changes_nothing() {
    let mut composer = composer::State::new();
    composer.set_text("hello @al");
    let trigger = trigger_at_end("hello @al");
    // The text moved on after the choice was made: the range now holds another name.
    composer.set_text("hello @bo");
    assert!(!apply(
        &mut composer,
        &trigger,
        &Item::new("@alice:x", "alice")
    ));
    assert_eq!(composer.text(), "hello @bo");
}

#[test]
fn routing_takes_only_what_it_should() {
    assert!(!Routing::Closed.takes(Key::Dismiss));
    assert!(!Routing::Closed.takes(Key::Accept));
    assert!(Routing::EscapeOnly.takes(Key::Dismiss));
    assert!(!Routing::EscapeOnly.takes(Key::Accept));
    assert!(!Routing::EscapeOnly.takes(Key::Up));
    assert!(Routing::Navigation.takes(Key::Up));
    assert!(Routing::Navigation.takes(Key::Dismiss));
}

#[test]
fn routing_follows_the_rows_and_the_trigger() {
    let mut state = State::default();
    assert_eq!(state.routing(), Routing::Closed);
    type_at_end(&mut state, "@zz");
    let _ = state.take_outbox();
    assert_eq!(state.routing(), Routing::EscapeOnly, "open without rows");
    state.set_suggestions(query(Kind::User, "zz"));
    assert_eq!(state.routing(), Routing::EscapeOnly, "an empty answer");
    state.update(Message::Key(Key::Dismiss));
    assert_eq!(state.routing(), Routing::Closed);
    let state = open_with_three_users();
    assert_eq!(state.routing(), Routing::Navigation);
}

#[test]
fn escape_closes_a_popup_with_no_rows() {
    let mut state = State::default();
    type_at_end(&mut state, "@zz");
    let _ = state.take_outbox();
    state.set_suggestions(query(Kind::User, "zz"));
    state.update(Message::Key(Key::Dismiss));
    assert!(!state.is_open());
}

#[test]
fn a_dismissal_is_kept_per_kind_at_the_same_start() {
    let mut state = open_with_three_users();
    state.update(Message::Key(Key::Dismiss));
    // The same start, another kind: the `#` room popup opens again.
    type_at_end(&mut state, "#al");
    assert!(state.is_open());
    assert_eq!(
        state.take_outbox(),
        vec![Out::Query {
            kind: Kind::Room,
            query: "al".to_owned()
        }]
    );
}

#[test]
fn accepting_in_the_middle_of_a_word_replaces_the_whole_word() {
    let mut composer = composer::State::new();
    composer.set_text("hi @alice");
    // Move the caret from the end to `hi @a|lice`.
    for _ in 0..4 {
        let _ = composer.update(composer::Message::Edit(Action::Move(Motion::Left)));
    }
    let caret = composer.caret_byte();
    assert_eq!(caret, 5);
    let mut state = State::default();
    state.on_text(&composer.text(), caret);
    let _ = state.take_outbox();
    state.set_suggestions(Suggestions {
        items: users(&["alice"]),
        ..query(Kind::User, "a")
    });
    state.update(Message::Key(Key::Accept));
    let outbox = state.take_outbox();
    let [Out::Accepted { trigger, item }] = outbox.as_slice() else {
        panic!("one acceptance expected, got {outbox:?}");
    };
    assert!(apply(&mut composer, trigger, item));
    assert_eq!(composer.text(), "hi @alice:example.org ");
    assert_eq!(composer.caret_byte(), composer.text().len());
}

#[test]
fn undo_after_a_choice_is_one_step() {
    let mut composer = composer::State::new();
    composer.set_text("hello @al");
    let trigger = trigger_at_end("hello @al");
    assert!(apply(
        &mut composer,
        &trigger,
        &Item::new("@alice:example.org", "alice")
    ));
    assert_eq!(composer.text(), "hello @alice:example.org ");
    let _ = composer.update(composer::Message::Undo);
    assert_eq!(composer.text(), "hello @al");
}

#[test]
fn a_choice_moves_the_decorations_after_it() {
    let mut composer = composer::State::new();
    composer.set_text("x @al y");
    let spell = Decoration {
        id: 1,
        range: 6..7,
        severity: Severity::Error,
        stroke: Stroke::Squiggly,
        tooltip: None,
    };
    composer
        .set_decorations("spell", vec![spell])
        .expect("valid");
    let trigger = detect("x @al y", 5).expect("a trigger");
    assert_eq!(trigger.range, 2..5);
    let item = Item::new("@alice:example.org", "alice");
    assert!(apply(&mut composer, &trigger, &item));
    let shift = item.text.len() + 1 - "@al".len();
    assert_eq!(composer.text(), "x @alice:example.org  y");
    assert_eq!(composer.decorations("spell")[0].range, 6 + shift..7 + shift);
}

#[test]
fn an_emoji_accepted_in_the_middle_of_the_text_keeps_the_rest() {
    let mut composer = composer::State::new();
    composer.set_text("ok :wa b");
    let _ = composer.update(composer::Message::Edit(Action::Move(Motion::Left)));
    let _ = composer.update(composer::Message::Edit(Action::Move(Motion::Left)));
    let caret = composer.caret_byte();
    assert_eq!(caret, 6);
    let mut state = State::default();
    state.on_text(&composer.text(), caret);
    let glyph = state.items().first().expect("a match").text.clone();
    state.update(Message::Key(Key::Accept));
    let outbox = state.take_outbox();
    let [Out::Accepted { trigger, item }] = outbox.as_slice() else {
        panic!("one acceptance expected, got {outbox:?}");
    };
    assert!(apply(&mut composer, trigger, item));
    assert_eq!(composer.text(), format!("ok {glyph}  b"));
    assert_eq!(composer.caret_byte(), "ok ".len() + glyph.len() + 1);
}

#[test]
fn colon_trigger_ignored_when_emoji_suggestions_off() {
    let mut state = State::default();
    state.set_emoji_suggestions(false);
    state.on_text("hi :wa", 6);
    assert!(!state.is_open());
    assert!(state.take_outbox().is_empty());
    // The other triggers still open their popup.
    state.on_text("hi @al", 6);
    assert!(matches!(
        state.take_outbox().as_slice(),
        [Out::Query {
            kind: Kind::User,
            ..
        }]
    ));
    assert!(state.is_open());
}

#[test]
fn turning_emoji_suggestions_off_closes_an_open_emoji_popup() {
    let mut state = State::default();
    state.on_text("hi :wa", 6);
    assert!(state.is_open());
    state.set_emoji_suggestions(false);
    assert!(!state.is_open());
    state.set_emoji_suggestions(true);
    state.on_text("hi :wa", 6);
    assert!(state.is_open());
}

#[test]
fn mention_at_start_gets_trailing_colon() {
    let mut composer = composer::State::new();
    composer.set_text("@al");
    let trigger = trigger_at_end("@al");
    let item = Item::new("@alice:example.org", "alice");
    assert!(apply_with(&mut composer, &trigger, &item, true));
    assert_eq!(composer.text(), "@alice:example.org: ");
}

#[test]
fn mention_mid_text_gets_space_only() {
    let mut composer = composer::State::new();
    composer.set_text("hi @al");
    let trigger = trigger_at_end("hi @al");
    let item = Item::new("@alice:example.org", "alice");
    assert!(apply_with(&mut composer, &trigger, &item, true));
    assert_eq!(composer.text(), "hi @alice:example.org ");
}

#[test]
fn trailing_colon_is_off_when_the_pref_is_off() {
    let mut composer = composer::State::new();
    composer.set_text("@al");
    let trigger = trigger_at_end("@al");
    let item = Item::new("@alice:example.org", "alice");
    assert!(apply_with(&mut composer, &trigger, &item, false));
    assert_eq!(composer.text(), "@alice:example.org ");
}
