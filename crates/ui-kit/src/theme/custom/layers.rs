//! The look of the enabled themes, stacked over the app's standard colours.
//!
//! Most themes set a background and a few colours, and leave the rest (the username colours, the
//! errors, the badges) to the standard palette. That palette must suit the background that is seen,
//! not the light or dark mode of the system: a dark theme in light mode stands on the dark palette.
//! So the background decides:
//!
//! - The one that is seen, once every theme is applied, chooses the light or the dark palette under
//!   the whole stack. High contrast stays as set.
//! - A see-through background counts as its own colour. One that hardly colours what is behind it (a
//!   picture whose colours are not known here) says nothing: the text on it does.
//! - Themes that set no background leave the mode of the system in charge.
//! - What a theme sets by name is never replaced by the palette. A look made in the editor is
//!   derived from its background: under a theme with a background of its own, only its accent and
//!   its links are left.

use std::borrow::Cow;

use super::{CustomTheme, apply, recipe};
use crate::theme::colour::{is_light, opaque};
use crate::theme::tokens::{Colors, Tokens};

/// Under this alpha, a background says little about what is seen.
const SEEN_ALPHA: f32 = 0.3;

/// The themes ready to be shown, from [`settle`].
pub struct Layers<'a> {
    /// The standard colours under the themes.
    base: Tokens,
    /// The themes, as they are shown together.
    themes: Vec<Cow<'a, CustomTheme>>,
}

impl Layers<'_> {
    /// The look of every theme.
    pub fn tokens(&self) -> Tokens {
        self.under(self.themes.len())
    }

    /// The look under the theme at `index`: the one of the themes before it.
    pub fn under(&self, index: usize) -> Tokens {
        let mut tokens = self.base.clone();
        for theme in self.themes.iter().take(index) {
            tokens = layer(&tokens, theme);
        }
        tokens
    }
}

/// Chooses what `themes`, in list order, stand on (see the module note). `base` is the app's look
/// without a theme.
pub fn settle<'a>(base: &Tokens, themes: &[&'a CustomTheme]) -> Layers<'a> {
    let mut shown: Vec<Cow<'a, CustomTheme>> = Vec::with_capacity(themes.len());
    let mut covered = false;
    for theme in themes.iter().rev() {
        shown.push(match &theme.recipe {
            Some(recipe) if covered => Cow::Owned(CustomTheme {
                recipe: Some(recipe.covered()),
                ..(*theme).clone()
            }),
            _ => Cow::Borrowed(theme),
        });
        covered = covered || has_background(theme);
    }
    shown.reverse();
    let mut layers = Layers {
        base: base.clone(),
        themes: shown,
    };
    let dark = is_dark(&base.colors);
    if shows_dark(&layers.tokens().colors, &base.colors) != dark {
        layers.base.colors = opposite(&base.colors, dark);
        layers.base.shadow = crate::theme::tokens::Shadows::from_colors(&layers.base.colors);
    }
    layers
}

fn layer(under: &Tokens, theme: &CustomTheme) -> Tokens {
    apply(under, &[&recipe::resolved(theme, under)])
}

fn is_dark(colours: &Colors) -> bool {
    !is_light(opaque(colours.bg_canvas_default))
}

/// Whether the look `seen` over `base` is a dark one.
fn shows_dark(seen: &Colors, base: &Colors) -> bool {
    let canvas = seen.bg_canvas_default;
    if opaque(canvas) == opaque(base.bg_canvas_default) {
        is_dark(base)
    } else if canvas.a < SEEN_ALPHA {
        is_light(opaque(seen.text_primary))
    } else {
        is_dark(seen)
    }
}

/// Whether the theme sets the background, whatever is under it.
fn has_background(theme: &CustomTheme) -> bool {
    [Tokens::light(), Tokens::dark()].iter().any(|base| {
        opaque(layer(base, theme).colors.bg_canvas_default) != opaque(base.colors.bg_canvas_default)
    })
}

/// The palette of the other mode, with the contrast of `colours`.
fn opposite(colours: &Colors, dark: bool) -> Colors {
    let high = *colours == Tokens::light_hc().colors || *colours == Tokens::dark_hc().colors;
    match (dark, high) {
        (true, false) => Tokens::light(),
        (true, true) => Tokens::light_hc(),
        (false, false) => Tokens::dark(),
        (false, true) => Tokens::dark_hc(),
    }
    .colors
}

#[cfg(test)]
mod tests;
