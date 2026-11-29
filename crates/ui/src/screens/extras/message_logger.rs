//! The Message logger settings page (W10.8b): the limits of the message log (the messages it
//! keeps, and the characters kept per body), each in a field applied on Enter or by Apply, and
//! Clear log, which needs a second press. Shown only while the MessageLogger feature is on. A
//! plain column in a scrollable. Colours and sizes come from the active tokens.

use crate::theme::fonts::text;
use iced::widget::{column, row};
use iced::{Element, Length};

use lattice_core::api::extras::{LOGGER_LIMIT_MAX, LOGGER_LIMIT_MIN};

use super::{LimitNote, Message, State};
use crate::t;
use crate::theme::Tokens;
use crate::widgets::button;
use crate::widgets::scroll;
use crate::widgets::text_field::text_field;

/// Renders the page: the intro, the two limit fields, the note on the last apply, the failure
/// lines, Apply, then Clear log (which becomes Confirm clear once chosen).
pub fn view<'a>(state: &State, tokens: &Tokens) -> Element<'a, Message> {
    let colours = &tokens.colors;
    let range = t!(
        "w10-logger-range",
        min = LOGGER_LIMIT_MIN.to_string(),
        max = LOGGER_LIMIT_MAX.to_string()
    );
    let mut lines: Vec<Element<'a, Message>> = vec![
        text(t!("w10-logger-intro"))
            .size(tokens.font.size_body_md)
            .color(colours.text_secondary)
            .into(),
        limit_field(
            &t!("w10-logger-entries"),
            &state.entries_input,
            &range,
            Message::LoggerEntriesInput,
        ),
        limit_field(
            &t!("w10-logger-body"),
            &state.body_input,
            &range,
            Message::LoggerBodyInput,
        ),
    ];
    match state.limit_note {
        Some(LimitNote::Invalid) => lines.push(
            text(t!("w10-logger-invalid"))
                .size(tokens.font.size_body_md)
                .color(colours.text_critical_primary)
                .into(),
        ),
        Some(LimitNote::Clamped) => lines.push(
            text(t!(
                "w10-logger-clamped",
                min = LOGGER_LIMIT_MIN.to_string(),
                max = LOGGER_LIMIT_MAX.to_string()
            ))
            .size(tokens.font.size_body_md)
            .color(colours.text_secondary)
            .into(),
        ),
        None => {}
    }
    if state.limits_error {
        lines.push(
            text(t!("w10-logger-failed"))
                .size(tokens.font.size_body_md)
                .color(colours.text_critical_primary)
                .into(),
        );
    }
    let apply = t!("w10-logger-apply");
    lines.push(button::labelled(
        button::primary(&apply, Some(Message::ApplyLoggerLimits)),
        &apply,
    ));

    lines.push(
        text(t!("w10-logger-clear-help"))
            .size(tokens.font.size_body_sm)
            .color(colours.text_secondary)
            .into(),
    );
    if state.clear_failed {
        lines.push(
            text(t!("w10-logger-clear-failed"))
                .size(tokens.font.size_body_md)
                .color(colours.text_critical_primary)
                .into(),
        );
    }
    if state.deleted_error {
        lines.push(
            text(t!("w10-logger-update-failed"))
                .size(tokens.font.size_body_md)
                .color(colours.text_critical_primary)
                .into(),
        );
    }
    lines.push(clear_button(state, tokens));

    scroll::vertical(
        column(lines)
            .spacing(tokens.space.x4)
            .padding([0.0, tokens.space.x4])
            .width(Length::Fill),
    )
    .width(Length::Fill)
    .into()
}

/// One limit field: its label above, the range under it, and Enter applies the limits.
fn limit_field<'a>(
    label: &str,
    value: &str,
    help: &str,
    on_input: fn(String) -> Message,
) -> Element<'a, Message> {
    text_field(Some(label), value, label, on_input)
        .help(help)
        .on_submit(Message::ApplyLoggerLimits)
        .into()
}

/// Clear log. The first press asks for the second one, which empties the log; Cancel keeps the
/// log and goes back to Clear log.
fn clear_button<'a>(state: &State, tokens: &Tokens) -> Element<'a, Message> {
    if state.clear_confirming {
        let confirm = t!("w10-logger-confirm-clear");
        let cancel = t!("w11-logger-cancel-clear");
        row![
            button::labelled(
                button::destructive_primary(&confirm, Some(Message::ConfirmClearLog)),
                &confirm,
            ),
            button::labelled(
                button::secondary(&cancel, Some(Message::CancelClearLog)),
                &cancel,
            ),
        ]
        .spacing(tokens.space.x2)
        .into()
    } else {
        let clear = t!("w10-logger-clear");
        button::labelled(
            button::destructive_secondary(&clear, Some(Message::AskClearLog)),
            &clear,
        )
    }
}
