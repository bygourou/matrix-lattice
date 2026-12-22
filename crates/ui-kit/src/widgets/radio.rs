//! Radio group (W5.3b): one choice among labelled options, listed vertically. Colours come
//! from the tokens active when the group is built.
//!
//! A disabled group ([`radio_group_disabled`]) is drawn by hand: iced 0.14 has no disabled
//! radio button, and a `Radio` always publishes its choice on press. Without a `Radio`, the
//! disabled options send nothing.
//!
//! Not keyboard reachable in iced 0.14: known gap, tracked in plan W5 5.13.

use crate::theme::fonts::text;
use iced::widget::radio::{Radio, Status, Style};
use iced::widget::{Space, column, container, row};
use iced::{Alignment, Background, Border, Color, Element, Length};

use crate::theme::{self, Tokens};

/// Width of the outline of a radio button, in px.
const BORDER_WIDTH: f32 = 1.0;

/// Diameter of a disabled radio button, in px: iced's default size of a `Radio`, so both
/// kinds of option line up.
const DIAMETER: f32 = 16.0;

/// One radio button per option, in order; the one equal to `selected` is marked. Choosing an
/// option sends `on_select` with its value.
pub fn radio_group<'a, M, V>(
    options: &[(V, &str)],
    selected: Option<V>,
    on_select: impl Fn(V) -> M + 'a,
) -> Element<'a, M>
where
    M: Clone + 'a,
    V: Eq + Copy + 'a,
{
    radio_group_disabled(options, selected, on_select, false)
}

/// [`radio_group`], or a group that is `disabled`: its options show the disabled style and
/// send nothing, `on_select` is never called.
pub fn radio_group_disabled<'a, M, V>(
    options: &[(V, &str)],
    selected: Option<V>,
    on_select: impl Fn(V) -> M + 'a,
    disabled: bool,
) -> Element<'a, M>
where
    M: Clone + 'a,
    V: Eq + Copy + 'a,
{
    let tokens = theme::active();
    let spacing = tokens.space.x2;
    let size = tokens.font.size_root;
    let items: Vec<Element<'a, M>> = options
        .iter()
        .map(|&(value, label)| {
            if disabled {
                // iced marks the option whose value equals `selected`.
                return disabled_option(&tokens, label, Some(value) == selected);
            }
            let style_tokens = tokens.clone();
            // iced marks the option whose value equals `selected`.
            Radio::new(label, value, selected, &on_select)
                .text_size(size)
                .font(theme::fonts::text_font())
                .spacing(spacing)
                .style(move |_, status| style_colours(&style_tokens, status))
                .into()
        })
        .collect();
    column(items).spacing(spacing).into()
}

/// One option of a disabled group: a circle (with its dot when selected) and the label, in the
/// disabled colours. It has no handler, so a press does nothing.
fn disabled_option<'a, M: 'a>(tokens: &Tokens, label: &str, is_selected: bool) -> Element<'a, M> {
    let colours = &tokens.colors;
    let diameter = DIAMETER;
    let dot_diameter = diameter / 2.0;
    let dot_colour = if is_selected {
        colours.bg_action_primary_disabled
    } else {
        Color::TRANSPARENT
    };
    let dot = container(Space::new().width(dot_diameter).height(dot_diameter)).style(move |_| {
        container::Style {
            background: Some(Background::Color(dot_colour)),
            border: Border {
                radius: (dot_diameter / 2.0).into(),
                ..Border::default()
            },
            ..container::Style::default()
        }
    });
    let circle = container(dot).center(Length::Fixed(diameter)).style({
        let border = colours.border_disabled;
        let fill = colours.bg_canvas_disabled;
        move |_| container::Style {
            background: Some(Background::Color(fill)),
            border: Border {
                color: border,
                width: BORDER_WIDTH,
                radius: (diameter / 2.0).into(),
            },
            ..container::Style::default()
        }
    });
    row![
        circle,
        text(label.to_owned())
            .size(tokens.font.size_root)
            .color(colours.text_disabled),
    ]
    .spacing(tokens.space.x2)
    .align_y(Alignment::Center)
    .into()
}

/// The iced style of a radio button in `status`: the dot shows only when selected, and the
/// outline is stronger under the pointer.
pub fn style_colours(tokens: &Tokens, status: Status) -> Style {
    let colours = &tokens.colors;
    let (is_selected, hovered) = match status {
        Status::Active { is_selected } => (is_selected, false),
        Status::Hovered { is_selected } => (is_selected, true),
    };
    let dot = if is_selected {
        colours.bg_action_primary_rest
    } else {
        Color::TRANSPARENT
    };
    Style {
        background: Background::Color(colours.bg_canvas_default),
        dot_color: dot,
        border_width: BORDER_WIDTH,
        border_color: if hovered {
            colours.border_interactive_hovered
        } else {
            colours.border_interactive_primary
        },
        text_color: Some(colours.text_primary),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn radio_selected_dot_differs_from_unselected() {
        let tokens = Tokens::light();
        let selected = style_colours(&tokens, Status::Active { is_selected: true });
        let unselected = style_colours(&tokens, Status::Active { is_selected: false });
        assert_eq!(selected.dot_color, tokens.colors.bg_action_primary_rest);
        assert_eq!(unselected.dot_color, Color::TRANSPARENT);
    }

    #[test]
    fn radio_hovered_outline_differs_from_rest() {
        let tokens = Tokens::light();
        let rest = style_colours(&tokens, Status::Active { is_selected: false });
        let hovered = style_colours(&tokens, Status::Hovered { is_selected: false });
        assert_ne!(rest.border_color, hovered.border_color);
        assert_eq!(
            hovered.border_color,
            tokens.colors.border_interactive_hovered
        );
    }

    #[derive(Debug, Clone, PartialEq)]
    enum Msg {
        Pick(u8),
    }

    /// A group of one option, wrapped with an id so a test can click its centre (the option).
    fn one_option_group(disabled: bool) -> Element<'static, Msg> {
        container(radio_group_disabled(
            &[(1u8, "Only")],
            None,
            Msg::Pick,
            disabled,
        ))
        .id("radio-group-test")
        .into()
    }

    #[test]
    fn a_click_on_an_enabled_option_sends_its_value() {
        let messages: Vec<Msg> = {
            let mut sim = iced_test::simulator(one_option_group(false));
            sim.click(iced_test::selector::id("radio-group-test"))
                .expect("the group is found");
            sim.into_messages().collect()
        };
        assert_eq!(messages, [Msg::Pick(1)]);
    }

    #[test]
    fn a_click_on_a_disabled_option_sends_nothing() {
        let messages: Vec<Msg> = {
            let mut sim = iced_test::simulator(one_option_group(true));
            sim.click(iced_test::selector::id("radio-group-test"))
                .expect("the group is found");
            sim.into_messages().collect()
        };
        assert!(messages.is_empty(), "{messages:?}");
    }
}
