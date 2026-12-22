use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

/// A checker that marks the words `teh` and `wrold` of any text.
pub(super) fn checker() -> Arc<SpellChecker> {
    Arc::new(|text: &str| {
        ["teh", "wrold"]
            .iter()
            .filter_map(|word| text.find(word).map(|at| at..at + word.len()))
            .collect()
    })
}

#[test]
fn spelling_marks_the_words_the_checker_returns() {
    let mut state = open();
    state.set_spell_checker(Some(checker()));
    state.editor.set_text("teh cat wrold");
    state.recheck_spelling();
    assert_eq!(state.spelled_ranges(), vec![0..3, 8..13]);
    let first = &state.editor.decorations(SPELLING)[0];
    assert_eq!(first.severity, Severity::Error);
    assert_eq!(first.stroke, Stroke::Squiggly);
}

#[test]
fn spelling_skips_pills() {
    let mut state = open();
    state.set_spell_checker(Some(checker()));
    state.editor.set_text("hi Bob teh");
    state.add_pill(3..6, "@bob:example.org", "Bob");
    state.set_spell_checker(Some(Arc::new(|_: &str| vec![3..6, 7..10])));
    assert_eq!(state.spelled_ranges(), vec![7..10]);
}

#[test]
fn spelling_cleared_without_checker() {
    let mut state = open();
    state.set_spell_checker(Some(checker()));
    state.editor.set_text("teh");
    state.recheck_spelling();
    assert_eq!(state.spelled_ranges(), vec![0..3]);
    state.set_spell_checker(None);
    assert!(state.spelled_ranges().is_empty());
}

/// The ranges a checker marking every "teh" of `text` returns: what a full check gives.
fn every_teh(text: &str) -> Vec<Range<usize>> {
    text.match_indices("teh")
        .map(|(at, word)| at..at + word.len())
        .collect()
}

/// A checker marking every "teh" of its text, that adds the number of words it was given to `words`.
fn counting_checker(words: Arc<AtomicUsize>) -> Arc<SpellChecker> {
    Arc::new(move |text: &str| {
        words.fetch_add(text.split_whitespace().count(), Ordering::SeqCst);
        every_teh(text)
    })
}

#[test]
fn recheck_checks_only_the_words_that_changed() {
    let mut state = open();
    let words = Arc::new(AtomicUsize::new(0));
    state.set_spell_checker(Some(counting_checker(Arc::clone(&words))));
    let long = (0..200)
        .map(|i| {
            if i % 50 == 0 {
                "teh".to_owned()
            } else {
                format!("w{i}")
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    state.editor.set_text(&long);
    state.recheck_spelling();
    assert_eq!(
        words.swap(0, Ordering::SeqCst),
        200,
        "the first check reads all"
    );

    let typed = format!("{long}x");
    state.editor.set_text(&typed);
    state.recheck_spelling();
    assert!(words.load(Ordering::SeqCst) <= 2, "one word read for a key");
    assert_eq!(state.spelled_ranges(), every_teh(&typed));

    let inserted = typed.replacen("w100", "w100 teh", 1);
    state.editor.set_text(&inserted);
    state.recheck_spelling();
    assert!(
        words.load(Ordering::SeqCst) <= 6,
        "a few words read for an insert"
    );
    assert_eq!(state.spelled_ranges(), every_teh(&inserted));
}

#[test]
fn recheck_gives_the_full_check_result_after_each_edit() {
    let mut state = open();
    state.set_spell_checker(Some(Arc::new(|text: &str| every_teh(text))));
    let texts = [
        "teh",
        "teh teh",
        "中文 teh é teh",
        "ab teh🙂cd",
        "teh cat wrold teh",
        "",
        "x teh",
        "teh\nteh teh",
        "é teh é",
    ];
    for text in texts {
        state.editor.set_text(text);
        state.recheck_spelling();
        assert_eq!(state.spelled_ranges(), every_teh(text), "text {text:?}");
    }
}

/// A composer open on "teh cat", with `checker` underlining "teh" (id 0 in [`SPELLING`]) and
/// `suggester` offering the replacements of the click.
pub(super) fn spelled(suggester: Arc<SpellSuggester>) -> State {
    let mut state = open();
    state.set_spell_checker(Some(checker()));
    state.set_spell_suggester(Some(suggester));
    state.editor.set_text("teh cat");
    state.recheck_spelling();
    state
}

/// The window rectangle of a clicked word.
pub(super) fn anchor() -> Rectangle {
    Rectangle::new(Point::new(10.0, 20.0), iced::Size::new(30.0, 12.0))
}

/// The click on the misspelled word `id` of [`SPELLING`].
pub(super) fn click(state: &mut State, source: &'static str, id: u64) {
    state.on_out(Out::DecorationClicked {
        source,
        id,
        anchor: anchor(),
    });
}

#[test]
fn misspelled_click_opens_suggestions() {
    let suggester: Arc<SpellSuggester> = Arc::new(|word: &str, limit: usize| -> Vec<String> {
        (0..limit + 2).map(|i| format!("{word}-{i}")).collect()
    });
    let mut state = spelled(suggester);
    click(&mut state, SPELLING, 0);
    let popup = state.spelling_popup.as_ref().expect("the popover opens");
    assert_eq!(popup.word, "teh");
    assert_eq!(popup.range, 0..3);
    assert_eq!(popup.anchor, anchor());
    assert_eq!(popup.suggestions.len(), SPELL_SUGGESTIONS);
    assert_eq!(popup.suggestions[0], "teh-0");
}

#[test]
fn suggestion_pick_replaces_word() {
    let suggester: Arc<SpellSuggester> =
        Arc::new(|_: &str, _: usize| vec!["the".to_owned(), "ten".to_owned()]);
    let mut state = spelled(suggester);
    click(&mut state, SPELLING, 0);
    let generation = state.draft_generation;
    let _ = state.update(Message::SpellingPick(0));
    assert_eq!(state.editor.text(), "the cat");
    assert_eq!(
        state.editor.caret_byte(),
        3,
        "the caret stays after the word"
    );
    assert!(state.spelling_popup.is_none());
    assert_ne!(
        state.draft_generation, generation,
        "the draft save is scheduled"
    );
}

#[test]
fn no_suggestions_shows_empty_popup() {
    let suggester: Arc<SpellSuggester> = Arc::new(|_: &str, _: usize| Vec::new());
    let mut state = spelled(suggester);
    click(&mut state, SPELLING, 0);
    let popup = state.spelling_popup.as_ref().expect("the popover opens");
    assert!(popup.suggestions.is_empty());
    assert!(
        matches!(
            spelling_items(popup).as_slice(),
            [menu::Item::Header(label)] if *label == t!("w11-spell-no-suggestions")
        ),
        "the popover says that there is no suggestion"
    );
}

#[test]
fn stale_range_pick_only_closes() {
    let suggester: Arc<SpellSuggester> = Arc::new(|_: &str, _: usize| vec!["the".to_owned()]);
    let mut state = spelled(suggester);
    click(&mut state, SPELLING, 0);
    // The text moved on under the open popover: "teh" is no longer at 0..3.
    state.editor.set_text("cat teh");
    let _ = state.update(Message::SpellingPick(0));
    assert_eq!(state.editor.text(), "cat teh");
    assert!(state.spelling_popup.is_none());
}

#[test]
fn text_change_closes_spelling_popup() {
    let suggester: Arc<SpellSuggester> = Arc::new(|_: &str, _: usize| vec!["the".to_owned()]);
    let mut state = spelled(suggester);
    click(&mut state, SPELLING, 0);
    assert!(state.spelling_popup.is_some());
    type_text(&mut state, "x");
    assert!(state.spelling_popup.is_none());
}

#[test]
fn other_decoration_click_opens_nothing() {
    let suggester: Arc<SpellSuggester> = Arc::new(|_: &str, _: usize| vec!["the".to_owned()]);
    let mut state = spelled(suggester);
    click(&mut state, PILLS, 0);
    assert!(state.spelling_popup.is_none());
}

/// The source of the Autocorrect mod's decorations.
pub(super) const AUTOCORRECT: &str = extras::autocorrect::SOURCE;

/// An external decoration of the Autocorrect source, a spelling mistake.
pub(super) fn external(id: u64, range: Range<usize>) -> crate::widgets::composer::Decoration {
    crate::widgets::composer::Decoration {
        id,
        range,
        severity: crate::widgets::composer::Severity::Error,
        stroke: crate::widgets::composer::Stroke::Squiggly,
        tooltip: None,
    }
}

#[test]
fn external_decorations_apply_only_to_the_checked_text() {
    let mut state = open();
    state.editor.set_text("teh cat");
    state.set_external_decorations(AUTOCORRECT, "teh cat", vec![external(0, 0..3)]);
    assert_eq!(state.editor.decorations(AUTOCORRECT).len(), 1);
    // The text moved on: the source's decorations are cleared, not shown on the wrong text.
    state.set_external_decorations(AUTOCORRECT, "teh dog", vec![external(0, 0..3)]);
    assert!(state.editor.decorations(AUTOCORRECT).is_empty());
}

#[test]
fn turning_the_native_speller_off_keeps_the_external_decorations() {
    let suggester: Arc<SpellSuggester> = Arc::new(|_: &str, _: usize| vec!["the".to_owned()]);
    let mut state = spelled(suggester);
    state.set_external_decorations(AUTOCORRECT, "teh cat", vec![external(0, 4..7)]);
    state.set_native_spelling(false);
    assert!(state.spelled_ranges().is_empty());
    assert_eq!(state.editor.decorations(AUTOCORRECT).len(), 1);
}

#[test]
fn external_popover_needs_items_and_closes_on_a_text_change() {
    let mut state = open();
    state.editor.set_text("teh cat");
    state.open_external_popover(anchor(), Vec::new());
    assert!(state.external_popup.is_none());
    state.open_external_popover(anchor(), vec![menu::Item::Header("Spelling".to_owned())]);
    assert!(state.external_popup.is_some());
    type_text(&mut state, "x");
    assert!(state.external_popup.is_none());
}

#[test]
fn replace_range_replaces_the_text_and_closes_the_external_popover() {
    let mut state = open();
    state.editor.set_text("teh cat");
    state.open_external_popover(anchor(), vec![menu::Item::Header("Spelling".to_owned())]);
    let _ = state.update(Message::ReplaceRange {
        range: 0..3,
        with: ComposerText("the".to_owned()),
    });
    assert_eq!(state.text(), "the cat");
    assert!(state.external_popup.is_none());
}

#[test]
fn external_message_is_handed_to_the_app() {
    let mut state = open();
    let _ = state.update(Message::External(extras::Message::AskClearLog));
    let intents = state.take_intents();
    assert!(
        intents
            .iter()
            .any(|intent| matches!(intent, Intent::External(extras::Message::AskClearLog)))
    );
}

#[test]
fn autocorrect_decoration_click_asks_the_app_for_its_popover() {
    let mut state = open();
    click(&mut state, AUTOCORRECT, 2);
    let intents = state.take_intents();
    assert!(intents.iter().any(|intent| matches!(
        intent,
        Intent::DecorationClicked { source, id: 2, .. } if *source == AUTOCORRECT
    )));
}

/// Asserts that the text revision moved since `last` (the change made by `path`), and records it.
pub(super) fn revision_moved(state: &State, last: &mut u64, path: &str) {
    assert_ne!(state.text_revision(), *last, "{path} bumps the revision");
    *last = state.text_revision();
}

#[test]
fn text_revision_moves_on_every_path_that_changes_the_text() {
    let mut state = open();
    let mut last = state.text_revision();
    type_text(&mut state, "teh cat");
    revision_moved(&state, &mut last, "typing");
    let _ = state.update(Message::ReplaceRange {
        range: 0..3,
        with: ComposerText("the".to_owned()),
    });
    revision_moved(&state, &mut last, "a replacement");
    let _ = state.edit(&event("$mine", "@me:example.org", "Hi", true));
    revision_moved(&state, &mut last, "an edit");
    let _ = state.update(Message::CancelMode);
    revision_moved(&state, &mut last, "a cancel");
    type_text(&mut state, "draft");
    last = state.text_revision();
    state.set_room(Some(RoomId::from("!other:example.org")));
    revision_moved(&state, &mut last, "a switch");
    type_text(&mut state, "hi");
    last = state.text_revision();
    let _ = state.update(Message::Send);
    revision_moved(&state, &mut last, "a send");
    let request = RequestId::next();
    state.draft_request = Some(request);
    let room = RoomId::from("!other:example.org");
    let _ = state.draft_loaded(request, &room, &None, Some(&new_draft("from draft")));
    revision_moved(&state, &mut last, "a draft load");
}

#[test]
fn a_refused_replace_range_changes_nothing() {
    let mut state = open();
    type_text(&mut state, "teh cat");
    state.set_external_decorations(AUTOCORRECT, "teh cat", vec![external(0, 0..3)]);
    state.open_external_popover(anchor(), vec![menu::Item::Header("Spelling".to_owned())]);
    let revision = state.text_revision();
    // The range runs past the text: the widget refuses it.
    let _ = state.update(Message::ReplaceRange {
        range: 4..99,
        with: ComposerText("x".to_owned()),
    });
    assert_eq!(state.text(), "teh cat");
    assert_eq!(state.text_revision(), revision);
    assert_eq!(state.editor.decorations(AUTOCORRECT).len(), 1);
    assert!(state.external_popup.is_some());
}

#[test]
fn replace_range_clears_the_autocorrect_marks() {
    let mut state = open();
    type_text(&mut state, "teh cat");
    state.set_external_decorations(
        AUTOCORRECT,
        "teh cat",
        vec![external(0, 0..3), external(1, 4..7)],
    );
    let _ = state.update(Message::ReplaceRange {
        range: 0..3,
        with: ComposerText("the".to_owned()),
    });
    assert_eq!(state.text(), "the cat");
    assert!(state.editor.decorations(AUTOCORRECT).is_empty());
}

#[test]
fn a_switch_clears_the_autocorrect_marks_of_the_old_draft() {
    let mut state = open();
    type_text(&mut state, "teh cat");
    state.set_external_decorations(AUTOCORRECT, "teh cat", vec![external(0, 0..3)]);
    state.set_room(Some(RoomId::from("!other:example.org")));
    assert!(state.editor.decorations(AUTOCORRECT).is_empty());
}

#[test]
fn the_replacement_is_redacted_in_debug() {
    let message = Message::ReplaceRange {
        range: 0..3,
        with: ComposerText("secret-word".to_owned()),
    };
    let shown = format!("{message:?}");
    assert!(shown.contains("ReplaceRange"));
    assert!(!shown.contains("secret-word"));
}
