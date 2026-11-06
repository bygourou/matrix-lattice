//! Composer view (W5.6a, W5.6b). The editor is one line high when empty and grows with its text
//! up to [`MAX_LINES`] lines, then scrolls. Above it, the attachments as chips: a thumbnail for
//! an image, an icon and the name for a file, with a × to remove them. Below it, the format
//! toggle. Colours, spacing and sizes come from the tokens passed in; the border and the
//! background follow the editor's state, as in the text field.
//!
//! Gap: the editor has no accessible label. The placeholder is drawn text, not a label for
//! assistive technology; that is 5.13.

use std::sync::Arc;

use iced::advanced::text::LineHeight;
use iced::widget::text_editor::{self, Status};
use iced::widget::{Column, container, image, row, text, text_input};
use iced::{Alignment, Border, ContentFit, Element, Length, Padding, Pixels};
use lattice_core::api::timeline::TextFormat;

use super::attachments::{AttachmentKind, Chip, MAX_ATTACHMENTS, THUMBNAIL_PX};
use super::{Message, State, editor_id, keys};
use crate::t;
use crate::theme::{Tokens, fonts};
use crate::widgets::button;
use crate::widgets::icon::{Icon, icon, icon_button};
use crate::widgets::text_field::border_and_background;
use crate::widgets::tooltip::{Position, tooltip};

/// Lines shown before the composer scrolls.
const MAX_LINES: f32 = 8.0;

/// Width of the border, in px.
const BORDER_WIDTH: f32 = 1.0;

/// Opacity of the selection highlight over the composer.
const SELECTION_ALPHA: f32 = 0.3;

/// Size of the icons in a chip, in px.
const CHIP_ICON_PX: f32 = 16.0;

/// Size of the thumbnail in a chip, in px. The thumbnail is at most this on each side.
const THUMBNAIL_BOX: f32 = THUMBNAIL_PX as f32;

/// The ids of the × buttons, one per attachment slot (see [`MAX_ATTACHMENTS`]).
const REMOVE_IDS: [&str; MAX_ATTACHMENTS] = [
    "composer.attachment.0.remove",
    "composer.attachment.1.remove",
    "composer.attachment.2.remove",
    "composer.attachment.3.remove",
    "composer.attachment.4.remove",
    "composer.attachment.5.remove",
    "composer.attachment.6.remove",
    "composer.attachment.7.remove",
    "composer.attachment.8.remove",
    "composer.attachment.9.remove",
];

/// The id of the × button of attachment `index`, for focus and tests. Indexes past the slots
/// share the last id; the composer never holds that many.
pub fn attachment_remove_id(index: usize) -> iced::widget::Id {
    let id = REMOVE_IDS
        .get(index)
        .copied()
        .unwrap_or(REMOVE_IDS[MAX_ATTACHMENTS - 1]);
    iced::widget::Id::new(id)
}

/// The id of the format toggle, for tests.
pub fn format_toggle_id() -> iced::widget::Id {
    iced::widget::Id::new("composer.format")
}

/// Renders the composer with `tokens`.
pub fn view(state: &State, tokens: Arc<Tokens>) -> Element<'_, Message> {
    let size = tokens.font.size_root;
    let line = LineHeight::default().to_absolute(Pixels(size)).0;
    let padding = Padding::from([tokens.space.x2, tokens.space.x3]);
    let placeholder = t!("w5-composer-placeholder");
    let is_empty = state.is_empty();
    let enabled = state.is_enabled();
    let spacing = tokens.space.x2;

    // iced adds the vertical padding to the height it gets from these bounds, so they bound
    // the text alone: one line at least, MAX_LINES at most.
    let editor = iced::widget::text_editor(state.content())
        .id(editor_id())
        .placeholder(placeholder)
        .font(fonts::SANS)
        .size(size)
        .padding(padding)
        .min_height(line)
        .max_height(line * MAX_LINES)
        .key_binding(move |press| keys::binding(press, is_empty))
        .style({
            let tokens = Arc::clone(&tokens);
            move |_, status| style(&tokens, status)
        });
    let editor = if enabled {
        editor.on_action(Message::Edit)
    } else {
        editor
    };

    let mut stack = Column::new().spacing(spacing);
    if !state.attachments.is_empty() {
        let chips = state
            .attachments
            .iter()
            .enumerate()
            .map(|(index, chip)| chip_view(index, chip, enabled, &tokens));
        stack = stack.push(row(chips).spacing(spacing).wrap());
    }
    stack.push(editor).push(toolbar(state, &tokens)).into()
}

/// One attachment: its preview (the thumbnail, or an icon for a file), its name and size, and
/// the × button.
fn chip_view<'a>(
    index: usize,
    chip: &'a Chip,
    enabled: bool,
    tokens: &Tokens,
) -> Element<'a, Message> {
    let colours = &tokens.colors;
    // An image shows its thumbnail once decoded; until then, or when it has none, a generic
    // icon for its kind.
    let preview: Element<'a, Message> = match (&chip.thumbnail, chip.attachment.kind()) {
        (Some(handle), _) => image(handle.clone())
            .width(Length::Fixed(THUMBNAIL_BOX))
            .height(Length::Fixed(THUMBNAIL_BOX))
            .content_fit(ContentFit::Contain)
            .into(),
        (None, AttachmentKind::Image) => icon(Icon::Image, CHIP_ICON_PX, colours.icon_primary),
        (None, _) => icon(Icon::Attachment, CHIP_ICON_PX, colours.icon_primary),
    };
    let details = Column::new()
        .push(
            text(chip.name_label.clone())
                .size(tokens.font.size_body_sm)
                .color(colours.text_primary),
        )
        .push(
            text(chip.size_label.clone())
                .size(tokens.font.size_body_sm)
                .color(colours.text_secondary),
        );
    let remove = container(icon_button(
        Icon::Close,
        CHIP_ICON_PX,
        enabled.then_some(Message::RemoveAttachment(index)),
    ))
    .id(attachment_remove_id(index));
    let remove = tooltip(remove, &t!("w5-composer-attachment-remove"), Position::Top);

    let border = colours.border_interactive_secondary;
    let background = colours.bg_canvas_default;
    let radius = tokens.radius.md;
    container(
        row![preview, details, remove]
            .spacing(tokens.space.x2)
            .align_y(Alignment::Center),
    )
    .padding(tokens.space.x1)
    .style(move |_| container::Style {
        background: Some(background.into()),
        border: Border {
            color: border,
            width: BORDER_WIDTH,
            radius: radius.into(),
        },
        ..container::Style::default()
    })
    .into()
}

/// The format toggle: the format of the next sends, and the button that switches it.
fn toolbar<'a>(state: &State, tokens: &Tokens) -> Element<'a, Message> {
    let colours = &tokens.colors;
    let (current, switch) = match state.format() {
        TextFormat::Markdown => (
            t!("w5-composer-format-markdown"),
            t!("w5-composer-disable-markdown"),
        ),
        TextFormat::Plain => (
            t!("w5-composer-format-plain"),
            t!("w5-composer-enable-markdown"),
        ),
    };
    let on_press = state.is_enabled().then_some(Message::ToggleFormat);
    let toggle = container(button::link(&switch, on_press)).id(format_toggle_id());
    row![
        text(current)
            .size(tokens.font.size_body_sm)
            .color(colours.text_secondary),
        toggle,
    ]
    .spacing(tokens.space.x2)
    .align_y(Alignment::Center)
    .into()
}

/// The editor's look for `status`. Its border and background are those of the text field.
fn style(tokens: &Tokens, status: Status) -> text_editor::Style {
    let colours = &tokens.colors;
    let (input_status, disabled) = match status {
        Status::Active => (text_input::Status::Active, false),
        Status::Hovered => (text_input::Status::Hovered, false),
        Status::Focused { is_hovered } => (text_input::Status::Focused { is_hovered }, false),
        Status::Disabled => (text_input::Status::Disabled, true),
    };
    let (border, background) = border_and_background(tokens, input_status, false);
    let value = if disabled {
        colours.text_disabled
    } else {
        colours.text_primary
    };
    text_editor::Style {
        background: background.into(),
        border: Border {
            color: border,
            width: BORDER_WIDTH,
            radius: tokens.radius.sm.into(),
        },
        placeholder: colours.text_secondary,
        value,
        selection: colours.bg_action_primary_rest.scale_alpha(SELECTION_ALPHA),
    }
}

#[cfg(test)]
mod tests {
    use iced_test::selector;

    use super::super::Attachment;
    use super::super::attachments::png_bytes;
    use super::*;

    #[test]
    fn disabled_text_is_dimmed() {
        let tokens = Tokens::light();
        let disabled = style(&tokens, Status::Disabled);
        assert_eq!(disabled.value, tokens.colors.text_disabled);
        assert_eq!(disabled.border.color, tokens.colors.border_disabled);
    }

    #[test]
    fn focused_uses_the_primary_text_colour() {
        let tokens = Tokens::dark();
        let focused = style(&tokens, Status::Focused { is_hovered: false });
        assert_eq!(focused.value, tokens.colors.text_primary);
        assert_eq!(
            focused.border.color,
            tokens.colors.border_interactive_primary
        );
    }

    #[test]
    fn the_toggle_and_each_remove_button_send_their_messages() {
        let mut state = State::new();
        let _ = state
            .add_attachment(Attachment::new("a.png", "image/png", png_bytes(8, 8)))
            .expect("added");
        let _ = state
            .add_attachment(Attachment::new(
                "b.bin",
                "application/octet-stream",
                vec![1],
            ))
            .expect("added");
        let messages: Vec<Message> = {
            let mut sim = iced_test::simulator(view(&state, Arc::new(Tokens::light())));
            let _ = sim
                .click(selector::id(format_toggle_id()))
                .expect("the toggle is found");
            let _ = sim
                .click(selector::id(attachment_remove_id(1)))
                .expect("the second remove button is found");
            sim.into_messages().collect()
        };
        assert!(messages.contains(&Message::ToggleFormat), "{messages:?}");
        assert!(
            messages.contains(&Message::RemoveAttachment(1)),
            "{messages:?}"
        );
    }

    #[test]
    fn a_disabled_composer_sends_no_attachment_or_toggle_messages() {
        let mut state = State::new();
        let _ = state
            .add_attachment(Attachment::new(
                "a.bin",
                "application/octet-stream",
                vec![1],
            ))
            .expect("added");
        state.set_enabled(false);
        let messages: Vec<Message> = {
            let mut sim = iced_test::simulator(view(&state, Arc::new(Tokens::light())));
            assert!(sim.click(selector::id(format_toggle_id())).is_ok());
            assert!(sim.click(selector::id(attachment_remove_id(0))).is_ok());
            sim.into_messages().collect()
        };
        assert!(messages.is_empty(), "{messages:?}");
    }
}
