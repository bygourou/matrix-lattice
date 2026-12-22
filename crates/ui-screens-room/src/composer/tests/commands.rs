use super::*;

use crate::screens::composer::commands::request_of;

use crate::screens::composer::suggest::COMMANDS;

/// What a send of `/name hi` does in the plain or the rich editor. `literal` is a message whose
/// text is the command itself; `ran` is a command or an intent other than the send's own.
#[derive(Debug, PartialEq)]
struct Outcome {
    refused: bool,
    literal: bool,
    sent: bool,
    ran: bool,
}

/// Opens the composer in the given mode, types `text`, sends it, and reports what happened.
fn send_in(rich: bool, text: &str) -> (State, Vec<Command>, Vec<Intent>) {
    let mut state = open();
    if rich {
        let _ = state.update(Message::ToggleRich);
    }
    type_text(&mut state, text);
    send(&mut state);
    let outbox = state.take_outbox();
    let intents = other_intents(&mut state);
    (state, outbox, intents)
}

/// The outcome of `/name hi` in the given mode.
fn outcome(name: &str, rich: bool) -> Outcome {
    let (state, outbox, intents) = send_in(rich, &format!("/{name} hi"));
    let texts: Vec<&str> = outbox
        .iter()
        .filter_map(|cmd| match cmd {
            Command::Timeline(TimelineCmd::SendText { body, .. }) => Some(body.as_str()),
            _ => None,
        })
        .collect();
    let ran = outbox.iter().any(|cmd| {
        !matches!(
            cmd,
            Command::Timeline(
                TimelineCmd::SendText { .. }
                    | TimelineCmd::SetTyping { .. }
                    | TimelineCmd::SaveDraft { .. }
                    | TimelineCmd::LoadDraft { .. }
                    | TimelineCmd::GetImagePacks { .. }
            )
        )
    }) || !intents.is_empty();
    Outcome {
        refused: state.command_error.is_some(),
        literal: texts
            .iter()
            .any(|body| body.starts_with(&format!("/{name}"))),
        sent: !texts.is_empty(),
        ran,
    }
}

#[test]
fn every_listed_command_runs_in_both_editor_modes() {
    for name in COMMANDS {
        let plain = outcome(name, false);
        let rich = outcome(name, true);
        assert!(
            !plain.literal,
            "/{name} is sent as text in the plain editor"
        );
        assert!(!rich.literal, "/{name} is sent as text in the rich editor");
        assert_eq!(rich, plain, "/{name} differs between the two editors");
    }
}

#[test]
fn spoiler_command_sends_a_spoiler_in_both_modes() {
    for rich in [false, true] {
        let (_, outbox, _) = send_in(rich, "/spoiler secret");
        let bodies: Vec<(&str, TextFormat)> = outbox
            .iter()
            .filter_map(|cmd| match cmd {
                Command::Timeline(TimelineCmd::SendText { body, format, .. }) => {
                    Some((body.as_str(), *format))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            bodies,
            vec![("<span data-mx-spoiler>secret</span>", TextFormat::Html)],
            "rich: {rich}"
        );
    }
}

/// The trailing space closes the command popup, so Enter sends instead of accepting the row (as
/// `/help ` does in the plain editor).
#[test]
fn devtools_command_opens_the_devtools_in_both_modes() {
    for rich in [false, true] {
        let (_, _, intents) = send_in(rich, "/devtools ");
        assert!(
            intents
                .iter()
                .any(|intent| matches!(intent, Intent::ShowDevtools(r) if *r == room())),
            "rich: {rich}: {intents:?}"
        );
    }
}

#[test]
fn unknown_command_is_refused_in_rich_mode_too() {
    let (state, outbox, _) = send_in(true, "/frobnicate now");
    assert!(outbox.is_empty(), "{outbox:?}");
    assert_eq!(state.editor.plain_text(), "/frobnicate now");
    assert_eq!(
        state.command_error,
        Some(CommandError::Unknown("frobnicate".to_owned()))
    );
}

/// Each slash command that runs, with the refusal the core answers and the toast it must show.
#[test]
fn a_refused_command_toasts_the_answer_for_each_command() {
    let cases = [
        "/part",
        "/join !lab:example.org",
        "/kick @bob:example.org",
        "/ban @bob:example.org",
        "/unban @bob:example.org",
        "/op @bob:example.org 50",
        "/deop @bob:example.org",
        "/nick Bob",
        "/myroomnick Bob",
        "/topic Hello",
        "/roomname Lab",
        "/ignore @bob:example.org",
        "/unignore @bob:example.org",
        "/converttodm",
        "/converttoroom",
    ];
    for text in cases {
        let mut state = open();
        // The space closes the suggestions, which a bare command name would leave open.
        type_text(&mut state, &format!("{text} "));
        send(&mut state);
        let request = state
            .take_outbox()
            .iter()
            .find_map(request_of)
            .unwrap_or_else(|| panic!("{text} sends no request"));
        let _ = other_intents(&mut state);

        let refusal = ErrorKind::Other("M_FORBIDDEN: You don't have permission".to_owned());
        let _ = state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: refusal,
        });
        let toasts: Vec<String> = other_intents(&mut state)
            .into_iter()
            .filter_map(|intent| match intent {
                Intent::Notify(text) => Some(text),
                _ => None,
            })
            .collect();
        assert_eq!(
            toasts,
            vec!["Command failed: M_FORBIDDEN: You don't have permission".to_owned()],
            "{text}"
        );

        let _ = state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::NotFound,
        });
        assert!(
            !other_intents(&mut state)
                .iter()
                .any(|intent| matches!(intent, Intent::Notify(_))),
            "{text} answered twice"
        );
    }
}
