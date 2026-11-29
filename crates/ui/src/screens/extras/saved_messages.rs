//! The saved messages dialog (W10.9b): the messages the user saved, newest saved first, opened
//! from the Saved messages button of the space bar. A search field filters them on the sender,
//! the room and the body. Each message has Jump (opens its room at the message and closes the
//! dialog) and Remove. A plain column in a scrollable. Colours, spacing and fonts come from the
//! active tokens.

use crate::theme::fonts::text;
use iced::widget::{column, row};
use iced::{Alignment, Element, Length};
use lattice_core::api::extras::SavedMessage;

use super::{Message, State, streamer};
use crate::t;
use crate::theme::{self, fonts};
use crate::widgets::button;
use crate::widgets::scroll;
use crate::widgets::text_field::text_field;
use crate::widgets::time::{ClockFormat, full_timestamp, local_zone};

/// Renders the dialog: the search field, the failure line, then one row per shown message, or
/// the empty line when there is none to show.
pub fn view(state: &State) -> Element<'_, Message> {
    let tokens = theme::active();
    let colours = &tokens.colors;
    let field: Element<'_, Message> = text_field(
        None,
        &state.saved_query,
        &t!("w10-saved-search"),
        Message::SavedSearch,
    )
    .into();
    let mut lines: Vec<Element<'_, Message>> = vec![field];
    if state.saved_error {
        lines.push(
            text(t!("w10-saved-failed"))
                .size(tokens.font.size_body_md)
                .color(colours.text_critical_primary)
                .into(),
        );
    }
    let shown = state.filtered_saved();
    if shown.is_empty() {
        let empty = if state.saved_query.trim().is_empty() {
            t!("w10-saved-empty")
        } else {
            t!("w10-saved-no-match")
        };
        lines.push(
            text(empty)
                .size(tokens.font.size_body_md)
                .color(colours.text_secondary)
                .into(),
        );
    } else {
        lines.extend(shown.into_iter().map(saved_row));
    }
    scroll::vertical(
        column(lines)
            .spacing(tokens.space.x4)
            .padding([0.0, tokens.space.x4])
            .width(Length::Fill),
    )
    .width(Length::Fill)
    .into()
}

/// One saved message: the sender (bold), the room and the time on one line, the body below,
/// then the Jump and Remove buttons. The buttons' spoken labels name the sender.
fn saved_row(saved: &SavedMessage) -> Element<'_, Message> {
    let tokens = theme::active();
    let colours = &tokens.colors;
    let when = full_timestamp(saved.ts_ms, &local_zone(), ClockFormat::H24);
    let heading = row![
        text(streamer::name(&saved.sender_name).into_owned())
            .size(tokens.font.size_body_md)
            .font(fonts::weight(tokens.font.weight_semibold))
            .color(colours.text_primary),
        text(streamer::name(&saved.room_name).into_owned())
            .size(tokens.font.size_body_sm)
            .color(colours.text_secondary),
        text(when)
            .size(tokens.font.size_body_sm)
            .color(colours.text_secondary),
    ]
    .spacing(tokens.space.x2)
    .align_y(Alignment::Center);
    let body = text(streamer::preview(&saved.body).into_owned())
        .size(tokens.font.size_body_md)
        .color(colours.text_primary)
        .width(Length::Fill);
    let jump = button::labelled(
        button::secondary(
            &t!("w10-saved-jump"),
            Some(Message::JumpToSaved(
                saved.room.clone(),
                saved.event.clone(),
            )),
        ),
        &t!(
            "w10-saved-jump-named",
            sender = streamer::name(&saved.sender_name).into_owned()
        ),
    );
    let remove = button::labelled(
        button::secondary(
            &t!("w10-saved-remove"),
            Some(Message::RemoveSavedMessage(
                saved.room.clone(),
                saved.event.clone(),
            )),
        ),
        &t!(
            "w10-saved-remove-named",
            sender = saved.sender_name.as_str()
        ),
    );
    let actions = row![jump, remove].spacing(tokens.space.x2);
    column![heading, body, actions]
        .spacing(tokens.space.x2)
        .width(Length::Fill)
        .into()
}
