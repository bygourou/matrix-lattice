//! Views of the developer tools dialog (F62b): one function per screen, built from the data of
//! that screen. They hold no state and send nothing: their buttons carry the [`Message`]s that
//! [`super::devtools::State`] handles.

use std::borrow::Cow;

use crate::theme::fonts::text;
use iced::alignment::Vertical;
use iced::widget::{Column, column, row, text_editor};
use iced::{Element, Font, Length};
use lattice_core::api::ErrorKind;
use lattice_core::api::rooms::{AccountDataSource, StateEventSource};

use super::devtools::{
    Form, Load, Lookup, Message, Origin, Phase, RoomEvents, Scope, Sent, Target,
};
use crate::t;
use crate::theme;
use crate::widgets::accessible;
use crate::widgets::button;
use crate::widgets::checkbox::checkbox;
use crate::widgets::copy_button::copy_button;
use crate::widgets::error_text::error_text;
use crate::widgets::scroll;
use crate::widgets::spinner;
use crate::widgets::text_field::text_field;

/// Height of the lists and of the JSON boxes, in logical pixels.
const LIST_HEIGHT: f32 = 300.0;

/// Height of the content editor of the send form, in logical pixels.
const EDITOR_HEIGHT: f32 = 220.0;

/// Side of the spinner shown while a request is awaited, in logical pixels.
const SPINNER_SIZE: f32 = 16.0;

/// The line of a failed request.
fn error_message(kind: &ErrorKind) -> String {
    match kind {
        ErrorKind::Network => t!("w11-devtools-error-network"),
        ErrorKind::Auth => t!("w11-devtools-error-auth"),
        ErrorKind::Forbidden => t!("w11-devtools-error-forbidden"),
        ErrorKind::AccountOpen => t!("auth-error-account-open"),
        ErrorKind::NotFound => t!("w11-devtools-error-not-found"),
        ErrorKind::RateLimited { .. } => t!("w11-devtools-error-rate-limited"),
        ErrorKind::Crypto => t!("w11-devtools-error-crypto"),
        ErrorKind::Other(message) => message.clone(),
    }
}

/// A heading in the body.
fn heading<'a>(label: &str) -> Element<'a, Message> {
    let tokens = theme::active();
    text(label.to_owned())
        .size(tokens.font.size_body_md)
        .color(tokens.colors.text_primary)
        .into()
}

/// A secondary line of the body.
fn secondary<'a>(line: String) -> Element<'a, Message> {
    let tokens = theme::active();
    text(line)
        .size(tokens.font.size_body_sm)
        .color(tokens.colors.text_secondary)
        .into()
}

/// The spinner and the loading line, while an answer is awaited.
fn loading<'a>() -> Element<'a, Message> {
    let tokens = theme::active();
    row![
        spinner::spinner_static(SPINNER_SIZE),
        text(t!("w11-devtools-loading")).color(tokens.colors.text_secondary),
    ]
    .spacing(tokens.space.x2)
    .align_y(Vertical::Center)
    .into()
}

/// The error line of a failed request: selectable, with a Copy button, as in the other dialogs.
fn failure<'a>(kind: &ErrorKind) -> Element<'a, Message> {
    error_text(error_message(kind))
}

/// A rows box that scrolls, at the list height.
fn list<'a>(rows: Column<'a, Message>) -> Element<'a, Message> {
    scroll::vertical(rows)
        .width(Length::Fill)
        .height(Length::Fixed(LIST_HEIGHT))
        .into()
}

/// The four entries of the dialog.
pub(super) fn home<'a>() -> Element<'a, Message> {
    let tokens = theme::active();
    column![
        button::secondary(
            &t!("w11-devtools-explore-room-state"),
            Some(Message::ExploreRoomState)
        ),
        button::secondary(
            &t!("w11-devtools-send-timeline-event"),
            Some(Message::OpenTimelineForm)
        ),
        button::secondary(
            &t!("w11-devtools-explore-room-account-data"),
            Some(Message::ExploreAccountData(Scope::Room))
        ),
        button::secondary(
            &t!("w11-devtools-explore-account-data"),
            Some(Message::ExploreAccountData(Scope::Global))
        ),
    ]
    .spacing(tokens.space.x2)
    .into()
}

/// Level 1: the event types with their counts, or the state of the request.
pub(super) fn room_state_view(load: &Load<RoomEvents>) -> Element<'_, Message> {
    let tokens = theme::active();
    match load {
        Load::Loading => loading(),
        Load::Failed(kind) => failure(kind),
        Load::Ready(room) if room.events.is_empty() => secondary(t!("w11-devtools-state-empty")),
        Load::Ready(room) => {
            let mut rows = Column::new().spacing(tokens.space.x1).width(Length::Fill);
            for (event_type, count) in &room.types {
                rows = rows.push(button::tertiary(
                    &t!(
                        "w11-devtools-type-count",
                        event_type = event_type.as_str(),
                        count = *count
                    ),
                    Some(Message::PickType(event_type.clone())),
                ));
            }
            column![
                list(rows),
                button::secondary(
                    &t!("w11-devtools-send-state-event"),
                    Some(Message::OpenStateForm)
                ),
            ]
            .spacing(tokens.space.x3)
            .into()
        }
    }
}

/// Level 2: the state keys of one event type; the empty key is named.
pub(super) fn state_keys_view<'a>(
    event_type: &str,
    events: &'a [StateEventSource],
) -> Element<'a, Message> {
    let tokens = theme::active();
    let mut rows = Column::new().spacing(tokens.space.x1).width(Length::Fill);
    for event in events {
        let label: Cow<'_, str> = if event.state_key.is_empty() {
            Cow::Owned(t!("w11-devtools-empty-key"))
        } else {
            Cow::Borrowed(&event.state_key)
        };
        rows = rows.push(button::tertiary(
            &label,
            Some(Message::PickKey(event.state_key.clone())),
        ));
    }
    column![heading(event_type), list(rows)]
        .spacing(tokens.space.x2)
        .into()
}

/// Level 3: the JSON, with Copy and Edit.
pub(super) fn json_view<'a>(origin: &Origin, json: &'a str) -> Element<'a, Message> {
    let tokens = theme::active();
    let title = match origin {
        Origin::State { event_type, .. } | Origin::Account { event_type, .. } => event_type,
    };
    let body = accessible::labelled(
        scroll::vertical(
            text(json)
                .font(Font::MONOSPACE)
                .size(tokens.font.size_root)
                .color(tokens.colors.text_primary),
        )
        .width(Length::Fill)
        .height(Length::Fixed(LIST_HEIGHT)),
        &t!("w11-devtools-json-label"),
    );
    column![
        heading(title),
        body,
        row![
            copy_button(json.to_owned()),
            button::secondary(&t!("w11-devtools-edit"), Some(Message::EditJson)),
        ]
        .spacing(tokens.space.x2),
    ]
    .spacing(tokens.space.x2)
    .into()
}

/// The send form: the type, the state key for a state event, the content, and the outcome.
pub(super) fn form_view(form: &Form) -> Element<'_, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let sending = matches!(form.phase, Phase::Sending);
    let is_state = form.target == Target::State;
    let title = match form.target {
        Target::Timeline => t!("w11-devtools-send-timeline-event"),
        Target::State => t!("w11-devtools-send-state-event"),
        Target::Account(_) => t!("w11-devtools-send-account-data"),
    };

    let mut fields = Column::new().spacing(tokens.space.x3).width(Length::Fill);
    fields = fields.push(Element::from(text_field(
        Some(&t!("w11-devtools-event-type")),
        &form.event_type,
        &t!("w11-devtools-type-placeholder"),
        Message::FormTypeChanged,
    )));
    if !matches!(form.target, Target::Account(_)) {
        let toggle = (!sending).then_some(|_: bool| Message::FormToggleState);
        fields = fields.push(checkbox(
            t!("w11-devtools-form-state-event"),
            is_state,
            toggle,
        ));
    }
    if is_state {
        fields = fields.push(Element::from(text_field(
            Some(&t!("w11-devtools-state-key")),
            &form.state_key,
            "",
            Message::FormKeyChanged,
        )));
    }
    fields = fields.push(secondary(t!("w11-devtools-event-content")));
    fields = fields.push(accessible::labelled(
        text_editor(&form.content)
            .on_action(Message::FormEdit)
            .font(Font::MONOSPACE)
            .height(Length::Fixed(EDITOR_HEIGHT)),
        &t!("w11-devtools-event-content"),
    ));

    let status: Option<Element<'_, Message>> = match &form.phase {
        Phase::Idle => None,
        Phase::Sending => Some(loading()),
        Phase::Sent(Sent::Event(event_id)) => Some(
            column![
                text(t!("w11-devtools-event-sent")).color(colors.text_primary),
                secondary(t!("w11-devtools-event-id", id = event_id.as_str())),
            ]
            .spacing(tokens.space.x1)
            .into(),
        ),
        Phase::Sent(Sent::Saved) => Some(
            text(t!("w11-devtools-saved"))
                .color(colors.text_primary)
                .into(),
        ),
        Phase::Failed(kind) => Some(failure(kind)),
    };

    let send = button::primary(
        &t!("w11-devtools-send"),
        (!sending && !form.event_type.trim().is_empty()).then_some(Message::Send),
    );
    let mut body = column![heading(&title), fields].spacing(tokens.space.x3);
    if let Some(status) = status {
        body = body.push(status);
    }
    body.push(send).into()
}

/// The account data types of a scope, the lookup of one type, and the send form.
pub(super) fn account_view<'a>(
    scope: Scope,
    entries: &'a Load<Vec<AccountDataSource>>,
    lookup: &'a Lookup,
    lookup_type: &'a str,
) -> Element<'a, Message> {
    let tokens = theme::active();
    let title = match scope {
        Scope::Room => t!("w11-devtools-explore-room-account-data"),
        Scope::Global => t!("w11-devtools-explore-account-data"),
    };
    let ready = matches!(entries, Load::Ready(_));
    let list_view = match entries {
        Load::Loading => loading(),
        Load::Failed(kind) => failure(kind),
        Load::Ready(entries) if entries.is_empty() => secondary(t!("w11-devtools-account-empty")),
        Load::Ready(entries) => {
            let mut rows = Column::new().spacing(tokens.space.x1).width(Length::Fill);
            for entry in entries {
                rows = rows.push(button::tertiary(
                    &entry.event_type,
                    Some(Message::PickAccountType(entry.event_type.clone())),
                ));
            }
            list(rows)
        }
    };
    let looking = matches!(lookup, Lookup::Loading);
    // A request in flight holds the navigation (see `devtools::State::update`): no form meanwhile.
    let busy = matches!(entries, Load::Loading) || looking;
    let lookup_status: Option<Element<'_, Message>> = match lookup {
        Lookup::Idle => None,
        Lookup::Loading => Some(loading()),
        Lookup::Absent => Some(secondary(t!("w11-devtools-lookup-absent"))),
        Lookup::Failed(kind) => Some(failure(kind)),
    };
    let look_up = button::secondary(
        &t!("w11-devtools-lookup"),
        (ready && !looking && !lookup_type.trim().is_empty()).then_some(Message::LookUp),
    );

    let mut body = column![
        heading(&title),
        list_view,
        Element::from(text_field(
            Some(&t!("w11-devtools-event-type")),
            lookup_type,
            &t!("w11-devtools-type-placeholder"),
            Message::LookupTypeChanged,
        )),
        look_up,
    ]
    .spacing(tokens.space.x3);
    if let Some(status) = lookup_status {
        body = body.push(status);
    }
    body.push(button::secondary(
        &t!("w11-devtools-send-account-data"),
        (!busy).then_some(Message::OpenAccountForm(scope)),
    ))
    .into()
}
