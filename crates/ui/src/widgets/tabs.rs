//! Tab bars (W5.3c): a horizontal row of tabs, underlined under the selected one, and a
//! vertical list for a settings sidebar, where the selected row is filled.
//!
//! [`tabs`] and [`vertical`] take the [`Tab`]s, the selected id, and the function that turns a
//! chosen id into the screen's message. A click on an enabled tab sends `on_select(id)`; a
//! disabled tab sends nothing and is drawn muted. The selection itself is the screen's state.
//!
//! - Hover: a tinted background on the enabled tab under the pointer.
//! - Keyboard: no focus and no arrow keys. Buttons take no keyboard focus in iced 0.14 (D24),
//!   so a tab bar cannot be driven from the keyboard yet (W5.13). Not faked here.
//!
//! Colours come from the active tokens: the selected tab uses `text_action_accent` with its
//! underline; the selected row of a vertical list is filled with `bg_subtle_secondary`.

use std::sync::Arc;

use iced::widget::button::{self, Status};
use iced::widget::{Space, button as button_widget, column, container, row, text};
use iced::{Background, Border, Color, Element, Length};

use super::icon::{Icon, icon};
use crate::theme::{self, Tokens, fonts};

/// Height of the underline of a selected horizontal tab (px).
const UNDERLINE: f32 = 2.0;

/// Size of a tab's icon (px).
const ICON_SIZE: f32 = 20.0;

/// One tab of a bar: its id, label, optional icon, and whether a click on it does anything.
#[derive(Debug, Clone)]
pub struct Tab<'a, Id> {
    pub id: Id,
    pub label: &'a str,
    pub icon: Option<Icon>,
    /// `false` draws the tab muted and sends no message on a click.
    pub enabled: bool,
}

impl<'a, Id> Tab<'a, Id> {
    /// An enabled tab.
    pub fn new(id: Id, label: &'a str, icon: Option<Icon>) -> Self {
        Self {
            id,
            label,
            icon,
            enabled: true,
        }
    }

    /// Sets whether the tab can be chosen.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

/// How the tabs are laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Orientation {
    Horizontal,
    Vertical,
}

/// A horizontal tab bar. The tabs are in a row; the one with `selected` id is underlined.
pub fn tabs<'a, Id, M>(
    items: &[Tab<'_, Id>],
    selected: &Id,
    on_select: impl Fn(Id) -> M,
) -> Element<'a, M>
where
    Id: Clone + PartialEq,
    M: Clone + 'a,
{
    bar(Orientation::Horizontal, items, selected, on_select)
}

/// A vertical tab list, for a sidebar: the selected row is filled.
pub fn vertical<'a, Id, M>(
    items: &[Tab<'_, Id>],
    selected: &Id,
    on_select: impl Fn(Id) -> M,
) -> Element<'a, M>
where
    Id: Clone + PartialEq,
    M: Clone + 'a,
{
    bar(Orientation::Vertical, items, selected, on_select)
}

fn bar<'a, Id, M>(
    orientation: Orientation,
    items: &[Tab<'_, Id>],
    selected: &Id,
    on_select: impl Fn(Id) -> M,
) -> Element<'a, M>
where
    Id: Clone + PartialEq,
    M: Clone + 'a,
{
    let tokens = theme::active();
    let tabs: Vec<Element<'a, M>> = items
        .iter()
        .map(|item| {
            tab(
                &tokens,
                orientation,
                item.label,
                item.icon,
                item.id == *selected,
                item.enabled,
                item.enabled.then(|| on_select(item.id.clone())),
            )
        })
        .collect();
    match orientation {
        Orientation::Horizontal => row(tabs).spacing(tokens.space.x4).into(),
        Orientation::Vertical => column(tabs).width(Length::Fill).into(),
    }
}

/// One tab: a button with its icon and label, and the underline when horizontal. `message`
/// is `None` for a disabled tab.
fn tab<'a, M: Clone + 'a>(
    tokens: &Arc<Tokens>,
    orientation: Orientation,
    label: &str,
    glyph: Option<Icon>,
    selected: bool,
    enabled: bool,
    message: Option<M>,
) -> Element<'a, M> {
    let resting = look(tokens, orientation, selected, enabled, false);
    let ink = resting.ink;
    let weight = if selected {
        tokens.font.weight_semibold
    } else {
        tokens.font.weight_regular
    };
    let mut line = row![]
        .spacing(tokens.space.x2)
        .align_y(iced::alignment::Vertical::Center);
    if let Some(glyph) = glyph {
        line = line.push(icon(glyph, ICON_SIZE, ink));
    }
    line = line.push(
        text(label.to_owned())
            .size(tokens.font.size_body_md)
            .font(fonts::weight(weight))
            .color(ink),
    );
    let body: Element<'a, M> = match orientation {
        Orientation::Horizontal => column![line, underline(resting.underline)]
            .align_x(iced::alignment::Horizontal::Center)
            .into(),
        Orientation::Vertical => line.width(Length::Fill).into(),
    };

    let tokens = Arc::clone(tokens);
    let width = match orientation {
        Orientation::Horizontal => Length::Shrink,
        Orientation::Vertical => Length::Fill,
    };
    let radius = tokens.radius.md;
    button_widget(body)
        .width(width)
        .padding([tokens.space.x2, tokens.space.x4])
        .on_press_maybe(message)
        .style(move |_, status| {
            let look = look(&tokens, orientation, selected, enabled, is_hovered(status));
            button::Style {
                background: look.background.map(Background::Color),
                text_color: look.ink,
                border: Border {
                    radius: radius.into(),
                    ..Border::default()
                },
                ..button::Style::default()
            }
        })
        .into()
}

/// The underline under a horizontal tab: a bar of [`UNDERLINE`] px, transparent when `None`,
/// so the height does not change with the selection.
fn underline<'a, M: 'a>(colour: Option<Color>) -> Element<'a, M> {
    container(Space::new().width(Length::Fill).height(UNDERLINE))
        .style(move |_| container::Style {
            background: colour.map(Background::Color),
            ..container::Style::default()
        })
        .into()
}

/// Whether the pointer is over the tab.
fn is_hovered(status: Status) -> bool {
    matches!(status, Status::Hovered | Status::Pressed)
}

/// The colours of one tab in one state.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Look {
    /// The fill behind the tab, `None` for transparent.
    background: Option<Color>,
    /// The colour of the label and the icon.
    ink: Color,
    /// The underline, horizontal tabs only. `None` for no underline.
    underline: Option<Color>,
}

/// The look of a tab with the given state. Pure, so it can be tested. A disabled tab is muted
/// whatever its selection, and takes no hover tint.
fn look(
    tokens: &Tokens,
    orientation: Orientation,
    selected: bool,
    enabled: bool,
    hovered: bool,
) -> Look {
    let c = &tokens.colors;
    let hovered = hovered && enabled;
    match orientation {
        Orientation::Horizontal => Look {
            background: hovered.then_some(c.bg_action_tertiary_hovered),
            ink: if !enabled {
                c.text_disabled
            } else if selected {
                c.text_action_accent
            } else {
                c.text_secondary
            },
            underline: selected.then_some(if enabled {
                c.text_action_accent
            } else {
                c.text_disabled
            }),
        },
        Orientation::Vertical => Look {
            background: if selected {
                Some(c.bg_subtle_secondary)
            } else {
                hovered.then_some(c.bg_action_tertiary_hovered)
            },
            ink: if !enabled {
                c.text_disabled
            } else if selected {
                c.text_primary
            } else {
                c.text_secondary
            },
            underline: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_selected_style_differs() {
        let tokens = Tokens::default();
        for orientation in [Orientation::Horizontal, Orientation::Vertical] {
            let selected = look(&tokens, orientation, true, true, false);
            let other = look(&tokens, orientation, false, true, false);
            assert_ne!(
                selected, other,
                "{orientation:?}: selected looks like the rest"
            );
            assert_ne!(
                selected.ink, other.ink,
                "{orientation:?}: same label colour"
            );
        }
        let horizontal = look(&tokens, Orientation::Horizontal, true, true, false);
        assert_eq!(horizontal.underline, Some(tokens.colors.text_action_accent));
        assert_eq!(
            look(&tokens, Orientation::Horizontal, false, true, false).underline,
            None
        );
        let vertical = look(&tokens, Orientation::Vertical, true, true, false);
        assert_eq!(vertical.background, Some(tokens.colors.bg_subtle_secondary));
        assert_eq!(vertical.underline, None);
    }

    #[test]
    fn hover_tints_an_unselected_tab() {
        let tokens = Tokens::default();
        for orientation in [Orientation::Horizontal, Orientation::Vertical] {
            let hovered = look(&tokens, orientation, false, true, true);
            assert_eq!(
                hovered.background,
                Some(tokens.colors.bg_action_tertiary_hovered)
            );
            assert_eq!(
                look(&tokens, orientation, false, true, false).background,
                None
            );
        }
    }

    #[test]
    fn disabled_tab_is_muted_and_not_tinted() {
        let tokens = Tokens::default();
        for orientation in [Orientation::Horizontal, Orientation::Vertical] {
            let muted = look(&tokens, orientation, false, false, true);
            assert_eq!(muted.ink, tokens.colors.text_disabled);
            assert_eq!(muted.background, None, "{orientation:?}: tinted on hover");
            assert_ne!(
                muted.ink,
                look(&tokens, orientation, false, true, false).ink,
                "{orientation:?}: disabled looks enabled"
            );
        }
    }
}
