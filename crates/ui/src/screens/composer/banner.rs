//! The banner over the composer while it replies to or edits a message.

use iced::widget::{Column, Row, column, container, row};
use iced::{Alignment, Element, Length, Padding};

use super::{BOX_BORDER, Message, Mode};
use crate::app;
use crate::screens::extras::streamer;
use crate::t;
use crate::theme;
use crate::widgets::button;
use crate::widgets::icon::{self, Icon};
use crate::widgets::rich_text::emoji;
use crate::widgets::tooltip::Position;

/// The size of the close icon.
const CLOSE_SIZE: f32 = 16.0;

/// The message of the Save button of an edit: a send, which the composer takes as the edit's
/// submit. `None` (a disabled button) when there is nothing to save.
fn save_message(can_save: bool) -> Option<app::Message> {
    can_save.then_some(app::Message::Composer(Message::Send))
}

/// The banner for `mode`, or `None` for a new message. An edit has Cancel and Save buttons, Save
/// enabled only with `can_save`; a reply has the close icon.
pub fn view(mode: &Mode, can_save: bool) -> Option<Element<'_, app::Message>> {
    let (title, excerpt) = match mode {
        Mode::Normal => return None,
        Mode::Reply {
            sender, excerpt, ..
        } => (
            t!(
                "w6-composer-replying-to",
                name = streamer::name(sender.as_str()).into_owned()
            ),
            Some(excerpt.as_str()),
        ),
        Mode::Edit { .. } => (t!("w6-composer-editing"), None),
    };

    let tokens = theme::active();
    let colors = &tokens.colors;
    let cancel_message = Some(app::Message::Composer(Message::CancelMode));
    let trailing: Element<'_, app::Message> = match mode {
        Mode::Edit { .. } => {
            let cancel = button::secondary(&t!("w6-composer-cancel"), cancel_message);
            let save = button::primary(&t!("w11-composer-save"), save_message(can_save));
            row![cancel, save]
                .spacing(tokens.space.x2)
                .align_y(Alignment::Center)
                .into()
        }
        _ => icon::icon_button_labelled_at(
            Icon::Close,
            CLOSE_SIZE,
            cancel_message,
            &t!("w11-a11y-cancel-reply"),
            Position::Top,
        ),
    };

    let mut labels: Column<'_, app::Message> = column![
        emoji::text(&title)
            .size(tokens.font.size_root)
            .color(colors.text_primary),
    ]
    .spacing(tokens.space.x1)
    .width(Length::Fill);
    if let Some(excerpt) = excerpt.filter(|excerpt| !excerpt.is_empty()) {
        labels = labels.push(
            emoji::text(&streamer::preview(excerpt))
                .size(tokens.font.size_root)
                .color(colors.text_secondary),
        );
    }

    // The labels fill the line, so the close button sits at its right edge. The left inset is
    // the editor's text inset (its padding and the box border), so the banner text and the typed
    // text start on one edge.
    let line: Row<'_, app::Message> = row![labels, trailing]
        .spacing(tokens.space.x2)
        .align_y(Alignment::Center);
    Some(
        container(line)
            .width(Length::Fill)
            .padding(Padding {
                top: tokens.space.x2,
                right: tokens.space.x1,
                bottom: tokens.space.x2,
                left: tokens.space.x3 + BOX_BORDER,
            })
            .into(),
    )
}

/// The banner of a room with scheduled messages: "N scheduled", pressed to open the list. It sits
/// over the composer, with the same inset as the reply banner.
pub fn scheduled_view<'a>(count: usize) -> Element<'a, app::Message> {
    let tokens = theme::active();
    let line = button::link(
        &t!("w16-scheduled-banner", count = count.to_string()),
        Some(app::Message::Composer(Message::OpenScheduled)),
    );
    container(line)
        .width(Length::Fill)
        .padding(Padding {
            top: tokens.space.x1,
            right: tokens.space.x1,
            bottom: tokens.space.x1,
            left: tokens.space.x3 + BOX_BORDER,
        })
        .into()
}

#[cfg(test)]
mod tests {
    use lattice_core::api::EventId;
    use lattice_core::api::timeline::EventKey;

    use super::*;

    #[test]
    fn save_sends_only_when_there_is_something_to_save() {
        assert!(matches!(
            save_message(true),
            Some(app::Message::Composer(Message::Send))
        ));
        assert!(save_message(false).is_none());
    }

    #[test]
    fn the_banner_is_for_replies_and_edits_only() {
        let normal = Mode::Normal;
        assert!(view(&normal, true).is_none());
        let edit = Mode::Edit {
            key: EventKey::Remote(EventId::from("$edited")),
        };
        assert!(view(&edit, false).is_some());
        assert!(view(&edit, true).is_some());
    }
}
