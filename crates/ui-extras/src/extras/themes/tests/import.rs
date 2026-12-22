use super::super::update::read_text;
use super::*;

#[test]
fn an_import_reports_the_unknown_tokens_it_ignores() {
    let json = r##"{"id":"x","name":"Pasted","overrides":[{"token":"cpd-color-bg-canvas-default","value":"#111"},{"token":"cpd-color-nope","value":"#111"}]}"##;
    let mut state = loaded(&[]);
    state.update(Message::PasteInput(ThemeText(json.to_owned())));
    state.update(Message::ImportPaste);
    assert!(matches!(
        state.import.note,
        Some(ImportNote::Ignored {
            count: 1,
            css: false
        })
    ));
}

#[test]
fn a_css_import_is_flagged_for_the_css_note() {
    let css = "/* @name Warm */\n:root { --cpd-color-bg-canvas-default: #123; }";
    let mut state = loaded(&[]);
    state.update(Message::PasteInput(ThemeText(css.to_owned())));
    state.update(Message::ImportPaste);
    assert!(matches!(
        state.import.note,
        Some(ImportNote::Ignored { css: true, .. })
    ));
}

#[test]
fn a_css_paste_is_read_as_a_theme() {
    let css = "/* @name Warm */\n:root { --cpd-color-bg-canvas-default: #123; }";
    let (json, theme) = read_text(css).expect("a CSS theme");
    assert!(!json.is_empty());
    assert_eq!(theme.name, "Warm");
}

#[test]
fn import_reads_element_json() {
    let text = r##"{"name":"Element Dark","is_dark":true,"colors":{"accent-color":"#f00"},"compound":{"--cpd-color-bg-canvas-default":"#111","--cpd-color-nope":"#000"}}"##;
    let (json, theme) = read_text(text).expect("an Element theme");
    assert_eq!(theme.name, "Element Dark");
    assert_eq!(custom::unknown_tokens(&theme), vec!["cpd-color-nope"]);
    assert!(
        theme
            .overrides
            .iter()
            .any(|part| { part.token == "cpd-color-bg-canvas-default" && part.value == "#111" })
    );
    assert_eq!(custom::from_json(&json).expect("our format"), theme);
}

#[test]
fn a_text_that_is_not_a_theme_is_refused() {
    assert_eq!(read_text("hello"), Err(ImportNote::Invalid));
    let big = " ".repeat(THEME_MAX_BYTES + 1);
    assert_eq!(read_text(&big), Err(ImportNote::TooLarge));
}
