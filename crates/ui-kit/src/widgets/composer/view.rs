//! Composer view (W5.6a, W5.6b). The editor is one line high when empty and grows with its text
//! up to [`MAX_LINES`] lines, then scrolls. Above it, the attachments as chips: a thumbnail for
//! an image, an icon and the name for a file, with a × to remove them. The format is not set
//! here: it comes from the Preferences (see the screen). Colours, spacing and sizes come from the
//! tokens passed in; the border and the background follow the editor's state, as in the text
//! field.
//!
//! The look follows Element's composer: a 1 px hairline above the bar, a body-md editor, round
//! icon buttons in `icon_secondary`, and the send button as an accent disc (see
//! [`toolbar_button`], [`send_button`] and [`rule`]).
//!
//! Gap: the editor has no accessible label. The placeholder is drawn text, not a label for
//! assistive technology; that is 5.13.

use std::sync::Arc;

use crate::theme::fonts::text;
use iced::advanced::text::LineHeight;
use iced::alignment::{Horizontal, Vertical};
use iced::widget::button as iced_button;
use iced::widget::text_editor::{Status, Style};
use iced::widget::{Column, container, image, row, stack};
use iced::{Alignment, Background, Border, Color, ContentFit, Element, Length, Padding, Pixels};

use super::attachments::{AttachmentKind, Chip, MAX_ATTACHMENTS, THUMBNAIL_PX};
use super::decorations::Severity;
use super::editor::{self, Mark, MarkShape, StyleColors};
use super::edits::Edited;
use super::{Message, State, Stroke, keys};
use crate::t;
use crate::theme::{self, Tokens, fonts};
use crate::widgets::accessible;
use crate::widgets::badge;
use crate::widgets::button;
use crate::widgets::focusable::focusable;
use crate::widgets::icon::{
    Icon, IconButtonSize, icon, icon_button_labelled_at, round_icon_button_labelled,
};
use crate::widgets::tooltip::{Position, tooltip};

/// Lines shown before the composer scrolls.
const MAX_LINES: f32 = 8.0;

/// Width of the border, in px.
const BORDER_WIDTH: f32 = 1.0;

/// Size of the glyph of the send button, in px: a 32 px disc with its padding, as Element's.
const SEND_ICON_PX: f32 = 16.0;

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

/// Renders the composer with `tokens`.
pub fn view(state: &State, tokens: Arc<Tokens>) -> Element<'_, Message> {
    let size = tokens.font.size_body_md;
    let line = LineHeight::Relative(tokens.font.line_height_regular)
        .to_absolute(Pixels(size))
        .0;
    // 12 px above and below one line of text: the bar is 48 px high with its border.
    let padding = Padding::from([tokens.space.x3, tokens.space.x3]);
    let placeholder = t!("w5-composer-placeholder");
    let is_empty = state.is_empty();
    let autocomplete = state.autocomplete;
    let ctrl_enter = state.ctrl_enter_to_send();
    let (indent, unindent) = state.rich_list_keys();
    let enabled = state.is_enabled();
    let spacing = tokens.space.x2;

    // iced lays the text out inside the bounds minus the padding, so the max bound must
    // include the vertical padding for MAX_LINES of text to fit.
    let editor = editor::text_editor(state.content())
        .id(state.id())
        .placeholder(placeholder)
        .font(fonts::text_font())
        .size(size)
        .line_height(LineHeight::Relative(tokens.font.line_height_regular))
        .padding(padding)
        .min_height(line)
        .max_height(line * MAX_LINES + padding.top + padding.bottom)
        .key_binding(move |press| {
            keys::autocomplete(&press, autocomplete)
                .or_else(|| keys::rich_list(&press, indent, unindent))
                .or_else(|| keys::binding(press, is_empty, ctrl_enter))
        })
        .marks(marks(state, &tokens))
        .styles(state.styles().to_vec())
        .style_colors(style_colors(&tokens))
        .on_mark_click(|click| Message::DecorationClicked {
            source: click.source,
            id: click.id,
            anchor: click.anchor,
        })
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
            .map(|(index, chip)| chip_view(index, chip, enabled, state.image_editing, &tokens));
        let cancel = crate::widgets::button::secondary(
            &t!("w5-composer-attachments-cancel"),
            enabled.then_some(Message::ClearAttachments),
        );
        stack = stack.push(row(chips).push(cancel).spacing(spacing).wrap());
    }
    stack.push(editor).into()
}

/// The 1 px hairline above the composer bar, in `separator_primary` (Element's
/// `$primary-hairline-color`, which its default theme leaves transparent).
pub fn rule<'a, M: 'a>() -> Element<'a, M> {
    let colour = theme::active().colors.separator_primary;
    container(iced::widget::Space::new().height(BORDER_WIDTH))
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(colour)),
            ..container::Style::default()
        })
        .into()
}

/// A round icon button of the composer bar (attach, emoji, formatting), a small one: the shared
/// [`round_icon_button_labelled`]. `on_press` of `None` disables it. The label is its accessible
/// name and its tooltip.
pub fn toolbar_button<'a, M: Clone + 'a>(
    glyph: Icon,
    on_press: Option<M>,
    label: &str,
    position: Position,
) -> Element<'a, M> {
    round_icon_button_labelled(glyph, IconButtonSize::Small, on_press, label, position)
}

/// The send button: a disc of `bg_accent_rest` (darker on hover and press) with the paper
/// plane in `icon_on_solid_primary`, 32 px across as Element's. Without `on_press` it is a bare
/// `icon_disabled` glyph. When `parts` is set, a small badge over the disc shows how many parts
/// the message will be split into.
pub fn send_button<'a, M: Clone + 'a>(
    on_press: Option<M>,
    label: &str,
    position: Position,
    parts: Option<u32>,
) -> Element<'a, M> {
    let tokens = theme::active();
    let colours = &tokens.colors;
    let enabled = on_press.is_some();
    let glyph = if enabled {
        colours.icon_on_solid_primary
    } else {
        colours.icon_disabled
    };
    let (rest, hovered, pressed) = (
        colours.bg_accent_rest,
        colours.bg_accent_hovered,
        colours.bg_accent_pressed,
    );
    let radius = tokens.radius.full;
    let trigger = iced_button(icon(Icon::SendSolid, SEND_ICON_PX, glyph))
        .padding(tokens.space.x2)
        .on_press_maybe(on_press)
        .style(move |_: &iced::Theme, status| iced_button::Style {
            background: match (enabled, status) {
                (false, _) => None,
                (true, iced_button::Status::Hovered) => Some(Background::Color(hovered)),
                (true, iced_button::Status::Pressed) => Some(Background::Color(pressed)),
                (true, _) => Some(Background::Color(rest)),
            },
            text_color: glyph,
            border: Border {
                radius: radius.into(),
                ..Border::default()
            },
            ..iced_button::Style::default()
        });
    let trigger: Element<'a, M> = accessible::labelled(trigger, label);
    let content: Element<'a, M> = match parts {
        Some(count) if count > 1 => {
            let badge: Element<'a, M> = container(badge::badge(count, badge::Kind::Neutral))
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Horizontal::Right)
                .align_y(Vertical::Bottom)
                .into();
            stack(vec![trigger, badge]).into()
        }
        _ => trigger,
    };
    tooltip(content, label, position)
}

/// One attachment: its preview (the thumbnail, or an icon for a file), its name and size, and
/// the × button.
fn chip_view<'a>(
    index: usize,
    chip: &'a Chip,
    enabled: bool,
    image_editing: bool,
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
        .push(status(chip, tokens));
    let remove = container(icon_button_labelled_at(
        Icon::Close,
        CHIP_ICON_PX,
        enabled.then_some(Message::RemoveAttachment(index)),
        &t!("w5-composer-attachment-remove"),
        Position::Top,
    ))
    .id(attachment_remove_id(index));

    // Off, the chip is as it was; a file the editor does not open has no button.
    let edit: Option<Element<'a, Message>> = (image_editing && chip.editable).then(|| {
        let label = t!("mod-image-editor-edit");
        let press = (enabled && chip.can_edit()).then_some(Message::EditAttachment(chip.id));
        focusable(
            button::sized(
                button::Kind::Secondary,
                &label,
                press.clone(),
                button::Size::Small,
            ),
            &t!(
                "mod-image-editor-edit-name",
                name = chip.name_label.as_str()
            ),
            press,
        )
    });

    let border = colours.border_interactive_secondary;
    let background = colours.bg_canvas_default;
    let radius = tokens.radius.md;
    container(
        row![preview, details]
            .push(edit)
            .push(remove)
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

/// The line under the name: the size, and what the image editor did.
fn status<'a>(chip: &Chip, tokens: &Tokens) -> Element<'a, Message> {
    let colours = &tokens.colors;
    let (line, colour) = match &chip.edited {
        Edited::No => (chip.size_label.clone(), colours.text_secondary),
        Edited::Yes { failed: true, .. } => (
            t!("mod-image-editor-chip-failed"),
            colours.text_critical_primary,
        ),
        Edited::Yes { .. } if chip.attachment.waiting.is_some() => {
            (t!("mod-image-editor-chip-working"), colours.text_secondary)
        }
        Edited::Yes { .. } => (
            t!(
                "mod-image-editor-chip-edited",
                size = chip.size_label.as_str()
            ),
            colours.text_secondary,
        ),
    };
    text(line)
        .size(tokens.font.size_body_sm)
        .color(colour)
        .into()
}

/// The decorations of every source as editor marks. The colour comes from the tokens: an error
/// is critical, a warning is warning, and an info uses the accent colour. A chip is filled with
/// the subtle accent background, as a timeline pill is.
fn marks(state: &State, tokens: &Tokens) -> Vec<Mark> {
    let colours = &tokens.colors;
    state
        .decorations
        .iter()
        .map(|(source, item)| Mark {
            source,
            id: item.id,
            range: item.range.clone(),
            color: match item.severity {
                Severity::Error => colours.text_critical_primary,
                Severity::Warning => colours.text_warning_primary,
                Severity::Info => colours.text_action_accent,
            },
            shape: match item.stroke {
                Stroke::Solid => MarkShape::Underline,
                Stroke::Squiggly => MarkShape::Squiggle,
                Stroke::Chip => MarkShape::Chip {
                    fill: colours.bg_accent_subtle,
                    radius: tokens.radius.sm,
                },
            },
        })
        .collect()
}

/// The colours of the style ranges: a link is the accent, a quote and a list marker are the
/// secondary text, and underlines and strikes are the primary text.
fn style_colors(tokens: &Tokens) -> StyleColors {
    let colours = &tokens.colors;
    StyleColors {
        link: colours.text_action_accent,
        muted: colours.text_secondary,
        text: colours.text_primary,
    }
}

/// The editor's look for `status`. The editor is bare: the box around it (the composer screen)
/// draws the border and the background, so the text sits in that box with the icons beside it.
fn style(tokens: &Tokens, status: Status) -> Style {
    let colours = &tokens.colors;
    let value = if matches!(status, Status::Disabled) {
        colours.text_disabled
    } else {
        colours.text_primary
    };
    Style {
        background: Background::Color(Color::TRANSPARENT),
        border: Border::default(),
        placeholder: colours.text_secondary,
        value,
        selection: colours.bg_action_primary_rest.scale_alpha(SELECTION_ALPHA),
    }
}

#[cfg(test)]
mod tests {
    use iced::advanced::input_method;
    use iced::keyboard::key::{Code, Named, Physical};
    use iced::keyboard::{self, Key, Modifiers};
    use iced::{Event, Point, mouse};
    use iced_test::selector;

    use super::super::Attachment;
    use super::super::attachments::png_bytes;
    use super::super::{Decoration, editor_id};
    use super::*;

    #[test]
    fn disabled_text_is_dimmed() {
        let tokens = Tokens::light();
        let disabled = style(&tokens, Status::Disabled);
        assert_eq!(disabled.value, tokens.colors.text_disabled);
        assert_eq!(disabled.border.width, 0.0);
    }

    #[test]
    fn focused_uses_the_primary_text_colour() {
        let tokens = Tokens::dark();
        let focused = style(&tokens, Status::Focused { is_hovered: false });
        assert_eq!(focused.value, tokens.colors.text_primary);
        assert_eq!(focused.border.width, 0.0, "the box draws the border");
    }

    #[test]
    fn each_remove_button_sends_its_message() {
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
                .click(selector::id(attachment_remove_id(1)))
                .expect("the second remove button is found");
            sim.into_messages().collect()
        };
        assert!(
            messages.contains(&Message::RemoveAttachment(1)),
            "{messages:?}"
        );
    }

    #[test]
    fn a_disabled_composer_sends_no_attachment_messages() {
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
            assert!(sim.click(selector::id(attachment_remove_id(0))).is_ok());
            sim.into_messages().collect()
        };
        assert!(messages.is_empty(), "{messages:?}");
    }

    /// A composer with "hello world", and "hello" decorated as an error with id 7.
    fn decorated_state() -> State {
        let mut state = State::new();
        state.set_text("hello world");
        state
            .set_decorations(
                "spell",
                vec![Decoration {
                    id: 7,
                    range: 0..5,
                    severity: Severity::Error,
                    stroke: Stroke::Squiggly,
                    tooltip: None,
                }],
            )
            .expect("valid");
        state
    }

    /// A point inside the first glyphs of the editor's first line, in window coordinates.
    fn first_glyphs(sim: &mut iced_test::Simulator<'_, Message>, tokens: &Tokens) -> Point {
        let bounds = sim
            .find(selector::id(editor_id()))
            .expect("the editor is found")
            .bounds();
        Point::new(
            bounds.x + tokens.space.x3 + 2.0,
            bounds.y + tokens.space.x3 + 2.0,
        )
    }

    #[test]
    fn a_click_on_a_decorated_range_sends_its_id_and_anchor() {
        let mut state = decorated_state();
        let tokens = Tokens::light();
        let messages: Vec<Message> = {
            let mut sim = iced_test::simulator(view(&state, Arc::new(Tokens::light())));
            let point = first_glyphs(&mut sim, &tokens);
            sim.point_at(point);
            let _ = sim.simulate(iced_test::simulator::click());
            sim.into_messages().collect()
        };
        let clicked = messages.iter().find_map(|message| match message {
            Message::DecorationClicked { source, id, anchor } => Some((*source, *id, *anchor)),
            _ => None,
        });
        let (source, id, anchor) = clicked.expect("a decoration click is sent");
        assert_eq!((source, id), ("spell", 7));
        assert!(anchor.width > 0.0 && anchor.height > 0.0, "{anchor:?}");

        // The decorated range is exactly "hello", and the click also places the caret in it
        // (no selection, first column of the first line: the point is in the left half of "h").
        assert_eq!(marks(&state, &tokens)[0].range, 0..5);
        for message in messages {
            let _ = state.update(message);
        }
        let cursor = state.content().cursor();
        assert_eq!(cursor.selection, None);
        assert_eq!((cursor.position.line, cursor.position.column), (0, 0));
    }

    #[test]
    fn a_click_on_plain_text_sends_no_decoration_click() {
        let mut state = decorated_state();
        let tokens = Tokens::light();
        let messages: Vec<Message> = {
            let mut sim = iced_test::simulator(view(&state, Arc::new(Tokens::light())));
            let point = first_glyphs(&mut sim, &tokens);
            // Past the decorated "hello": the space and "world" are plain.
            sim.point_at(Point::new(point.x + 120.0, point.y));
            let _ = sim.simulate(iced_test::simulator::click());
            sim.into_messages().collect()
        };
        assert!(
            !messages
                .iter()
                .any(|message| matches!(message, Message::DecorationClicked { .. })),
            "{messages:?}"
        );
        for message in messages {
            let _ = state.update(message);
        }
        assert_eq!(state.content().selection(), None);
        assert_eq!(
            state.content().cursor().position.column,
            11,
            "caret at the end"
        );
    }

    #[test]
    fn a_drag_from_a_decoration_is_not_a_click_and_selects_the_text() {
        let mut state = decorated_state();
        let tokens = Tokens::light();
        let messages: Vec<Message> = {
            let mut sim = iced_test::simulator(view(&state, Arc::new(Tokens::light())));
            let start = first_glyphs(&mut sim, &tokens);
            sim.point_at(start);
            let _ = sim.simulate([Event::Mouse(mouse::Event::ButtonPressed(
                mouse::Button::Left,
            ))]);
            sim.point_at(Point::new(start.x + 120.0, start.y));
            let _ = sim.simulate([Event::Mouse(mouse::Event::CursorMoved {
                position: Point::new(start.x + 120.0, start.y),
            })]);
            let _ = sim.simulate([Event::Mouse(mouse::Event::ButtonReleased(
                mouse::Button::Left,
            ))]);
            sim.into_messages().collect()
        };
        assert!(
            !messages
                .iter()
                .any(|message| matches!(message, Message::DecorationClicked { .. })),
            "{messages:?}"
        );
        for message in messages {
            let _ = state.update(message);
        }
        // From the start of "hello" to the end of the line: the whole text is selected.
        assert_eq!(state.content().selection().as_deref(), Some("hello world"));
    }

    /// The messages of a composer where the editor is focused and then gets `events`.
    fn messages_after_focus(events: Vec<Event>) -> Vec<Message> {
        let state = decorated_state();
        let tokens = Tokens::light();
        let mut sim = iced_test::simulator(view(&state, Arc::new(Tokens::light())));
        let point = first_glyphs(&mut sim, &tokens);
        sim.point_at(point);
        let _ = sim.simulate(iced_test::simulator::click());
        let _ = sim.simulate(events);
        sim.into_messages().collect()
    }

    fn enter_press() -> Event {
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Named(Named::Enter),
            modified_key: Key::Named(Named::Enter),
            physical_key: Physical::Code(Code::Enter),
            location: keyboard::Location::Standard,
            modifiers: Modifiers::empty(),
            text: None,
            repeat: false,
        })
    }

    #[test]
    fn enter_during_an_open_composition_does_not_submit() {
        let messages = messages_after_focus(vec![
            Event::InputMethod(input_method::Event::Opened),
            Event::InputMethod(input_method::Event::Preedit("a".to_owned(), None)),
            enter_press(),
        ]);
        assert!(
            !messages.iter().any(|m| matches!(m, Message::Submit)),
            "{messages:?}"
        );
    }

    #[test]
    fn enter_after_a_committed_composition_submits() {
        let messages = messages_after_focus(vec![
            Event::InputMethod(input_method::Event::Opened),
            Event::InputMethod(input_method::Event::Preedit("a".to_owned(), None)),
            Event::InputMethod(input_method::Event::Commit("a".to_owned())),
            enter_press(),
        ]);
        assert!(
            messages.iter().any(|m| matches!(m, Message::Submit)),
            "{messages:?}"
        );
    }

    #[test]
    fn enter_with_an_open_but_empty_preedit_submits() {
        let messages = messages_after_focus(vec![
            Event::InputMethod(input_method::Event::Opened),
            Event::InputMethod(input_method::Event::Preedit(String::new(), None)),
            enter_press(),
        ]);
        assert!(
            messages.iter().any(|m| matches!(m, Message::Submit)),
            "{messages:?}"
        );
    }

    #[test]
    fn a_disabled_composer_sends_no_decoration_click() {
        let mut state = decorated_state();
        state.set_enabled(false);
        let tokens = Tokens::light();
        let messages: Vec<Message> = {
            let mut sim = iced_test::simulator(view(&state, Arc::new(Tokens::light())));
            let point = first_glyphs(&mut sim, &tokens);
            sim.point_at(point);
            let _ = sim.simulate(iced_test::simulator::click());
            sim.into_messages().collect()
        };
        assert!(messages.is_empty(), "{messages:?}");
    }

    #[test]
    fn decorations_map_to_token_colours() {
        let mut state = State::new();
        state.set_text("abcdef");
        let items = [
            (Severity::Error, Stroke::Squiggly, 0..1),
            (Severity::Warning, Stroke::Solid, 1..2),
            (Severity::Info, Stroke::Solid, 2..3),
        ];
        let set: Vec<Decoration> = items
            .iter()
            .enumerate()
            .map(|(id, (severity, stroke, range))| Decoration {
                id: id as u64,
                range: range.clone(),
                severity: *severity,
                stroke: *stroke,
                tooltip: None,
            })
            .collect();
        state.set_decorations("spell", set).expect("valid");
        let tokens = Tokens::light();
        let marks = marks(&state, &tokens);
        assert_eq!(marks.len(), 3);
        assert_eq!(marks[0].color, tokens.colors.text_critical_primary);
        assert_eq!(marks[1].color, tokens.colors.text_warning_primary);
        assert_eq!(marks[2].color, tokens.colors.text_action_accent);
        assert_eq!(marks[0].shape, MarkShape::Squiggle);
        assert_eq!(marks[1].shape, MarkShape::Underline);
    }

    #[test]
    fn a_chip_decoration_is_a_background_mark_over_its_range() {
        let mut state = State::new();
        state.set_text("hi Alice ");
        let chip = Decoration {
            id: 7,
            range: 3..8,
            severity: Severity::Info,
            stroke: Stroke::Chip,
            tooltip: None,
        };
        state.set_decorations("pills", vec![chip]).expect("valid");
        let tokens = Tokens::light();
        let marks = marks(&state, &tokens);
        assert_eq!(marks.len(), 1);
        assert_eq!(marks[0].range, 3..8);
        assert_eq!(marks[0].id, 7);
        assert_eq!(
            marks[0].shape,
            MarkShape::Chip {
                fill: tokens.colors.bg_accent_subtle,
                radius: tokens.radius.sm,
            }
        );
    }
}
