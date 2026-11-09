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
use iced::widget::text_editor::{Status, Style};
use iced::widget::{Column, container, image, row, text, text_input};
use iced::{Alignment, Border, ContentFit, Element, Length, Padding, Pixels};
use lattice_core::api::timeline::TextFormat;

use super::attachments::{AttachmentKind, Chip, MAX_ATTACHMENTS, THUMBNAIL_PX};
use super::decorations::Severity;
use super::editor::{self, Mark};
use super::{Message, State, Stroke, keys};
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
    let autocomplete = state.autocomplete;
    let ctrl_enter = state.ctrl_enter_to_send();
    let enabled = state.is_enabled();
    let spacing = tokens.space.x2;

    // iced adds the vertical padding to the height it gets from these bounds, so they bound
    // the text alone: one line at least, MAX_LINES at most.
    let editor = editor::text_editor(state.content())
        .id(state.id())
        .placeholder(placeholder)
        .font(fonts::SANS)
        .size(size)
        .padding(padding)
        .min_height(line)
        .max_height(line * MAX_LINES)
        .key_binding(move |press| {
            keys::autocomplete(&press, autocomplete)
                .or_else(|| keys::binding(press, is_empty, ctrl_enter))
        })
        .marks(marks(state, &tokens))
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
        TextFormat::Markdown | TextFormat::Html | TextFormat::Rainbow => (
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

/// The decorations of every source as editor marks. The colour comes from the tokens: an error
/// is critical, a warning is warning, and an info uses the accent colour.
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
            squiggly: item.stroke == Stroke::Squiggly,
        })
        .collect()
}

/// The editor's look for `status`. Its border and background are those of the text field.
fn style(tokens: &Tokens, status: Status) -> Style {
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
    Style {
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
            bounds.y + tokens.space.x2 + 2.0,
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
        assert!(marks[0].squiggly && !marks[1].squiggly);
    }
}
