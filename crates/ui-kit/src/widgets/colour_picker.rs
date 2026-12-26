//! Colour picker: a square for how strong and how bright the colour is, a bar for its hue, and a
//! field for its code. The caller keeps a [`State`] while the picker is open, gives it the
//! [`Event`]s of [`State::view`] and gets the colours back from [`State::update`].
//!
//! The code is accepted with or without `#`, in 3 or 6 digits, or in the forms a theme file takes.
//! A drag gives at most one colour per frame (see [`super::pad`]).

use core_api::extras::ThemeText;
use iced::widget::{Space, column, container, row};
use iced::{Alignment, Background, Border, Color, Element, Length};

use super::pad::{Face, pad};
use super::text_field::text_field;
use crate::t;
use crate::theme;
use crate::theme::colour::{self, Hsv};

/// Height of the square, in px.
const SQUARE: f32 = 150.0;
/// Height of the hue bar, in px.
const BAR: f32 = 18.0;
/// The longest code kept, in characters: a pasted page is not.
const MAX_CODE: usize = 40;

/// The colour shown and the code typed.
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    /// The axes, kept so the hue does not jump when the colour passes through a grey.
    hsv: Hsv,
    /// The code, as typed or as the last move gave it.
    code: String,
}

/// What the user did.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Moved a handle.
    Moved(Hsv),
    /// Ended a drag or a key press.
    Released,
    /// Typed or pasted a code. Not in its `Debug` form: anything may be pasted.
    Typed(ThemeText),
    /// Pressed Enter in the code field.
    Submitted,
}

/// What an [`Event`] changed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    /// Nothing: a code that is not whole yet.
    None,
    /// The colour.
    Colour(Color),
    /// The change just made is over: the next one is another step.
    Done,
}

impl State {
    /// A picker on `colour`.
    pub fn new(colour: Color) -> Self {
        Self {
            hsv: Hsv::of(colour),
            code: colour::hex(colour),
        }
    }

    /// The colour shown.
    pub fn colour(&self) -> Color {
        colour::stored(self.hsv.colour())
    }

    /// Shows `colour`, set outside the picker (an undo, a preset).
    pub fn set(&mut self, colour: Color) {
        if colour::hex(colour) != colour::hex(self.colour()) {
            self.hsv = self.hsv.moved_to(colour);
            self.code = colour::hex(colour);
        }
    }

    /// Applies what the user did.
    pub fn update(&mut self, event: Event) -> Change {
        match event {
            Event::Moved(hsv) => {
                self.hsv = hsv;
                self.code = colour::hex(self.colour());
                Change::Colour(self.colour())
            }
            Event::Released => Change::Done,
            Event::Typed(code) => {
                self.code = code.0.chars().take(MAX_CODE).collect();
                // Three and four digits are a colour, but most often the start of a longer one: they
                // wait for Enter.
                let digits = self.code.trim().trim_start_matches('#').chars().count();
                if matches!(digits, 3 | 4) {
                    return Change::None;
                }
                self.take_code()
            }
            Event::Submitted => match self.take_code() {
                Change::Colour(colour) => {
                    self.code = colour::hex(colour);
                    Change::Colour(colour)
                }
                other => other,
            },
        }
    }

    /// The colour of the code, if it is one.
    fn take_code(&mut self) -> Change {
        match colour::typed(&self.code) {
            Some(colour) => {
                self.hsv = self.hsv.moved_to(colour);
                Change::Colour(colour)
            }
            None => Change::None,
        }
    }

    /// Whether the code cannot become a colour by typing more.
    fn is_wrong(&self) -> bool {
        let code = self.code.trim().trim_start_matches('#');
        let hex = code.chars().all(|c| c.is_ascii_hexdigit());
        colour::typed(&self.code).is_none()
            && (code.chars().count() > 6 || (!hex && !"rgba(".starts_with(&code.to_lowercase())))
    }

    /// The picker of the colour called `name` in the accessible labels.
    pub fn view<'a>(&self, name: &str) -> Element<'a, Event> {
        let tokens = theme::active();
        let hsv = self.hsv;
        let percent = |value: f32| (value * 100.0).round().to_string();
        let square = pad(
            Face::Square { hue: hsv.h },
            (hsv.s, hsv.v),
            &t!(
                "w5-colour-picker-square",
                name = name,
                strength = percent(hsv.s),
                brightness = percent(hsv.v)
            ),
            SQUARE,
            move |(s, v)| Event::Moved(Hsv { s, v, ..hsv }),
            Event::Released,
        );
        let bar = pad(
            Face::Hues,
            (hsv.h / 360.0, 0.5),
            &t!(
                "w5-colour-picker-hue",
                name = name,
                hue = hsv.h.round().to_string()
            ),
            BAR,
            // The two ends are the same red: the handle stays at the end it was dragged to.
            move |(x, _)| {
                Event::Moved(Hsv {
                    h: (x * 360.0).min(359.99),
                    ..hsv
                })
            },
            Event::Released,
        );
        let mut code = text_field(
            None,
            &self.code,
            &t!("w5-colour-picker-code-example"),
            |code| Event::Typed(ThemeText(code)),
        )
        .on_submit(Event::Submitted);
        if self.is_wrong() {
            code = code.error(&t!("w5-colour-picker-code-wrong"));
        }
        let code = super::accessible::labelled(code, &t!("w5-colour-picker-code"));
        column![
            square,
            bar,
            row![swatch(self.colour(), 36.0), code]
                .spacing(tokens.space.x2)
                .align_y(Alignment::Start),
        ]
        .spacing(tokens.space.x3)
        .width(Length::Fill)
        .into()
    }
}

/// A disc of `colour`, `size` px wide, with an outline so it shows on a panel of its own colour.
pub fn swatch<'a, M: 'a>(colour: Color, size: f32) -> Element<'a, M> {
    let line = theme::active().colors.border_interactive_primary;
    container(Space::new())
        .width(size)
        .height(size)
        .style(move |_| container::Style {
            background: Some(Background::Color(colour)),
            border: Border {
                color: line,
                width: 1.0,
                radius: (size / 2.0).into(),
            },
            ..container::Style::default()
        })
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn green() -> State {
        State::new(theme::Tokens::dark().colors.green_900)
    }

    #[test]
    fn a_pasted_code_is_taken_with_and_without_the_hash() {
        for (before, code, after) in [
            ("", "7aa2f7", ""),
            ("#", "7AA2F7", ""),
            (" #", "7aa2f7", "\n"),
        ] {
            let mut state = green();
            let typed = format!("{before}{code}{after}");
            let Change::Colour(colour) = state.update(Event::Typed(ThemeText(typed))) else {
                panic!("{code}: no colour");
            };
            assert_eq!(colour::hex(colour), colour::hex(state.colour()));
            assert_eq!(colour::hex(colour).trim_start_matches('#'), "7aa2f7");
            assert!(!state.is_wrong());
        }
    }

    #[test]
    fn a_code_being_typed_changes_nothing_until_it_is_whole() {
        let mut state = green();
        let before = state.colour();
        for code in ["", "#", "7", "7a", "7aa", "7aa2", "7aa2f"] {
            assert_eq!(
                state.update(Event::Typed(ThemeText(code.to_owned()))),
                Change::None
            );
            assert_eq!(state.colour(), before);
            assert!(!state.is_wrong(), "{code}");
        }
        assert!(matches!(
            state.update(Event::Typed(ThemeText("7aa2f7".to_owned()))),
            Change::Colour(_)
        ));
    }

    #[test]
    fn three_digits_wait_for_enter() {
        let mut state = green();
        state.update(Event::Typed(ThemeText("f00".to_owned())));
        assert!(matches!(state.update(Event::Submitted), Change::Colour(_)));
        assert_eq!(state.code.trim_start_matches('#'), "ff0000");
    }

    #[test]
    fn a_wrong_code_is_said_and_a_huge_one_is_cut() {
        let mut state = green();
        state.update(Event::Typed(ThemeText("blue".to_owned())));
        assert!(state.is_wrong());
        state.update(Event::Typed(ThemeText("a".repeat(100_000))));
        assert_eq!(state.code.len(), MAX_CODE);
        assert!(state.is_wrong());
    }

    #[test]
    fn a_move_writes_the_code_and_keeps_the_hue() {
        let mut state = green();
        let hue = state.hsv.h;
        state.update(Event::Moved(Hsv {
            h: hue,
            s: 0.0,
            v: 0.5,
        }));
        assert_eq!(state.code, colour::hex(state.colour()));
        state.set(state.colour());
        assert_eq!(state.hsv.h, hue);
    }
}
