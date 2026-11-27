use super::*;

#[test]
fn the_debug_output_shows_no_theme_text() {
    let state = loaded(&[user(true)]);
    let shown = format!("{state:?}");
    assert!(!shown.contains("Mine"), "{shown}");
    assert!(!shown.contains("#111"), "{shown}");
}

#[test]
fn the_message_debug_shows_no_typed_text() {
    let secret = "secret-typed-text";
    let messages = [
        Message::PasteInput(ThemeText(secret.to_owned())),
        Message::UrlInput(ThemeUrl(secret.to_owned())),
        Message::RenameInput(secret.to_owned()),
        Message::TokenName(0, secret.to_owned()),
        Message::TokenValue(0, secret.to_owned()),
        Message::File(Some(ThemeText(secret.to_owned()))),
    ];
    for message in messages {
        let shown = format!("{message:?}");
        assert!(!shown.contains(secret), "{shown}");
    }
}
