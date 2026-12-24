use super::*;
use core_api::extras::{CommandText, CustomCommand};

fn custom_command(id: u64, name: &str, expansion: &str, send_immediately: bool) -> CustomCommand {
    CustomCommand {
        id,
        name: name.to_owned(),
        expansion: CommandText(expansion.to_owned()),
        send_immediately,
    }
}

#[test]
fn custom_command_sends_immediately_with_placeholders() {
    let mut state = open();
    state.set_own_user(Some(UserId::from("@me:example.org")));
    state.set_custom_commands(vec![custom_command(
        1,
        "greet",
        "Hi {args}, welcome to {room} from {me}",
        true,
    )]);
    type_text(&mut state, "/greet Alice");
    send(&mut state);
    let cmds = messages(&mut state);
    assert!(
        matches!(
            cmds.as_slice(),
            [TimelineCmd::SendText { body, .. }]
                if body == "Hi Alice, welcome to !room:example.org from @me:example.org"
        ),
        "{cmds:?}"
    );
    assert!(state.editor.is_empty());
}

#[test]
fn custom_command_insert_mode_replaces_the_text_and_sends_nothing() {
    let mut state = open();
    state.set_own_user(Some(UserId::from("@me:example.org")));
    state.set_custom_commands(vec![custom_command(1, "note", "Note: {args}", false)]);
    type_text(&mut state, "/note buy milk");
    send(&mut state);
    assert!(messages(&mut state).is_empty());
    assert_eq!(state.editor.text(), "Note: buy milk");
}

#[test]
fn builtin_command_wins_over_a_custom_command_of_the_same_name() {
    let mut state = open();
    state.set_custom_commands(vec![custom_command(1, "me", "custom", true)]);
    type_text(&mut state, "/me waves");
    send(&mut state);
    let cmds = messages(&mut state);
    assert!(
        matches!(
            cmds.as_slice(),
            [TimelineCmd::SendText { body, kind: TextKind::Emote, .. }] if body == "waves"
        ),
        "{cmds:?}"
    );
}

#[test]
fn placeholders_inside_args_are_not_expanded() {
    let room = super::room();
    let me = UserId::from("@me:example.org");
    let expanded = super::super::commands::expand(
        "Hi {args} {me} {date}",
        "my {me}",
        &room,
        Some(&me),
        "2026-01-02",
    );
    assert_eq!(expanded, "Hi my {me} @me:example.org 2026-01-02");
}

#[test]
fn autocomplete_offers_custom_commands_with_the_custom_tag() {
    let custom = vec![custom_command(1, "greet", "Hi", true)];
    let items = suggest::commands_with("gre", &custom);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].text, "/greet");
    assert_eq!(items[0].detail, "custom");
    let clash = vec![custom_command(1, "help", "custom", true)];
    let items = suggest::commands_with("help", &clash);
    assert_eq!(items.len(), 1);
    assert!(items[0].detail != items[0].label);
}
