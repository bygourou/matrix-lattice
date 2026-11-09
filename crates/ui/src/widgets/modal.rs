//! Modal dialogs (W5.3c): a box over a dimmed scrim, stacked over the screen it belongs to.
//!
//! [`modal`] takes the screen (`base`), a [`Dialog`] and the message of a dismissal. The scrim
//! covers `base` and takes every click, so nothing under it reacts while the dialog is open.
//! The box is opaque too: a click on its background does not reach the scrim.
//!
//! - A click on the scrim, or on the close button, sends `on_dismiss`. `None` makes the scrim
//!   block clicks without dismissing, and the close button is disabled.
//! - Escape is not handled here: iced 0.14 gives no focus to a dialog, and the modal has no
//!   key handling (D24). The screen that opens the dialog maps Escape to its dismiss message
//!   with a key subscription.
//! - No focus trap: Tab also reaches the screen under the dialog, and the dialog's buttons
//!   take no keyboard focus (D24). Not faked here.
//!
//! The dialog's colours come from the active tokens. The scrim uses the Compound alpha token
//! `alpha_gray_1000`, so a theme changes it with the rest.

use iced::alignment::{Horizontal, Vertical};
use iced::widget::{Space, column, container, mouse_area, opaque, row, stack, text};
use iced::{Background, Border, Element, Length};

use super::button;
use super::icon::{Icon, icon_button_labelled};
use crate::t;
use crate::theme::{self, fonts};

/// Width of the dialog box when [`Dialog::width`] is not set (px).
pub const DEFAULT_WIDTH: f32 = 480.0;

/// Glyph size of the close button (px).
const CLOSE_SIZE: f32 = 20.0;

/// The content of a dialog: a title, a body, up to two buttons and the close button.
pub struct Dialog<'a, M> {
    title: String,
    body: Element<'a, M>,
    /// The label, and the message of the press (`None`: the button is shown disabled).
    primary: Option<(String, Option<M>)>,
    secondary: Option<(String, Option<M>)>,
    destructive_primary: bool,
    width: f32,
    close_button: bool,
}

impl<'a, M: Clone + 'a> Dialog<'a, M> {
    /// A dialog with `title` and `body`, no buttons, the default width and no close button.
    pub fn new(title: impl Into<String>, body: impl Into<Element<'a, M>>) -> Self {
        Self {
            title: title.into(),
            body: body.into(),
            primary: None,
            secondary: None,
            destructive_primary: false,
            width: DEFAULT_WIDTH,
            close_button: false,
        }
    }

    /// The main action, filled. It sends `message` when pressed; `None` draws it disabled.
    pub fn primary(mut self, label: impl Into<String>, message: Option<M>) -> Self {
        self.primary = Some((label.into(), message));
        self
    }

    /// The other action, outlined. It is drawn before the primary one. `None` draws it disabled.
    pub fn secondary(mut self, label: impl Into<String>, message: Option<M>) -> Self {
        self.secondary = Some((label.into(), message));
        self
    }

    /// Draws the primary button as a destructive action (delete, leave).
    pub fn destructive_primary(mut self, destructive: bool) -> Self {
        self.destructive_primary = destructive;
        self
    }

    /// The width of the box, in px. The box is at most this wide.
    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// Shows a close button in the title row. It sends the dismiss message of [`modal`].
    pub fn close_button(mut self, shown: bool) -> Self {
        self.close_button = shown;
        self
    }

    /// The labels of the buttons, in the order they are drawn: secondary, then primary.
    pub fn button_labels(&self) -> Vec<&str> {
        self.secondary
            .iter()
            .chain(self.primary.iter())
            .map(|(label, _)| label.as_str())
            .collect()
    }
}

/// `base` with `dialog` open over it. `on_dismiss` is the message of a click on the scrim or
/// of the close button.
pub fn modal<'a, M: Clone + 'a>(
    base: Element<'a, M>,
    dialog: Dialog<'a, M>,
    on_dismiss: Option<M>,
) -> Element<'a, M> {
    let boxed = opaque(dialog_box(dialog, on_dismiss.clone()));
    let centred = container(boxed)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Horizontal::Center)
        .align_y(Vertical::Center);
    stack([base, scrim(on_dismiss), centred.into()]).into()
}

/// What a click on the scrim does.
#[derive(Debug)]
enum Scrim<M> {
    /// Sends the dismiss message.
    Dismiss(M),
    /// Blocks the clicks, sends nothing.
    Block,
}

/// The scrim's click for `on_dismiss`: the message when there is one, else a block.
fn scrim_for<M>(on_dismiss: Option<M>) -> Scrim<M> {
    match on_dismiss {
        Some(message) => Scrim::Dismiss(message),
        None => Scrim::Block,
    }
}

/// The dimmed layer over the base. Opaque, so the base gets no click.
fn scrim<'a, M: Clone + 'a>(on_dismiss: Option<M>) -> Element<'a, M> {
    let colour = theme::active().colors.alpha_gray_1000;
    let area = container(Space::new().width(Length::Fill).height(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(colour)),
            ..container::Style::default()
        });
    let layer: Element<'a, M> = match scrim_for(on_dismiss) {
        Scrim::Dismiss(message) => mouse_area(area).on_press(message).into(),
        Scrim::Block => area.into(),
    };
    opaque(layer)
}

/// The box: title row, body, buttons on the right.
fn dialog_box<'a, M: Clone + 'a>(dialog: Dialog<'a, M>, on_dismiss: Option<M>) -> Element<'a, M> {
    let tokens = theme::active();
    let space = tokens.space;
    let radius = tokens.radius.lg;
    let surface = tokens.colors.bg_canvas_default;

    let title = text(dialog.title)
        .size(tokens.font.size_heading_md)
        .font(fonts::weight(tokens.font.weight_semibold))
        .color(tokens.colors.text_primary)
        .width(Length::Fill);
    let header: Element<'a, M> = if dialog.close_button {
        let close =
            icon_button_labelled(Icon::Close, CLOSE_SIZE, on_dismiss, &t!("w5-action-close"));
        row![title, close]
            .spacing(space.x2)
            .align_y(Vertical::Center)
            .into()
    } else {
        title.into()
    };

    let mut content = column![header, dialog.body].spacing(space.x4);
    if let Some(buttons) = button_row(dialog.secondary, dialog.primary, dialog.destructive_primary)
    {
        content = content.push(buttons);
    }

    container(content)
        .width(Length::Fill)
        .max_width(dialog.width)
        .padding(space.x6)
        .style(move |_| container::Style {
            background: Some(Background::Color(surface)),
            border: Border {
                radius: radius.into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
        .into()
}

/// The buttons, right-aligned: the secondary one, then the primary one. `None` when there are
/// no buttons.
fn button_row<'a, M: Clone + 'a>(
    secondary: Option<(String, Option<M>)>,
    primary: Option<(String, Option<M>)>,
    destructive: bool,
) -> Option<Element<'a, M>> {
    if secondary.is_none() && primary.is_none() {
        return None;
    }
    let spacing = theme::active().space.x2;
    let mut buttons = row![Space::new().width(Length::Fill)]
        .spacing(spacing)
        .align_y(Vertical::Center);
    if let Some((label, message)) = secondary {
        buttons = buttons.push(button::secondary(&label, message));
    }
    if let Some((label, message)) = primary {
        buttons = buttons.push(if destructive {
            button::destructive_primary(&label, message)
        } else {
            button::primary(&label, message)
        });
    }
    Some(buttons.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialog_buttons_order_secondary_then_primary() {
        let dialog = Dialog::new("Leave room?", text("You will not get messages."))
            .primary("Leave", Some(1_u8))
            .secondary("Cancel", Some(0_u8));
        assert_eq!(dialog.button_labels(), ["Cancel", "Leave"]);

        let only_primary = Dialog::new("t", text("b")).primary("OK", Some(1_u8));
        assert_eq!(only_primary.button_labels(), ["OK"]);

        let none: Dialog<'_, u8> = Dialog::new("t", text("b"));
        assert!(none.button_labels().is_empty());
    }

    #[test]
    fn dialog_button_without_message_is_listed_and_sends_nothing() {
        let dialog = Dialog::new("Save?", text("b"))
            .primary("Save", None)
            .secondary("Cancel", Some(0_u8));
        assert_eq!(dialog.button_labels(), ["Cancel", "Save"]);
        assert!(matches!(&dialog.primary, Some((label, None)) if label == "Save"));
        assert!(matches!(&dialog.secondary, Some((_, Some(0)))));
    }

    #[test]
    fn modal_dismiss_message_only_when_given() {
        assert!(matches!(scrim_for(Some(7_u8)), Scrim::Dismiss(7)));
        assert!(matches!(scrim_for::<u8>(None), Scrim::Block));
    }
}
