//! Modal dialogs (W5.3c): a box over a dimmed scrim, stacked over the screen it belongs to.
//!
//! [`modal`] takes the screen (`base`), a [`Dialog`] and the message of a dismissal. The scrim
//! covers `base` and takes every click, and the layer's input shield captures the mouse and
//! wheel input the dialog leaves, so nothing under it reacts while the dialog is open. The box
//! is opaque too: a click on its background does not reach the scrim.
//!
//! - A click on the scrim, or on the close button, sends `on_dismiss`. `None` makes the scrim
//!   block clicks without dismissing, and the close button is disabled.
//! - Escape is not handled here: iced 0.14 gives no focus to a dialog, and the modal has no
//!   key handling (D24). The screen that opens the dialog maps Escape to its dismiss message
//!   with a key subscription.
//! - No focus trap: Tab also reaches the screen under the dialog, and the dialog's buttons
//!   take no keyboard focus (D24). Not faked here.
//!
//! The dialog's colours come from the active tokens. The scrim is `gray_1400` at 30%, as
//! Element's backdrop, so a theme changes it with the rest.

use iced::alignment::{Horizontal, Vertical};
use iced::widget::button::{self as button_style, Status};
use iced::widget::{Button, Space, column, container, mouse_area, opaque, responsive, row, stack};
use iced::{Background, Border, Color, Element, Length};

use super::accessible;
use super::button;
use super::ellipsis::ellipsis;
use super::icon::{self, Icon};
use super::motion;
use super::shadow::shadowed;
use super::tooltip::{Position, tooltip};
use crate::t;
use crate::theme::{self, Tokens, fonts};

/// Width of the dialog box when [`Dialog::width`] is not set (px).
pub const DEFAULT_WIDTH: f32 = 480.0;

/// Width of the glass ring around the box (px). The ring's radius is the box's plus this.
const RING: f32 = 10.0;

/// Alpha of the scrim: Element's backdrop, `gray_1400` at 30%.
const SCRIM_ALPHA: f32 = 0.3;

/// Tallest the body can get before it scrolls (px). The title and the buttons stay in view.
const BODY_MAX_HEIGHT: f32 = 360.0;

/// Average width of a label glyph, in em. Estimates whether the buttons fit side by side.
const GLYPH_EM: f32 = 0.6;

/// Glyph size of the close button (px).
const CLOSE_SIZE: f32 = 20.0;

/// Side of the close button, a circle (px).
const CLOSE_SIDE: f32 = 28.0;

/// The content of a dialog: a title, a body, up to two buttons and the close button.
pub struct Dialog<'a, M> {
    title: String,
    body: Element<'a, M>,
    /// The label, and the message of the press (`None`: the button is shown disabled).
    primary: Option<(String, Option<M>)>,
    secondary: Option<(String, Option<M>)>,
    destructive_primary: bool,
    width: f32,
    /// The height of the body when it is fixed (px); `None` keeps the body at most
    /// [`BODY_MAX_HEIGHT`] tall (or the height set by [`Dialog::body_max_height`]).
    body_height: Option<f32>,
    /// The tallest the scrolling body may get (px); `None` uses [`BODY_MAX_HEIGHT`].
    body_max_height: Option<f32>,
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
            body_height: None,
            body_max_height: None,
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

    /// A fixed height for the body, in px, instead of the [`BODY_MAX_HEIGHT`] cap: the body
    /// takes this height and is not wrapped in a scroll area, so it scrolls its own panes. For
    /// the large settings dialogs.
    pub fn body_height(mut self, height: f32) -> Self {
        self.body_height = Some(height);
        self
    }

    /// The tallest a scrolling body may get, in px, instead of [`BODY_MAX_HEIGHT`]. The dialog
    /// still shrinks to its content when the content is shorter.
    pub fn body_max_height(mut self, height: f32) -> Self {
        self.body_max_height = Some(height);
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
    stack([base, layer(dialog, on_dismiss)]).into()
}

/// The layer of `dialog` alone (scrim and box), for a caller that stacks it with its content
/// itself. A view must keep the same stack at its root whether or not a dialog is open: a
/// different root rebuilds the widget tree below it, and the scroll offsets in it reset.
pub fn layer<'a, M: Clone + 'a>(dialog: Dialog<'a, M>, on_dismiss: Option<M>) -> Element<'a, M> {
    let boxed = opaque(motion::appear(dialog_box(dialog, on_dismiss.clone())));
    let centred = container(boxed)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Horizontal::Center)
        .align_y(Vertical::Center);
    // Tagged as an overlay layer for the drive (no drawing, no layout change).
    // The shield captures mouse and wheel input the dialog leaves, so the base under the
    // scrim cannot scroll or react while the dialog is open.
    let layer = accessible::tagged(
        stack([scrim(on_dismiss), centred.into()]),
        accessible::OverlayLayer,
    );
    super::input_shield::shield(layer)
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

/// The scrim's colour: `gray_1400` at [`SCRIM_ALPHA`].
fn scrim_colour(tokens: &Tokens) -> Color {
    Color {
        a: SCRIM_ALPHA,
        ..tokens.colors.gray_1400
    }
}

/// The dimmed layer over the base. Opaque, so the base gets no click. The colour fades in
/// behind the layer ([`motion::backdrop`]).
fn scrim<'a, M: Clone + 'a>(on_dismiss: Option<M>) -> Element<'a, M> {
    let colour = scrim_colour(&theme::active());
    let area = container(Space::new().width(Length::Fill).height(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fill);
    let layer: Element<'a, M> = match scrim_for(on_dismiss) {
        Scrim::Dismiss(message) => mouse_area(area).on_press(message).into(),
        Scrim::Block => area.into(),
    };
    motion::backdrop(opaque(layer), colour)
}

/// The box: title row, body, buttons on the right, inside a glass ring. The ring is at most
/// `dialog.width` wide, the box fills it.
fn dialog_box<'a, M: Clone + 'a>(dialog: Dialog<'a, M>, on_dismiss: Option<M>) -> Element<'a, M> {
    let tokens = theme::active();
    let space = tokens.space;
    let radius = tokens.radius.xl;
    // The box is opaque even in a glass theme (whose canvas is translucent): the screen behind
    // must not show through its text. The translucent ring keeps the glass look on the edges.
    let surface = Color {
        a: 1.0,
        ..tokens.colors.bg_canvas_default
    };
    let ring = tokens.colors.alpha_gray_200;
    let shadow = tokens.shadow.raised;

    // One line that ends with an ellipsis: a long name (a room or space title) stays in the row.
    let title = ellipsis(dialog.title)
        .size(tokens.font.size_heading_md)
        .font(fonts::weight(tokens.font.weight_semibold))
        .color(tokens.colors.text_primary);
    let header: Element<'a, M> = if dialog.close_button {
        row![title, close_button(on_dismiss)]
            .spacing(space.x2)
            .align_y(Vertical::Top)
            .into()
    } else {
        title.into()
    };

    let max_body_height = dialog.body_max_height.unwrap_or(BODY_MAX_HEIGHT);
    let body = match dialog.body_height {
        // A fixed body is a large dialog (the settings) whose panes scroll on their own: a scroll
        // area around them would add a second scrollbar.
        Some(height) => container(dialog.body)
            .width(Length::Fill)
            .height(Length::Fixed(height)),
        None => container(
            super::scroll::vertical(dialog.body)
                .width(Length::Fill)
                .height(Length::Shrink),
        )
        .width(Length::Fill)
        .max_height(max_body_height),
    };
    let heading = column![header, body].spacing(space.x6);
    let content: Element<'a, M> =
        match button_row(dialog.secondary, dialog.primary, dialog.destructive_primary) {
            Some(buttons) => column![heading, buttons].spacing(space.x8).into(),
            None => heading.into(),
        };

    let boxed = container(content)
        .width(Length::Fill)
        .padding([space.x8, space.x10])
        .style(move |_| container::Style {
            background: Some(Background::Color(surface)),
            border: Border {
                radius: radius.into(),
                ..Border::default()
            },
            ..container::Style::default()
        });
    let boxed = shadowed(boxed, shadow, radius);

    container(boxed)
        .width(Length::Fill)
        .max_width(dialog.width)
        .padding(RING)
        .style(move |_| container::Style {
            background: Some(Background::Color(ring)),
            border: Border {
                radius: (radius + RING).into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
        .into()
}

/// The close button of a dialog, with its accessible name and tooltip (as
/// [`super::icon::icon_button_labelled`]). `None` draws it disabled.
fn close_button<'a, M: Clone + 'a>(on_dismiss: Option<M>) -> Element<'a, M> {
    let label = t!("w5-action-close");
    tooltip(
        accessible::labelled(close_trigger(on_dismiss), &label),
        &label,
        Position::Bottom,
    )
}

/// The close button as a [`Button`] (Element's customised cancel button): a [`CLOSE_SIDE`]
/// circle with the glyph centred. The glyph is `icon_secondary`, or `icon_disabled` when
/// `on_press` is `None`. The background is `bg_subtle_secondary` at rest and
/// `bg_subtle_primary` when hovered or pressed.
fn close_trigger<'a, M: Clone + 'a>(on_press: Option<M>) -> Button<'a, M> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let glyph = if on_press.is_some() {
        colors.icon_secondary
    } else {
        colors.icon_disabled
    };
    let rest = colors.bg_subtle_secondary;
    let active = colors.bg_subtle_primary;
    let radius = tokens.radius.full;
    iced::widget::button(container(icon::icon(Icon::Close, CLOSE_SIZE, glyph)).center(Length::Fill))
        .width(CLOSE_SIDE)
        .height(CLOSE_SIDE)
        .padding(0)
        .on_press_maybe(on_press)
        .style(move |_: &iced::Theme, status| {
            let background = match status {
                Status::Hovered | Status::Pressed => active,
                Status::Active | Status::Disabled => rest,
            };
            button_style::Style {
                background: Some(Background::Color(background)),
                text_color: glyph,
                border: Border {
                    radius: radius.into(),
                    ..Border::default()
                },
                ..button_style::Style::default()
            }
        })
}

/// The buttons of the dialog, or `None` when there are none. They are laid out for the width
/// of the box at view time (see [`buttons_in`]).
fn button_row<'a, M: Clone + 'a>(
    secondary: Option<(String, Option<M>)>,
    primary: Option<(String, Option<M>)>,
    destructive: bool,
) -> Option<Element<'a, M>> {
    if secondary.is_none() && primary.is_none() {
        return None;
    }
    Some(
        responsive(move |size| {
            buttons_in(size.width, secondary.clone(), primary.clone(), destructive)
        })
        .height(Length::Shrink)
        .into(),
    )
}

/// The buttons for a box `width` px wide: side by side, right-aligned, the secondary one then
/// the primary one, when they fit; otherwise stacked full width, the primary one first (as
/// Element does). Labels never wrap.
fn buttons_in<'a, M: Clone + 'a>(
    width: f32,
    secondary: Option<(String, Option<M>)>,
    primary: Option<(String, Option<M>)>,
    destructive: bool,
) -> Element<'a, M> {
    let tokens = theme::active();
    let spacing = tokens.space.x4;
    let labels: Vec<&str> = secondary
        .iter()
        .chain(primary.iter())
        .map(|(label, _)| label.as_str())
        .collect();
    let primary_kind = if destructive {
        button::Kind::DestructivePrimary
    } else {
        button::Kind::Primary
    };

    if buttons_fit(&labels, width, &tokens) {
        let mut buttons = row![Space::new().width(Length::Fill)]
            .spacing(spacing)
            .align_y(Vertical::Center);
        if let Some((label, message)) = secondary {
            buttons = buttons.push(button::secondary(&label, message));
        }
        if let Some((label, message)) = primary {
            buttons = buttons.push(button::sized(
                primary_kind,
                &label,
                message,
                button::Size::Medium,
            ));
        }
        return buttons.into();
    }

    let mut stacked: Vec<Element<'a, M>> = Vec::new();
    if let Some((label, message)) = primary {
        stacked.push(button::wide(primary_kind, &label, message, button::Size::Medium).into());
    }
    if let Some((label, message)) = secondary {
        stacked.push(
            button::wide(
                button::Kind::Secondary,
                &label,
                message,
                button::Size::Medium,
            )
            .into(),
        );
    }
    column(stacked).spacing(spacing).width(Length::Fill).into()
}

/// Whether the buttons with `labels` fit side by side in `width` px. Each button is its label
/// (about [`GLYPH_EM`] em per glyph at the medium size) plus its side padding, with the gaps
/// between them.
fn buttons_fit(labels: &[&str], width: f32, tokens: &Tokens) -> bool {
    let glyph = tokens.font.size_body_md * GLYPH_EM;
    let side = 2.0 * tokens.space.x4;
    let gaps = tokens.space.x4 * labels.len().saturating_sub(1) as f32;
    let needed: f32 = labels
        .iter()
        .map(|label| label.chars().count() as f32 * glyph + side)
        .sum();
    needed + gaps <= width
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::fonts::text;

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
    fn dialog_body_height_is_unset_by_default() {
        let plain: Dialog<'_, u8> = Dialog::new("t", text("b"));
        assert_eq!(plain.body_height, None);
        assert_eq!(plain.body_max_height, None);
        let tall: Dialog<'_, u8> = Dialog::new("t", text("b")).body_height(640.0);
        assert_eq!(tall.body_height, Some(640.0));
        let capped: Dialog<'_, u8> = Dialog::new("t", text("b")).body_max_height(700.0);
        assert_eq!(capped.body_max_height, Some(700.0));
    }

    #[test]
    fn modal_dismiss_message_only_when_given() {
        assert!(matches!(scrim_for(Some(7_u8)), Scrim::Dismiss(7)));
        assert!(matches!(scrim_for::<u8>(None), Scrim::Block));
    }

    #[test]
    fn buttons_stack_only_when_they_do_not_fit() {
        let tokens = Tokens::dark();
        assert!(buttons_fit(&["Cancel", "Set up"], DEFAULT_WIDTH, &tokens));
        let long = "Cancel and sign out of every session";
        assert!(!buttons_fit(&[long, "Set up"], 300.0, &tokens));
        assert!(buttons_fit(&[long, "Set up"], 800.0, &tokens));
    }

    #[test]
    fn scrim_is_element_backdrop() {
        let tokens = Tokens::default();
        let scrim = scrim_colour(&tokens);
        assert_eq!(scrim.a, 0.3);
        assert_eq!(
            scrim,
            Color {
                a: 0.3,
                ..tokens.colors.gray_1400
            }
        );
    }
}
