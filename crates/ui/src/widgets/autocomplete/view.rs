//! The autocomplete list (W5 5.8): a panel under a heading for the kind (People, Rooms, Emoji,
//! Commands), showing a window of at most [`MAX_ROWS`](super::MAX_ROWS) rows; the mouse wheel and
//! the keys move the window. A row shows its leading element (an avatar, an emoji), its label and
//! its detail. The chosen row is filled with the selection token. With no rows, the panel says "No
//! results" once the answer came in. The panel is 320 px wide and is drawn in the flow: the app
//! places it where it needs it. Colours and sizes come from the tokens passed in.

use std::sync::Arc;

use crate::theme::fonts::text;
use iced::mouse;
use iced::widget::button::Status;
use iced::widget::{Column, Row, button, container, mouse_area};
use iced::{Alignment, Border, Element, Length, Padding};

use super::{Item, Kind, Leading, Message, State};
use crate::screens::extras::streamer;
use crate::t;
use crate::theme::Tokens;
use crate::widgets::avatar::Avatar;
use crate::widgets::menu::row_style;

/// Width of the panel, in px.
pub const WIDTH: f32 = 320.0;

/// Size of the avatar in a row, in px.
const AVATAR_PX: f32 = 24.0;

/// Width of the border, in px.
const BORDER_WIDTH: f32 = 1.0;

/// Renders the popup of `state` with `tokens`. Empty when the popup is closed.
pub fn view(state: &State, tokens: Arc<Tokens>) -> Element<'_, Message> {
    let Some(trigger) = state.trigger() else {
        return Column::new().into();
    };
    let colours = &tokens.colors;
    let mut list = Column::new().spacing(tokens.space.x1).push(
        text(heading(trigger.kind))
            .size(tokens.font.size_body_sm)
            .color(colours.text_secondary),
    );
    if state.items().is_empty() {
        if state.answered {
            list = list.push(
                text(t!("w5-autocomplete-no-results"))
                    .size(tokens.font.size_body_md)
                    .color(colours.text_secondary),
            );
        }
    } else {
        for index in state.visible() {
            let item = &state.items()[index];
            let selected = index == state.selected();
            let row = container(row_button(index, item, selected, &tokens))
                .width(Length::Fill)
                .id(row_id(index));
            list = list.push(row);
        }
    }
    let list = mouse_area(list).on_scroll(wheel_message);

    let background = colours.bg_canvas_default;
    let border = colours.border_interactive_secondary;
    let ink = colours.text_primary;
    let radius = tokens.radius.md;
    container(list)
        .padding(tokens.space.x1)
        .width(Length::Fixed(WIDTH))
        .style(move |_| container::Style {
            background: Some(background.into()),
            text_color: Some(ink),
            border: Border {
                color: border,
                width: BORDER_WIDTH,
                radius: radius.into(),
            },
            ..container::Style::default()
        })
        .into()
}

/// What a wheel event does to the window. A line delta moves it one row per notch, up for a
/// scroll up; a pixel delta is passed on in px, so that a touchpad moves it a row at a time.
fn wheel_message(delta: mouse::ScrollDelta) -> Message {
    match delta {
        mouse::ScrollDelta::Lines { y, .. } => {
            let rows = if y > 0.0 {
                -1
            } else if y < 0.0 {
                1
            } else {
                0
            };
            Message::ScrollBy(rows)
        }
        mouse::ScrollDelta::Pixels { y, .. } => Message::ScrollPixels(-y),
    }
}

/// The heading of the list for `kind`.
fn heading(kind: Kind) -> String {
    match kind {
        Kind::User => t!("w5-autocomplete-header-users"),
        Kind::Room => t!("w5-autocomplete-header-rooms"),
        Kind::Emoji => t!("w5-autocomplete-header-emoji"),
        Kind::Command => t!("w5-autocomplete-header-commands"),
    }
}

/// The id of the container of row `index`, for tests.
pub fn row_id(index: usize) -> iced::widget::Id {
    iced::widget::Id::from(format!("autocomplete.row.{index}"))
}

/// The label and the detail of `item` as they are shown. A user or a room row has a name and an
/// ID: both are masked in streamer mode. The inserted text is not shown, so it is not masked.
fn shown_texts(item: &Item) -> (String, String) {
    if matches!(item.leading, Leading::Avatar { .. }) {
        (
            streamer::name(&item.label).into_owned(),
            streamer::name(&item.detail).into_owned(),
        )
    } else {
        (item.label.clone(), item.detail.clone())
    }
}

/// One row: a button that chooses `index`, filled when it is `selected`.
fn row_button<'a>(
    index: usize,
    item: &'a Item,
    selected: bool,
    tokens: &Arc<Tokens>,
) -> Element<'a, Message> {
    let colours = &tokens.colors;
    let mut content = Row::new()
        .spacing(tokens.space.x2)
        .align_y(Alignment::Center);
    match &item.leading {
        Leading::None => {}
        Leading::Glyph(glyph) => {
            content = content.push(text(glyph.as_str()).size(tokens.font.size_body_lg));
        }
        Leading::Avatar { id, name, mxc } => {
            content = content.push(
                Avatar::new(id, name.as_deref())
                    .mxc(mxc.as_ref())
                    .size(AVATAR_PX)
                    .view(),
            );
        }
    }
    let (label, detail) = shown_texts(item);
    let mut lines = Column::new().push(
        text(label)
            .size(tokens.font.size_body_md)
            .color(colours.text_primary),
    );
    if !item.detail.is_empty() {
        lines = lines.push(
            text(detail)
                .size(tokens.font.size_body_sm)
                .color(colours.text_secondary),
        );
    }
    content = content.push(lines);

    let fill = colours.bg_accent_selected;
    let style_tokens = Arc::clone(tokens);
    button(content)
        .on_press(Message::Pick(index))
        .width(Length::Fill)
        .padding(Padding::from([tokens.space.x1, tokens.space.x2]))
        .style(move |_, status: Status| {
            let mut style = row_style(&style_tokens, status, false);
            if selected {
                style.background = Some(fill.into());
            }
            style
        })
        .into()
}

#[cfg(test)]
mod tests {
    use iced_test::selector;

    use super::*;

    fn open(items: Vec<Item>) -> State {
        let mut state = State::default();
        state.on_text("@a", 2);
        let _ = state.take_outbox();
        state.set_suggestions(super::super::Suggestions {
            kind: Kind::User,
            query: "a".to_owned(),
            items,
        });
        state
    }

    #[test]
    fn a_click_on_a_row_picks_its_index() {
        let state = open(vec![
            Item::new("@alice:x", "alice"),
            Item::new("@alfred:x", "alfred"),
        ]);
        let messages: Vec<Message> = {
            let mut sim = iced_test::simulator(view(&state, Arc::new(Tokens::light())));
            let _ = sim
                .click(selector::id(row_id(1)))
                .expect("the second row is found");
            sim.into_messages().collect()
        };
        assert!(messages.contains(&Message::Pick(1)), "{messages:?}");
    }

    #[test]
    fn only_the_window_of_rows_is_drawn() {
        let items = (0..12)
            .map(|i| Item::new(format!("/cmd{i}"), format!("cmd{i}")))
            .collect();
        let mut state = State::default();
        state.on_text("/", 1);
        let _ = state.take_outbox();
        state.set_suggestions(super::super::Suggestions {
            kind: Kind::Command,
            query: String::new(),
            items,
        });
        let mut sim = iced_test::simulator(view(&state, Arc::new(Tokens::light())));
        let rows = super::super::MAX_ROWS;
        assert!(sim.find(selector::id(row_id(rows - 1))).is_ok());
        assert!(sim.find(selector::id(row_id(rows))).is_err());
    }

    #[test]
    fn streamer_mode_masks_the_names_of_user_rows_only() {
        let user = Item::new("@alice:x", "alice")
            .with_detail("@alice:x")
            .with_leading(Leading::Avatar {
                id: "@alice:x".to_owned(),
                name: Some("alice".to_owned()),
                mxc: None,
            });
        let emoji = Item::new(":smile:", ":smile:").with_detail("smile");
        crate::widgets::avatar::set_streamer_mode(true);
        let masked = shown_texts(&user);
        let glyph = shown_texts(&emoji);
        crate::widgets::avatar::set_streamer_mode(false);
        assert_eq!(
            masked,
            (streamer::MASK.to_owned(), streamer::MASK.to_owned())
        );
        assert_eq!(glyph, (":smile:".to_owned(), "smile".to_owned()));
        assert_eq!(
            shown_texts(&user),
            ("alice".to_owned(), "@alice:x".to_owned())
        );
    }

    #[test]
    fn a_closed_popup_draws_no_row() {
        let state = State::default();
        let mut sim = iced_test::simulator(view(&state, Arc::new(Tokens::light())));
        assert!(
            sim.find(selector::id(row_id(0))).is_err(),
            "a closed popup has no first row"
        );
        let messages: Vec<Message> = sim.into_messages().collect();
        assert!(messages.is_empty(), "{messages:?}");
    }

    #[test]
    fn an_open_popup_without_rows_draws_no_row() {
        let state = open(Vec::new());
        let mut sim = iced_test::simulator(view(&state, Arc::new(Tokens::light())));
        assert!(sim.find(selector::id(row_id(0))).is_err());
    }
}
