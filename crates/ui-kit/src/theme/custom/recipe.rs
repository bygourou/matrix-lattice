//! The choices of the theme editor, kept with the theme they make: a background, a text, an accent
//! and a link colour, how far the panels stand out, how see-through they are. [`Recipe::overrides`]
//! turns them into token overrides with the derivation of [`super::paint`].
//!
//! A choice the user did not make leaves the theme's own colours alone, so a copy of a theme looks
//! exactly like it until something is changed.
//!
//! The recipe is applied again over the tokens the theme is shown on (see [`resolved`]): a theme that
//! sets no background follows the light and dark modes, and its choices are kept readable in the
//! mode they were not made in. Such a theme file also holds the overrides of the mode it was saved
//! in: an older version of the app, which does not know recipes, uses those.

use std::borrow::Cow;
use std::fmt;

use iced::Color;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

use super::paint::{self, Ramp, STRONG_CONTRAST, Scheme, css};
use super::{CustomTheme, TokenOverride, apply};
use crate::theme::colour::{self, TEXT_CONTRAST, contrast, is_light, opaque, readable};
use crate::theme::tokens::{Colors, Tokens};

/// The version of the derivation. A recipe of another version is not applied: the overrides saved
/// beside it are.
const VERSION: u32 = 1;
/// The most tokens a recipe keeps beside its choices. The app knows about 420.
const MAX_TOKENS: usize = 2000;
/// The panel contrast that changes nothing, in the middle of the slider.
pub const CONTRAST_NORMAL: u8 = 50;
/// The strongest panel contrast.
pub const CONTRAST_MAX: u8 = 100;
/// The least and the most see-through the panels of a theme with a picture or a gradient get, in
/// percent. Under the least the app shows them as see-through as that anyway (see the glass themes).
pub const TRANSPARENCY_MIN: u8 = 15;
/// See [`TRANSPARENCY_MIN`].
pub const TRANSPARENCY_MAX: u8 = 80;

/// Ready-made accent colours: their translation key, and the colour. Data, not UI.
pub const ACCENT_PRESETS: [(&str, Pick); 10] = [
    ("theme-editor-preset-green", Pick([13, 189, 139])),
    ("theme-editor-preset-teal", Pick([15, 148, 160])),
    ("theme-editor-preset-blue", Pick([30, 110, 220])),
    ("theme-editor-preset-indigo", Pick([84, 92, 226])),
    ("theme-editor-preset-purple", Pick([133, 72, 214])),
    ("theme-editor-preset-pink", Pick([214, 51, 132])),
    ("theme-editor-preset-red", Pick([214, 48, 49])),
    ("theme-editor-preset-orange", Pick([232, 104, 24])),
    ("theme-editor-preset-yellow", Pick([240, 180, 20])),
    ("theme-editor-preset-grey", Pick([110, 118, 130])),
];

/// A colour chosen in the editor. Written as `#rrggbb`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Pick(pub [u8; 3]);

impl Pick {
    /// The colour, opaque.
    pub fn colour(self) -> Color {
        let [r, g, b] = self.0;
        Color::from_rgb8(r, g, b)
    }
}

impl From<Color> for Pick {
    fn from(colour: Color) -> Self {
        let [r, g, b, _] = colour.into_rgba8();
        Self([r, g, b])
    }
}

impl fmt::Debug for Pick {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&colour::hex(self.colour()))
    }
}

impl Serialize for Pick {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&colour::hex(self.colour()))
    }
}

impl<'de> Deserialize<'de> for Pick {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = Cow::<'de, str>::deserialize(deserializer)?;
        colour::typed(&text)
            .map(Self::from)
            .ok_or_else(|| de::Error::custom("not a colour"))
    }
}

/// A colour the editor lets the user choose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The background of the app; the panels and everything on them follow.
    Background,
    /// The text.
    Text,
    /// The main buttons and what is selected.
    Accent,
    /// The links in the messages.
    Links,
}

impl Part {
    /// Every part, in the order the editor lists them.
    pub const ALL: [Self; 4] = [Self::Background, Self::Text, Self::Accent, Self::Links];
}

/// The choices made in the editor, and the theme's own colours they were made over. `None` is a
/// choice not made.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Recipe {
    /// The version of the derivation it was made for.
    version: u32,
    /// Whether the look it was made over was dark.
    dark: bool,
    /// The background colour.
    background: Option<Pick>,
    /// The text colour.
    text: Option<Pick>,
    /// The accent colour.
    accent: Option<Pick>,
    /// The link colour.
    links: Option<Pick>,
    /// How far the panels stand out, 0 to [`CONTRAST_MAX`]; [`CONTRAST_NORMAL`] changes nothing.
    contrast: Option<u8>,
    /// How see-through the panels are, in percent.
    transparency: Option<u8>,
    /// Whether the theme hides the picture, the gradient and the see-through panels of the themes
    /// under it.
    pub plain: bool,
    /// The theme's own overrides, under the choices.
    pub own: Vec<TokenOverride>,
    /// The overrides typed by hand: they win over the choices.
    pub manual: Vec<TokenOverride>,
}

impl Recipe {
    /// No choice yet, over the overrides of a theme.
    pub fn over(own: Vec<TokenOverride>) -> Self {
        Self {
            version: VERSION,
            own,
            ..Self::default()
        }
    }

    /// The recipe of `theme`, or a new one over its overrides.
    pub fn of(theme: &CustomTheme) -> Self {
        theme
            .recipe
            .clone()
            .unwrap_or_else(|| Self::over(theme.overrides.clone()))
    }

    /// What is left of the choices under a theme with a background of its own: the accent and the
    /// links, kept readable there.
    pub(super) fn covered(&self) -> Self {
        Self {
            dark: self
                .background
                .map_or(self.dark, |background| !is_light(background.colour())),
            background: None,
            text: None,
            contrast: None,
            transparency: None,
            plain: false,
            ..self.clone()
        }
    }

    /// Whether this version of the app can apply it. What a theme from outside says is not trusted.
    fn is_usable(&self) -> bool {
        self.version == VERSION
            && self.contrast.is_none_or(|value| value <= CONTRAST_MAX)
            && self
                .transparency
                .is_none_or(|value| (TRANSPARENCY_MIN..=TRANSPARENCY_MAX).contains(&value))
            && self.own.len() + self.manual.len() <= MAX_TOKENS
    }

    /// The colour chosen for `part`, if any.
    pub fn pick(&self, part: Part) -> Option<Pick> {
        match part {
            Part::Background => self.background,
            Part::Text => self.text,
            Part::Accent => self.accent,
            Part::Links => self.links,
        }
    }

    /// Chooses the colour of `part`, or gives it back to the theme with `None`. `under` is the look
    /// the theme is shown on.
    pub fn set_pick(&mut self, part: Part, pick: Option<Pick>, under: &Tokens) {
        // The colours are chosen for the mode shown now: those chosen in the other one stay as they
        // are shown, not as they were asked for.
        let start = self.start(under);
        let dark = !is_light(opaque(start.bg_canvas_default));
        if self.background.is_none() && dark != self.dark {
            let shown = self.colours(&start);
            self.text = self.text.map(|_| shown.text_primary.into());
            self.links = self.links.map(|_| shown.text_link_external.into());
        }
        self.dark = dark;
        match part {
            Part::Background => self.background = pick,
            Part::Text => self.text = pick,
            Part::Accent => self.accent = pick,
            Part::Links => self.links = pick,
        }
    }

    /// How far the panels stand out, if chosen.
    pub fn contrast(&self) -> Option<u8> {
        self.contrast
    }

    /// Chooses how far the panels stand out.
    pub fn set_contrast(&mut self, value: Option<u8>) {
        self.contrast = value.map(|value| value.min(CONTRAST_MAX));
    }

    /// How see-through the panels are, if chosen.
    pub fn transparency(&self) -> Option<u8> {
        self.transparency
    }

    /// Chooses how see-through the panels are.
    pub fn set_transparency(&mut self, value: Option<u8>) {
        self.transparency = value.map(|value| value.clamp(TRANSPARENCY_MIN, TRANSPARENCY_MAX));
    }

    /// Whether no choice was made and no token typed: the theme is its own overrides.
    pub fn is_empty(&self) -> bool {
        self.background.is_none()
            && self.text.is_none()
            && self.accent.is_none()
            && self.links.is_none()
            && self.contrast.is_none()
            && self.transparency.is_none()
            && !self.plain
            && self.manual.is_empty()
    }

    /// The look before any choice: the theme's own overrides over `under`.
    fn start(&self, under: &Tokens) -> Colors {
        let own = CustomTheme {
            overrides: self.own.clone(),
            ..CustomTheme::default()
        };
        apply(under, &[&own]).colors
    }

    /// The names of the tokens the choices set.
    fn set_by_choices(&self) -> Vec<&'static str> {
        let mut names: Vec<&'static str> = Vec::new();
        if self.background.is_some() {
            names.extend(paint::all());
            return names;
        }
        let mut add = |list: &[&'static str]| {
            for name in list {
                if !names.contains(name) {
                    names.push(name);
                }
            }
        };
        if self.contrast.is_some() {
            add(paint::PANELS);
            add(&["text-secondary", "icon-secondary"]);
        }
        if self.text.is_some() {
            add(paint::TEXT);
        }
        if self.accent.is_some() {
            add(paint::ACCENT);
        }
        if self.links.is_some() {
            add(paint::LINK);
        }
        if self.transparency.is_some() || self.plain {
            add(paint::GLASS);
        }
        names
    }

    /// Whether the choices replace the theme's own override of `token`.
    pub fn replaces(&self, token: &str) -> bool {
        let token = token.trim_start_matches("--");
        self.set_by_choices()
            .iter()
            .any(|name| token.strip_prefix("cpd-color-") == Some(name))
    }

    /// The overrides of the theme shown on `under`: its own ones the choices leave, the ones the
    /// choices give, then the ones typed by hand.
    pub fn overrides(&self, under: &Tokens) -> Vec<TokenOverride> {
        let names = self.set_by_choices();
        if names.is_empty() {
            return self.own.iter().chain(&self.manual).cloned().collect();
        }
        let start = self.start(under);
        let colours = self.colours(&start);
        let shadowed = aliases_of(&self.manual);
        let given = names
            .iter()
            .copied()
            .filter(|name| !shadowed.contains(name));
        let mut overrides: Vec<TokenOverride> = self
            .own
            .iter()
            .filter(|part| !self.replaces_in(&names, &part.token))
            .cloned()
            .collect();
        overrides.extend(paint::overrides_of(&colours, given));
        overrides.extend(self.manual.iter().cloned());
        overrides
    }

    /// [`Recipe::replaces`] with the names already listed.
    fn replaces_in(&self, names: &[&'static str], token: &str) -> bool {
        token
            .trim_start_matches("--")
            .strip_prefix("cpd-color-")
            .is_some_and(|token| names.contains(&token))
    }

    /// The look of the choices made over `start`.
    fn colours(&self, start: &Colors) -> Colors {
        let canvas = opaque(start.bg_canvas_default);
        let strong = contrast(opaque(start.text_secondary), canvas) >= STRONG_CONTRAST;
        let mut c = match self.background {
            Some(background) => self.over_background(start, background.colour(), strong),
            None => start.clone(),
        };
        // Without a background of its own the theme follows the light and dark modes: what was
        // chosen in the other one is moved until it reads in this one.
        let other_mode =
            self.background.is_none() && self.dark == is_light(opaque(c.bg_canvas_default));
        if let Some(value) = self.contrast {
            paint::spread_panels(&mut c, spread_of(value));
            let target = if strong {
                STRONG_CONTRAST
            } else {
                TEXT_CONTRAST
            };
            c.text_secondary = readable(c.text_secondary, &paint::panels(&c), target);
            c.icon_secondary = c.text_secondary;
        }
        if let Some(text) = self.text {
            let text = if other_mode {
                readable(text.colour(), &paint::panels(&c), TEXT_CONTRAST)
            } else {
                text.colour()
            };
            paint::paint_text(&mut c, text, strong);
        }
        if let Some(accent) = self.accent {
            paint::paint_accent(&mut c, accent.colour(), accent.colour());
        }
        if let Some(link) = self.links {
            paint::paint_link(&mut c, link.colour(), !other_mode);
        }
        // A new background keeps the panes as see-through as the theme had them.
        let was = start.bg_canvas_default.a;
        if self.plain {
            paint::paint_glass(&mut c, 1.0);
        } else if let Some(value) = self.transparency {
            paint::paint_glass(&mut c, 1.0 - f32::from(value) / 100.0);
        } else if self.background.is_some() && was < 1.0 {
            paint::paint_glass(&mut c, was);
        }
        c
    }

    /// The whole look on a new background: the text, the accent and the links of `start` stay where
    /// they are readable.
    fn over_background(&self, start: &Colors, canvas: Color, strong: bool) -> Colors {
        let palette = if is_light(canvas) {
            Tokens::light()
        } else {
            Tokens::dark()
        }
        .colors;
        let before = opaque(start.text_primary);
        let text = if contrast(before, canvas) >= STRONG_CONTRAST {
            before
        } else {
            readable(palette.text_primary, &[canvas], TEXT_CONTRAST)
        };
        let ink = match self.text.map(Pick::colour) {
            // The lines and panels need a text they can be told from.
            Some(chosen) if contrast(chosen, canvas) >= colour::SHAPE_CONTRAST => chosen,
            _ => text,
        };
        let seen = |hue: Color| readable(hue, &[canvas], colour::SHAPE_CONTRAST);
        let accent = seen(start.bg_accent_rest);
        // Compound's main buttons have the colour of the text, not of the accent: that is kept.
        let button = opaque(start.bg_action_primary_rest);
        let action = if button == before || button == opaque(start.gray_1400) {
            ink
        } else {
            seen(button)
        };
        paint::paint(&Scheme {
            ramp: Ramp::between(canvas, ink),
            text,
            accent,
            action,
            link: start.text_link_external,
            strong,
        })
    }
}

/// How far [`paint::spread_panels`] moves for a slider value: from flat panels to three times the
/// normal contrast.
fn spread_of(value: u8) -> f32 {
    let at = f32::from(value) / f32::from(CONTRAST_NORMAL);
    if at <= 1.0 {
        at
    } else {
        1.0 + (at - 1.0) * 2.0
    }
}

/// The names of the tokens that follow the scale colours typed by hand (`gray-1400` gives the text
/// its colour): the choices leave those to them.
fn aliases_of(manual: &[TokenOverride]) -> Vec<&'static str> {
    // Two values the palettes do not hold, to see what follows a scale colour.
    let mut colours = Tokens::light().colors;
    let before = colours.clone();
    for part in manual {
        let token = css(part
            .token
            .trim_start_matches("--")
            .trim_start_matches("cpd-color-"));
        if let Some(now) = before.get(&token) {
            let marked = Color {
                a: 0.5 * now.a + 0.123,
                ..now
            };
            colours.set(&token, marked);
        }
    }
    paint::all()
        .filter(|name| colours.get(&css(name)) != before.get(&css(name)))
        .collect()
}

/// `theme` as it is shown on `under`: with the overrides its recipe gives there, or as it is when it
/// has none.
pub fn resolved<'a>(theme: &'a CustomTheme, under: &Tokens) -> Cow<'a, CustomTheme> {
    match &theme.recipe {
        None => Cow::Borrowed(theme),
        Some(recipe) => Cow::Owned(CustomTheme {
            id: theme.id.clone(),
            overrides: recipe.overrides(under),
            glass: theme.glass,
            ..CustomTheme::default()
        }),
    }
}

/// Reads the recipe of a theme file. One that does not read, or that this version cannot apply, is
/// left out: the theme then has its overrides, as in a version without recipes.
pub(super) fn lenient<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Recipe>, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(serde_json::from_value::<Recipe>(value)
        .ok()
        .filter(Recipe::is_usable))
}

#[cfg(test)]
mod tests;
