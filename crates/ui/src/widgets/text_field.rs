//! Text field (W5.3b): a single-line input with a label above it and a help or error text
//! below it. Colours, spacing and radii come from the tokens active when the field is built.
//!
//! The border and the background follow the field's state ([`border_and_background`]). An
//! error overrides the state's border (a disabled field keeps the disabled border), and its
//! message replaces the help text.

use std::sync::Arc;

use crate::theme::fonts::text;
use iced::widget::text_input::{self, Status};
use iced::widget::{column, text_input as input};
use iced::{Border, Color, Element, Length, widget};

use crate::theme::{self, Tokens};

/// Width of the field's border, in px.
const BORDER_WIDTH: f32 = 1.0;

/// Opacity of the selection highlight over the field.
const SELECTION_ALPHA: f32 = 0.3;

/// A text field under construction. Turn it into an element with `.into()`.
pub struct TextField<'a, M> {
    tokens: Arc<Tokens>,
    label: Option<String>,
    value: String,
    placeholder: String,
    /// `None` when the field is disabled: the field then accepts no input.
    on_input: Option<Box<dyn Fn(String) -> M + 'a>>,
    on_submit: Option<M>,
    secure: bool,
    help: Option<String>,
    error: Option<String>,
    id: Option<widget::Id>,
    width: Length,
}

/// A text field showing `value`, with `placeholder` when it is empty. `on_input` gets the
/// new text on each change. The label, if any, is shown above the field.
pub fn text_field<'a, M>(
    label: Option<&str>,
    value: &str,
    placeholder: &str,
    on_input: impl Fn(String) -> M + 'a,
) -> TextField<'a, M> {
    TextField {
        tokens: theme::active(),
        label: label.map(str::to_owned),
        value: value.to_owned(),
        placeholder: placeholder.to_owned(),
        on_input: Some(Box::new(on_input)),
        on_submit: None,
        secure: false,
        help: None,
        error: None,
        id: None,
        width: Length::Fill,
    }
}

impl<'a, M> TextField<'a, M> {
    /// The message sent when the user presses Enter in the field.
    pub fn on_submit(mut self, message: M) -> Self {
        self.on_submit = Some(message);
        self
    }

    /// Hides the text (passwords).
    pub fn secure(mut self) -> Self {
        self.secure = true;
        self
    }

    /// A hint shown below the field, unless an error is set.
    pub fn help(mut self, text: &str) -> Self {
        self.help = Some(text.to_owned());
        self
    }

    /// An error shown below the field in place of the help text, with a red border.
    pub fn error(mut self, text: &str) -> Self {
        self.error = Some(text.to_owned());
        self
    }

    /// The field accepts no input, sends no submit, and is drawn with the disabled tokens.
    /// iced 0.14 still gives a disabled field the focus on click; it just takes no text.
    pub fn disabled(mut self) -> Self {
        self.on_input = None;
        self.on_submit = None;
        self
    }

    /// The widget id, to focus the field from a task.
    pub fn id(mut self, id: impl Into<widget::Id>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// The width of the field, its label and its help text. Fills the row by default.
    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }
}

impl<'a, M: Clone + 'a> From<TextField<'a, M>> for Element<'a, M> {
    fn from(field: TextField<'a, M>) -> Self {
        let tokens = field.tokens;
        let colours = &tokens.colors;
        let size = tokens.font.size_root;
        let has_error = field.error.is_some();

        let style_tokens = Arc::clone(&tokens);
        let mut text_input = input(&field.placeholder, &field.value)
            .size(size)
            .font(theme::fonts::text_font())
            .padding([tokens.space.x2, tokens.space.x3])
            .width(field.width)
            .secure(field.secure)
            .on_input_maybe(field.on_input)
            .on_submit_maybe(field.on_submit)
            .style(move |_, status| style(&style_tokens, status, has_error));
        if let Some(id) = field.id {
            text_input = text_input.id(id);
        }

        let mut items: Vec<Element<'a, M>> = Vec::new();
        if let Some(label) = field.label {
            items.push(text(label).size(size).color(colours.text_primary).into());
        }
        items.push(text_input.into());
        if let Some(error) = field.error {
            items.push(
                text(error)
                    .size(size)
                    .color(colours.text_critical_primary)
                    .into(),
            );
        } else if let Some(help) = field.help {
            items.push(text(help).size(size).color(colours.text_secondary).into());
        }
        column(items)
            .spacing(tokens.space.x1)
            .width(field.width)
            .into()
    }
}

/// The border and the background of a field in `status`. A disabled field gets the disabled
/// border and background, even with an error; otherwise an error gives the critical border
/// whatever the focus or hover state.
pub fn border_and_background(tokens: &Tokens, status: Status, has_error: bool) -> (Color, Color) {
    let colours = &tokens.colors;
    let background = match status {
        Status::Disabled => colours.bg_canvas_disabled,
        Status::Active | Status::Hovered | Status::Focused { .. } => colours.bg_canvas_default,
    };
    let border = match status {
        Status::Disabled => colours.border_disabled,
        _ if has_error => colours.border_critical_primary,
        Status::Active => colours.border_interactive_secondary,
        Status::Hovered => colours.border_interactive_hovered,
        Status::Focused { .. } => colours.border_interactive_primary,
    };
    (border, background)
}

/// The iced style of the input in `status`: the border and background of
/// [`border_and_background`], and the text colours.
fn style(tokens: &Tokens, status: Status, has_error: bool) -> text_input::Style {
    let colours = &tokens.colors;
    let (border, background) = border_and_background(tokens, status, has_error);
    let value = match status {
        Status::Disabled => colours.text_disabled,
        Status::Active | Status::Hovered | Status::Focused { .. } => colours.text_primary,
    };
    text_input::Style {
        background: background.into(),
        border: Border {
            color: border,
            width: BORDER_WIDTH,
            radius: tokens.radius.sm.into(),
        },
        icon: colours.text_secondary,
        placeholder: colours.text_secondary,
        value,
        selection: colours.bg_action_primary_rest.scale_alpha(SELECTION_ALPHA),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens() -> Tokens {
        Tokens::light()
    }

    #[test]
    fn field_border_error_overrides_status() {
        let tokens = tokens();
        let statuses = [
            Status::Active,
            Status::Hovered,
            Status::Focused { is_hovered: false },
        ];
        for status in statuses {
            let (border, _) = border_and_background(&tokens, status, true);
            assert_eq!(border, tokens.colors.border_critical_primary, "{status:?}");
        }
    }

    #[test]
    fn field_disabled_with_error_uses_disabled_tokens() {
        let tokens = tokens();
        let (border, background) = border_and_background(&tokens, Status::Disabled, true);
        assert_eq!(border, tokens.colors.border_disabled);
        assert_eq!(background, tokens.colors.bg_canvas_disabled);
    }

    #[test]
    fn disabled_field_with_on_submit_sends_nothing() {
        let field = text_field(None, "", "", |_: String| 1u8)
            .on_submit(2)
            .disabled();
        assert!(field.on_input.is_none());
        assert!(field.on_submit.is_none());
    }

    #[test]
    fn field_disabled_uses_disabled_tokens() {
        let tokens = tokens();
        let (border, background) = border_and_background(&tokens, Status::Disabled, false);
        assert_eq!(border, tokens.colors.border_disabled);
        assert_eq!(background, tokens.colors.bg_canvas_disabled);
    }

    #[test]
    fn field_focused_uses_interactive_border() {
        let tokens = tokens();
        let (border, _) =
            border_and_background(&tokens, Status::Focused { is_hovered: true }, false);
        assert_eq!(border, tokens.colors.border_interactive_primary);
    }

    #[test]
    fn field_hovered_differs_from_rest() {
        for tokens in [Tokens::light(), Tokens::dark()] {
            let (rest, _) = border_and_background(&tokens, Status::Active, false);
            let (hovered, _) = border_and_background(&tokens, Status::Hovered, false);
            assert_ne!(rest, hovered);
            assert_eq!(hovered, tokens.colors.border_interactive_hovered);
        }
    }
}
