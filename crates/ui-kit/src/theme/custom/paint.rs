//! From a few colours to the whole look: the one derivation behind the theme editor
//! ([`super::recipe`]) and the themes made from an image ([`super::image`]).
//!
//! Each `paint_*` function sets one group of tokens on a [`Colors`] and reads the panels from it, so
//! the editor can paint one group over an existing look (only the accent, say) or all of them over a
//! new background. The errors, successes, warnings and the colours of names come from Compound's
//! own palette for that brightness, moved only as far as they need to be readable.

use iced::Color;

use super::TokenOverride;
use crate::theme::colour::{
    self, SHAPE_CONTRAST, TEXT_CONTRAST, contrast, is_light, mix, opaque, readable, with_alpha,
};
use crate::theme::tokens::{Colors, Tokens};

/// Contrast the main text gets when the user did not choose it, and the target of high contrast.
pub(super) const STRONG_CONTRAST: f32 = 7.0;

/// The share of the best contrast a background allows that the colours with a meaning aim for, when
/// the usual target would leave them no hue.
const MEANING_SHARE: f32 = 0.65;

/// How far each grey, from `gray-100` to `gray-1400`, is from the background to the text: Compound's
/// own dark scale.
const DARK_RAMP: [f32; 14] = [
    0.018, 0.037, 0.06, 0.10, 0.155, 0.20, 0.265, 0.39, 0.51, 0.59, 0.67, 0.79, 0.90, 1.0,
];
/// The same for its light scale.
const LIGHT_RAMP: [f32; 14] = [
    0.016, 0.03, 0.065, 0.115, 0.20, 0.27, 0.36, 0.54, 0.67, 0.73, 0.79, 0.88, 0.94, 1.0,
];
/// How many greys are panels and faint lines; the others are for text and icons.
const PANEL_GREYS: usize = 7;

/// The labels put on a filled button, light and dark.
const LIGHT_LABEL: Color = Color::from_rgb8(250, 250, 252);
const DARK_LABEL: Color = Color::from_rgb8(10, 10, 12);

/// The CSS names of the greys, in order.
const GREYS: [&str; 14] = [
    "--cpd-color-gray-100",
    "--cpd-color-gray-200",
    "--cpd-color-gray-300",
    "--cpd-color-gray-400",
    "--cpd-color-gray-500",
    "--cpd-color-gray-600",
    "--cpd-color-gray-700",
    "--cpd-color-gray-800",
    "--cpd-color-gray-900",
    "--cpd-color-gray-1000",
    "--cpd-color-gray-1100",
    "--cpd-color-gray-1200",
    "--cpd-color-gray-1300",
    "--cpd-color-gray-1400",
];

/// The tokens [`paint_text`] sets.
pub(super) const TEXT: &[&str] = &[
    "text-primary",
    "text-secondary",
    "text-disabled",
    "text-action-primary",
    "icon-primary",
    "icon-secondary",
    "icon-tertiary",
    "icon-quaternary",
    "icon-disabled",
    "icon-primary-alpha",
    "icon-secondary-alpha",
    "icon-tertiary-alpha",
    "icon-quaternary-alpha",
];

/// The tokens [`paint_accent`] sets.
pub(super) const ACCENT: &[&str] = &[
    "bg-accent-rest",
    "bg-accent-hovered",
    "bg-accent-pressed",
    "bg-accent-selected",
    "bg-accent-subtle",
    "bg-action-primary-rest",
    "bg-action-primary-hovered",
    "bg-action-primary-pressed",
    "text-action-accent",
    "text-badge-accent",
    "bg-badge-accent",
    "icon-accent-primary",
    "icon-accent-tertiary",
    "border-accent-primary",
    "border-accent-subtle",
    "border-focused",
    "text-on-solid-primary",
    "icon-on-solid-primary",
    // Their labels are the ones of the accent, so they follow it.
    "bg-critical-primary",
    "bg-critical-hovered",
    "bg-success-rest",
    "bg-success-hovered",
    "bg-success-pressed",
];

/// The token [`paint_link`] sets.
pub(super) const LINK: &[&str] = &["text-link-external"];

/// The tokens [`spread_panels`] moves.
pub(super) const PANELS: &[&str] = &[
    "bg-subtle-primary",
    "bg-subtle-secondary",
    "bg-subtle-tertiary",
    "bg-canvas-default-level-1",
    "bg-canvas-disabled",
    "bg-action-tertiary-hovered",
    "bg-action-tertiary-selected",
    "bg-badge-secondary",
    "border-disabled",
    "border-interactive-secondary",
    "separator-primary",
    "separator-secondary",
];

/// The tokens [`paint_glass`] makes see-through: the panes of the app.
pub(super) const GLASS: &[&str] = &[
    "bg-canvas-default",
    "bg-canvas-default-level-1",
    "bg-subtle-primary",
    "bg-subtle-secondary",
    "bg-subtle-tertiary",
];

/// The other tokens [`paint_surfaces`] and [`paint_meanings`] set. The rest of the Compound set (the
/// colour scales, the gradients) is not used by the app.
pub(super) const BACKGROUND: &[&str] = &[
    "theme-bg",
    "gray-100",
    "gray-200",
    "gray-300",
    "gray-400",
    "gray-500",
    "gray-600",
    "gray-700",
    "gray-800",
    "gray-900",
    "gray-1000",
    "gray-1100",
    "gray-1200",
    "gray-1300",
    "gray-1400",
    "alpha-gray-200",
    "alpha-gray-300",
    "bg-canvas-default",
    "bg-subtle-secondary-level-0",
    "bg-action-primary-disabled",
    "bg-action-secondary-rest",
    "bg-action-secondary-hovered",
    "bg-action-secondary-pressed",
    "bg-action-tertiary-rest",
    "bg-badge-default",
    "bg-badge-primary",
    "border-interactive-primary",
    "border-interactive-hovered",
    "border-interactive-pressed",
    "text-critical-primary",
    "text-success-primary",
    "text-action-success",
    "text-info-primary",
    "text-badge-info",
    "text-warning-primary",
    "icon-critical-primary",
    "icon-success-primary",
    "icon-info-primary",
    "icon-warning-primary",
    "border-critical-primary",
    "border-critical-hovered",
    "border-critical-subtle",
    "border-success-primary",
    "border-success-subtle",
    "border-info-subtle",
    "bg-critical-subtle",
    "bg-critical-subtle-hovered",
    "bg-success-subtle",
    "bg-info-subtle",
    "bg-badge-info",
    "bg-badge-critical",
    "text-decorative-1",
    "text-decorative-2",
    "text-decorative-3",
    "text-decorative-4",
    "text-decorative-5",
    "text-decorative-6",
    "bg-decorative-1",
    "bg-decorative-2",
    "bg-decorative-3",
    "bg-decorative-4",
    "bg-decorative-5",
    "bg-decorative-6",
];

/// The background and the 14 greys between it and the text.
pub(super) struct Ramp {
    /// The background of the app.
    pub(super) canvas: Color,
    /// From `gray-100` to `gray-1400`.
    pub(super) greys: [Color; 14],
}

impl Ramp {
    /// The greys between `canvas` and `ink` (the text), spaced as Compound's. When the two are close
    /// (a mid-tone background), the panels go away from the text instead of toward it, so that it
    /// stays readable on them.
    pub(super) fn between(canvas: Color, ink: Color) -> Self {
        let light = is_light(canvas);
        let steps = if light { LIGHT_RAMP } else { DARK_RAMP };
        let away = if light { colour::WHITE } else { colour::BLACK };
        let tight = contrast(canvas, ink) < STRONG_CONTRAST;
        let mut greys = steps.map(|t| mix(canvas, ink, t));
        if tight {
            for (grey, t) in greys.iter_mut().zip(steps).take(PANEL_GREYS) {
                *grey = mix(canvas, away, t);
            }
        }
        Self { canvas, greys }
    }
}

/// The colours a whole look is painted from.
pub(super) struct Scheme {
    pub(super) ramp: Ramp,
    pub(super) text: Color,
    /// The colour of what is selected or highlighted.
    pub(super) accent: Color,
    /// The colour of the main buttons: the accent, or the text colour as Compound has it.
    pub(super) action: Color,
    pub(super) link: Color,
    /// Whether the look is for high contrast.
    pub(super) strong: bool,
}

/// Every token of `scheme`.
pub(super) fn paint(scheme: &Scheme) -> Colors {
    let mut colours = paint_surfaces(&scheme.ramp, scheme.strong);
    paint_text(&mut colours, scheme.text, scheme.strong);
    paint_meanings(&mut colours, scheme.strong);
    paint_accent(&mut colours, scheme.accent, scheme.action);
    paint_link(&mut colours, scheme.link, false);
    colours
}

/// Compound's palette for the brightness of the background, with the greys of `ramp`: the greys give
/// the panels, the lines and the plain buttons.
pub(super) fn paint_surfaces(ramp: &Ramp, strong: bool) -> Colors {
    let mut c = match (is_light(ramp.canvas), strong) {
        (true, false) => Tokens::light(),
        (true, true) => Tokens::light_hc(),
        (false, false) => Tokens::dark(),
        (false, true) => Tokens::dark_hc(),
    }
    .colors;
    let ink = ramp.greys[13];
    c.set("--cpd-color-theme-bg", opaque(ramp.canvas));
    for (name, grey) in GREYS.iter().zip(ramp.greys) {
        c.set(name, opaque(grey));
    }
    c.set("--cpd-color-alpha-gray-200", with_alpha(ink, 0.05));
    c.set("--cpd-color-alpha-gray-300", with_alpha(ink, 0.09));
    c.border_interactive_primary = readable(ramp.greys[7], &[ramp.canvas], SHAPE_CONTRAST);
    c
}

/// Moves the panels and the faint lines away from the background (`amount` above 1) or toward it
/// (below 1). At 1 nothing changes.
pub(super) fn spread_panels(c: &mut Colors, amount: f32) {
    let canvas = opaque(c.bg_canvas_default);
    for name in PANELS {
        let Some(panel) = c.get(&css(name)) else {
            continue;
        };
        c.set(&css(name), mix_past(canvas, panel, amount));
    }
}

/// As [`mix`], from `from` to `to` and past it; the transparency of `to` is kept.
fn mix_past(from: Color, to: Color, amount: f32) -> Color {
    let part = |a: f32, b: f32| (a + (b - a) * amount).clamp(0.0, 1.0);
    Color {
        r: part(from.r, to.r),
        g: part(from.g, to.g),
        b: part(from.b, to.b),
        a: to.a,
    }
}

/// The text exactly as asked, and the quieter texts and the icons that follow it.
pub(super) fn paint_text(c: &mut Colors, text: Color, strong: bool) {
    let text = opaque(text);
    let canvas = opaque(c.bg_canvas_default);
    let surfaces = panels(c);
    let target = if strong {
        STRONG_CONTRAST
    } else {
        TEXT_CONTRAST
    };
    let faded = if is_light(canvas) { 0.33 } else { 0.42 };
    c.text_primary = text;
    c.text_action_primary = text;
    c.text_secondary = readable(mix(text, canvas, faded), &surfaces, target);
    c.text_disabled = readable(mix(text, canvas, 0.55), &[canvas], 2.5);
    c.icon_primary = text;
    c.icon_secondary = c.text_secondary;
    c.icon_tertiary = readable(mix(text, canvas, 0.5), &[canvas], SHAPE_CONTRAST);
    c.icon_quaternary = c.text_disabled;
    c.icon_disabled = c.text_disabled;
    c.icon_primary_alpha = c.icon_primary;
    c.icon_secondary_alpha = c.icon_secondary;
    c.icon_tertiary_alpha = c.icon_tertiary;
    c.icon_quaternary_alpha = c.icon_quaternary;
}

/// The colours that say something: errors, successes, warnings, information, and the six colours of
/// the names. They are Compound's for the palette `c` was started from, made readable on its panels.
fn paint_meanings(c: &mut Colors, strong: bool) {
    let canvas = opaque(c.bg_canvas_default);
    let target = if strong {
        STRONG_CONTRAST
    } else {
        TEXT_CONTRAST
    };
    // On a mid-tone only near-white or near-black reads that well: every colour would become the
    // same one. They keep their hue there, a little less contrasted.
    let best = contrast(colour::WHITE, canvas).max(contrast(colour::BLACK, canvas));
    let target = target.min((best * MEANING_SHARE).max(SHAPE_CONTRAST));
    let light = is_light(canvas);
    // The tint of a panel that carries a meaning; fainter on light, as in Compound.
    let (faint, strong_tint, line) = if light {
        (0.08, 0.15, 0.4)
    } else {
        (0.16, 0.24, 0.5)
    };
    let surfaces = panels(c);
    // The tint comes from the colour as it is written, so it shows on a background of its own hue.
    let tint = |hue: Color, amount: f32| mix(canvas, readable(hue, &surfaces, target), amount);
    let ink = |hue: Color, own: Color| {
        let [a, b, d] = surfaces;
        readable(hue, &[a, b, d, own], target)
    };
    let edge = |hue: Color| readable(hue, &[canvas], SHAPE_CONTRAST);

    let red = c.red_900;
    c.bg_critical_subtle = tint(red, faint);
    c.bg_critical_subtle_hovered = tint(red, strong_tint);
    c.bg_badge_critical = c.bg_critical_subtle_hovered;
    c.text_critical_primary = ink(red, c.bg_critical_subtle);
    c.icon_critical_primary = c.text_critical_primary;
    c.border_critical_primary = edge(red);
    c.border_critical_hovered = edge(c.red_1000);
    c.border_critical_subtle = tint(red, line);

    let green = c.green_900;
    c.bg_success_subtle = tint(green, faint);
    c.text_success_primary = ink(green, c.bg_success_subtle);
    c.text_action_success = c.text_success_primary;
    c.icon_success_primary = c.text_success_primary;
    c.border_success_primary = edge(green);
    c.border_success_subtle = tint(green, line);

    let blue = c.blue_1100;
    c.bg_info_subtle = tint(blue, faint);
    c.bg_badge_info = tint(blue, strong_tint);
    c.text_info_primary = ink(blue, c.bg_info_subtle);
    c.text_badge_info = c.text_info_primary;
    c.icon_info_primary = c.text_info_primary;
    c.border_info_subtle = tint(blue, line);

    c.text_warning_primary = ink(c.orange_900, canvas);
    c.icon_warning_primary = c.text_warning_primary;

    let names = [
        c.lime_1100,
        c.cyan_1100,
        c.fuchsia_1100,
        c.purple_1100,
        c.pink_1100,
        c.orange_1100,
    ];
    let fills = names.map(|hue| tint(hue, strong_tint));
    let mut inks = [canvas; 6];
    for ((out, hue), fill) in inks.iter_mut().zip(names).zip(fills) {
        *out = ink(hue, fill);
    }
    [
        c.bg_decorative_1,
        c.bg_decorative_2,
        c.bg_decorative_3,
        c.bg_decorative_4,
        c.bg_decorative_5,
        c.bg_decorative_6,
    ] = fills;
    [
        c.text_decorative_1,
        c.text_decorative_2,
        c.text_decorative_3,
        c.text_decorative_4,
        c.text_decorative_5,
        c.text_decorative_6,
    ] = inks;
}

/// The accent exactly as asked on what is selected, `action` on the main buttons, with a label that
/// reads on both; the accent used as a text or a line is moved until it reads on the panels. The
/// filled red and green keep their hue and follow the label.
pub(super) fn paint_accent(c: &mut Colors, accent: Color, action: Color) {
    let (accent, action) = (opaque(accent), opaque(action));
    let canvas = opaque(c.bg_canvas_default);
    let surfaces = panels(c);
    let label = label_on(action);
    let accent_fill = if accent == action {
        accent
    } else {
        readable(accent, &[label], TEXT_CONTRAST)
    };
    // Away from the label: a hovered or pressed button is never less readable than at rest.
    let away = if label == LIGHT_LABEL {
        colour::BLACK
    } else {
        colour::WHITE
    };
    let faint = if is_light(canvas) { 0.12 } else { 0.2 };

    c.bg_accent_rest = accent_fill;
    c.bg_accent_hovered = mix(accent_fill, away, 0.12);
    c.bg_accent_pressed = mix(accent_fill, away, 0.24);
    c.bg_accent_selected = with_alpha(accent, 0.3);
    c.bg_accent_subtle = mix(canvas, accent, faint);
    c.bg_action_primary_rest = action;
    c.bg_action_primary_hovered = mix(action, away, 0.12);
    c.bg_action_primary_pressed = mix(action, away, 0.24);
    c.text_on_solid_primary = label;
    c.icon_on_solid_primary = label;

    let [a, b, d] = surfaces;
    c.text_action_accent = readable(accent, &[a, b, d, c.bg_accent_subtle], TEXT_CONTRAST);
    c.bg_badge_accent = c.bg_accent_subtle;
    c.text_badge_accent = c.text_action_accent;
    c.icon_accent_primary = readable(accent, &surfaces, SHAPE_CONTRAST);
    c.icon_accent_tertiary = c.icon_accent_primary;
    c.border_accent_primary = readable(accent, &[canvas], SHAPE_CONTRAST);
    c.border_accent_subtle = mix(canvas, accent, 0.4);
    c.border_focused = c.border_accent_primary;

    let fill = |hue: Color| readable(hue, &[label], TEXT_CONTRAST);
    c.bg_critical_primary = fill(c.bg_critical_primary);
    c.bg_critical_hovered = mix(c.bg_critical_primary, away, 0.12);
    c.bg_success_rest = fill(c.bg_success_rest);
    c.bg_success_hovered = mix(c.bg_success_rest, away, 0.12);
    c.bg_success_pressed = mix(c.bg_success_rest, away, 0.24);
}

/// The links: exactly as asked, or moved until they read on the panels.
pub(super) fn paint_link(c: &mut Colors, link: Color, exact: bool) {
    c.text_link_external = if exact {
        opaque(link)
    } else {
        readable(link, &panels(c), TEXT_CONTRAST)
    };
}

/// The panes of the app at `alpha`: what is behind the app shows through them.
pub(super) fn paint_glass(c: &mut Colors, alpha: f32) {
    for name in GLASS {
        if let Some(pane) = c.get(&css(name)) {
            c.set(&css(name), with_alpha(pane, alpha));
        }
    }
}

/// The background and the two panels text is written on, without their transparency.
pub(super) fn panels(c: &Colors) -> [Color; 3] {
    [
        opaque(c.bg_canvas_default),
        opaque(c.bg_subtle_secondary),
        opaque(c.bg_subtle_primary),
    ]
}

/// The label of a button filled with `fill`: light when it reads, as people expect on a colour, else
/// the better of the two.
fn label_on(fill: Color) -> Color {
    let light = contrast(LIGHT_LABEL, fill);
    if light >= TEXT_CONTRAST || light >= contrast(DARK_LABEL, fill) {
        LIGHT_LABEL
    } else {
        DARK_LABEL
    }
}

/// The full name of a token of the lists above.
pub(super) fn css(name: &str) -> String {
    format!("--cpd-color-{name}")
}

/// The overrides that set the tokens `names` to their colour in `colours`.
pub(super) fn overrides_of(
    colours: &Colors,
    names: impl IntoIterator<Item = &'static str>,
) -> Vec<TokenOverride> {
    names
        .into_iter()
        .filter_map(|name| {
            let colour = colours.get(&css(name))?;
            Some(TokenOverride {
                token: format!("cpd-color-{name}"),
                value: value_of(colour),
            })
        })
        .collect()
}

/// A colour as a theme file writes it: `#rrggbb`, or `rgba(…)` when it is see-through.
fn value_of(colour: Color) -> String {
    if colour.a >= 1.0 {
        return colour::hex(colour);
    }
    let [r, g, b, _] = colour.into_rgba8();
    let alpha = (colour.a.max(0.0) * 1000.0).round() / 1000.0;
    format!("rgba({r}, {g}, {b}, {alpha})")
}

/// Every token a whole look sets, each once.
pub(super) fn all() -> impl Iterator<Item = &'static str> {
    BACKGROUND
        .iter()
        .chain(PANELS)
        .chain(TEXT)
        .chain(ACCENT)
        .chain(LINK)
        .copied()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::theme::colour::distance;

    fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color::from_rgb8(r, g, b)
    }

    /// Backgrounds at the edges of what a person can pick.
    fn extremes() -> [Color; 12] {
        [
            rgb(0, 0, 0),
            rgb(255, 255, 255),
            rgb(119, 119, 119),
            rgb(128, 128, 128),
            rgb(255, 0, 0),
            rgb(0, 255, 0),
            rgb(0, 0, 255),
            rgb(255, 255, 0),
            rgb(0, 255, 255),
            rgb(255, 0, 255),
            rgb(26, 27, 38),
            rgb(250, 240, 220),
        ]
    }

    fn look(canvas: Color, accent: Color) -> Colors {
        let ink = if is_light(canvas) {
            rgb(27, 29, 34)
        } else {
            rgb(235, 238, 242)
        };
        let text = readable(ink, &[canvas], TEXT_CONTRAST);
        paint(&Scheme {
            ramp: Ramp::between(canvas, text),
            text,
            accent,
            action: accent,
            link: rgb(122, 172, 244),
            strong: false,
        })
    }

    #[test]
    fn every_name_is_a_token_and_is_listed_once() {
        let colours = Tokens::light().colors;
        let mut seen = HashSet::new();
        for name in all() {
            assert!(colours.get(&css(name)).is_some(), "{name}");
            assert!(seen.insert(name), "{name} twice");
        }
        for name in GLASS {
            assert!(seen.contains(name), "{name}");
        }
    }

    #[test]
    fn everything_written_is_readable_on_any_background() {
        for canvas in extremes() {
            for accent in extremes() {
                let c = look(canvas, accent);
                let best = contrast(colour::WHITE, canvas).max(contrast(colour::BLACK, canvas));
                let meaning = (best * MEANING_SHARE - 0.3).min(4.0);
                let worst = |ink: Color| {
                    panels(&c)
                        .iter()
                        .map(|panel| contrast(ink, *panel))
                        .fold(f32::INFINITY, f32::min)
                };
                // Mid-tone panels leave no colour at 4.5 on all of them at once.
                for (what, ink) in [
                    ("secondary", c.text_secondary),
                    ("accent", c.text_action_accent),
                    ("link", c.text_link_external),
                ] {
                    assert!(worst(ink) >= 4.0, "{what} on {canvas:?}: {}", worst(ink));
                }
                let on_panels = [
                    ("critical", c.text_critical_primary),
                    ("success", c.text_success_primary),
                    ("info", c.text_info_primary),
                    ("warning", c.text_warning_primary),
                    ("name 1", c.text_decorative_1),
                    ("name 2", c.text_decorative_2),
                    ("name 3", c.text_decorative_3),
                    ("name 4", c.text_decorative_4),
                    ("name 5", c.text_decorative_5),
                    ("name 6", c.text_decorative_6),
                ];
                for (what, ink) in on_panels {
                    assert!(
                        worst(ink) >= meaning,
                        "{what} on {canvas:?}: {}",
                        worst(ink)
                    );
                }
                for (what, fill) in [
                    ("button", c.bg_action_primary_rest),
                    ("button hovered", c.bg_action_primary_hovered),
                    ("delete button", c.bg_critical_primary),
                    ("badge", c.bg_success_rest),
                ] {
                    let ratio = contrast(c.text_on_solid_primary, fill);
                    assert!(ratio >= 4.4, "{what} {accent:?}: {ratio}");
                }
            }
        }
    }

    #[test]
    fn colours_with_a_meaning_stay_apart_on_any_background() {
        for canvas in extremes() {
            let c = look(canvas, rgb(122, 162, 247));
            let apart = |what: &str, a: Color, b: Color| {
                assert!(
                    distance(a, b) >= 0.05,
                    "{what} on {canvas:?}: {a:?} {b:?} {}",
                    distance(a, b)
                );
            };
            apart(
                "error and success",
                c.text_critical_primary,
                c.text_success_primary,
            );
            apart("error and text", c.text_critical_primary, c.text_primary);
            apart("success and text", c.text_success_primary, c.text_primary);
            apart(
                "an error panel and the background",
                c.bg_critical_subtle_hovered,
                canvas,
            );
            let names = [
                c.text_decorative_1,
                c.text_decorative_2,
                c.text_decorative_3,
                c.text_decorative_4,
                c.text_decorative_5,
                c.text_decorative_6,
            ];
            for (i, a) in names.iter().enumerate() {
                for b in &names[i + 1..] {
                    assert!(distance(*a, *b) >= 0.02, "names on {canvas:?}: {names:?}");
                }
            }
        }
    }

    #[test]
    fn the_panels_differ_from_the_background() {
        for canvas in extremes() {
            let c = look(canvas, rgb(122, 162, 247));
            assert_ne!(colour::hex(c.bg_subtle_primary), colour::hex(canvas));
            assert_ne!(colour::hex(c.separator_primary), colour::hex(canvas));
        }
    }

    #[test]
    fn the_accent_and_the_background_are_exactly_the_ones_asked() {
        for canvas in extremes() {
            for accent in extremes() {
                let c = look(canvas, accent);
                assert_eq!(c.bg_canvas_default, canvas);
                assert_eq!(c.bg_accent_rest, accent);
                assert_eq!(c.bg_action_primary_rest, accent);
            }
        }
    }

    #[test]
    fn spreading_by_one_changes_nothing() {
        let before = Tokens::dark().colors;
        let mut after = before.clone();
        spread_panels(&mut after, 1.0);
        for name in PANELS {
            let (a, b) = (before.get(&css(name)), after.get(&css(name)));
            let (Some(a), Some(b)) = (a, b) else {
                panic!("{name}")
            };
            assert_eq!(colour::hex(a), colour::hex(b), "{name}");
        }
    }
}
