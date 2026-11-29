//! The message subscription dialogs of W10.10b. The matches dialog lists what a subscription
//! found, newest first, each with Jump (opens its room at the message and closes the dialog). The
//! add dialog asks for a word and a look-back in days, opened from a room's menu. Colours, spacing
//! and fonts come from the active tokens.

use crate::theme::fonts::text;
use iced::widget::{column, row};
use iced::{Alignment, Element, Length};
use lattice_core::api::extras::{SUBSCRIPTION_WORD_MAX_CHARS, SubscriptionMatch, SubscriptionWord};

use super::{AddNote, Message, SUBSCRIPTION_MAX_DAYS, State};
use crate::t;
use crate::theme::{self, fonts};
use crate::widgets::button;
use crate::widgets::scroll;
use crate::widgets::text_field::text_field;
use crate::widgets::time::{ClockFormat, full_timestamp, local_zone};

/// Renders the matches of the subscription `id`, as the core answered them, newest first: the
/// failure line when the last read failed, the loading line while the first read is awaited, then
/// one row per match, or the empty line when the read is in and holds none.
pub fn matches_view(state: &State, id: u64) -> Element<'_, Message> {
    let tokens = theme::active();
    let colours = &tokens.colors;
    let mut lines: Vec<Element<'_, Message>> = Vec::new();
    if state.matches_error {
        lines.push(
            text(t!("w10-subs-matches-failed"))
                .size(tokens.font.size_body_md)
                .color(colours.text_critical_primary)
                .into(),
        );
    }
    let room_name = state
        .find_subscription(id)
        .map(|subscription| subscription.room_name.clone());
    let matches = &state.subscription_matches;
    if matches.is_empty() {
        if state.matches_latest.is_some() {
            lines.push(
                text(t!("w10-subs-matches-loading"))
                    .size(tokens.font.size_body_md)
                    .color(colours.text_secondary)
                    .into(),
            );
        } else if !state.matches_error {
            lines.push(
                text(t!("w10-subs-matches-empty"))
                    .size(tokens.font.size_body_md)
                    .color(colours.text_secondary)
                    .into(),
            );
        }
    } else {
        lines.extend(
            matches
                .iter()
                .map(|found| match_row(found, room_name.clone())),
        );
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

/// One match: the sender (bold), the room and the time on one line, the body below, then Jump.
/// The room is the subscription's room name, or the room id when it is not known.
fn match_row<'a>(found: &'a SubscriptionMatch, room_name: Option<String>) -> Element<'a, Message> {
    let tokens = theme::active();
    let colours = &tokens.colors;
    let sender = found
        .sender_name
        .as_deref()
        .unwrap_or_else(|| found.sender.as_str());
    let room = room_name.unwrap_or_else(|| found.room.as_str().to_owned());
    let when = full_timestamp(found.timestamp_ms, &local_zone(), ClockFormat::H24);
    let heading = row![
        text(sender)
            .size(tokens.font.size_body_md)
            .font(fonts::weight(tokens.font.weight_semibold))
            .color(colours.text_primary),
        text(room)
            .size(tokens.font.size_body_sm)
            .color(colours.text_secondary),
        text(when)
            .size(tokens.font.size_body_sm)
            .color(colours.text_secondary),
    ]
    .spacing(tokens.space.x2)
    .align_y(Alignment::Center);
    let body = text(found.body.as_str())
        .size(tokens.font.size_body_md)
        .color(colours.text_primary)
        .width(Length::Fill);
    let jump = button::labelled(
        button::secondary(
            &t!("w10-subs-jump"),
            Some(Message::JumpToMatch(
                found.room.clone(),
                found.event.clone(),
            )),
        ),
        &t!("w10-subs-jump-named", sender = sender),
    );
    column![heading, body, jump]
        .spacing(tokens.space.x2)
        .width(Length::Fill)
        .into()
}

/// Renders the add dialog: the word field, the look-back field with its help line, the note of
/// the last attempt (when it failed or was invalid), and the Subscribe button. Enter in the word
/// field submits too.
pub fn add_view(state: &State) -> Element<'_, Message> {
    let tokens = theme::active();
    let colours = &tokens.colors;
    let word = state.add_word.as_ref().map_or("", |word| word.0.as_str());
    let word_label = t!("w10-subs-word-label");
    let word_placeholder = t!("w10-subs-word-placeholder");
    let days_label = t!("w10-subs-days-label");
    let days_placeholder = t!("w10-subs-days-placeholder");
    let days_help = t!("w10-subs-days-help", max = SUBSCRIPTION_MAX_DAYS);
    let word_field: Element<'_, Message> = text_field(
        Some(word_label.as_str()),
        word,
        word_placeholder.as_str(),
        |value| Message::SubscriptionWordInput(SubscriptionWord(value)),
    )
    .on_submit(Message::SubmitSubscription)
    .into();
    let days_field: Element<'_, Message> = text_field(
        Some(days_label.as_str()),
        &state.add_days,
        days_placeholder.as_str(),
        Message::SubscriptionDaysInput,
    )
    .help(&days_help)
    .into();
    let mut lines: Vec<Element<'_, Message>> = vec![word_field, days_field];
    if let Some(note) = state.add_note {
        let note_text = match note {
            AddNote::InvalidWord => t!("w10-subs-invalid-word", max = SUBSCRIPTION_WORD_MAX_CHARS),
            AddNote::InvalidDays => t!("w10-subs-invalid-days", max = SUBSCRIPTION_MAX_DAYS),
            AddNote::Failed => t!("w10-subs-add-failed"),
        };
        lines.push(
            text(note_text)
                .size(tokens.font.size_body_md)
                .color(colours.text_critical_primary)
                .into(),
        );
    }
    let submit = button::primary(
        &t!("w10-subs-add-submit"),
        Some(Message::SubmitSubscription),
    );
    lines.push(submit.into());
    column(lines)
        .spacing(tokens.space.x4)
        .width(Length::Fill)
        .into()
}
