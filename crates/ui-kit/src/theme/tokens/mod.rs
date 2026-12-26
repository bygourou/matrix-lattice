//! Theme tokens (W5.2, D11): a runtime `Tokens` value that widgets read instead of
//! constants, so a theme can override any token. Palettes live in the sibling files.
//!
//! This file is hand-written. `Colors`, `Space` and `Font` live in `generated.rs`, which
//! tools/gen_tokens.py generates from `@vector-im/compound-design-tokens` 11.3.1; the script
//! never writes this file. `Radius` and `Shadows` are ours: Compound has no radius or shadow tokens.

mod dark;
mod dark_hc;
mod generated;
mod light;
mod light_hc;

pub use generated::{Colors, Font, Space};

use generated::PRIMITIVES;
use iced::{Color, Shadow, Vector};

/// Corner radii in px. Not from Compound (it has no radius tokens): our own scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Radius {
    /// No rounding.
    pub none: f32,
    /// Small (chips, inputs).
    pub sm: f32,
    /// Medium (buttons, cards).
    pub md: f32,
    /// Large (dialogs).
    pub lg: f32,
    /// Extra large.
    pub xl: f32,
    /// Fully round (pills, avatars).
    pub full: f32,
}

impl Radius {
    /// Lattice's default radii.
    pub const DEFAULT: Self = Self {
        none: 0.0,
        sm: 4.0,
        md: 8.0,
        lg: 12.0,
        xl: 16.0,
        full: 9999.0,
    };
}

/// Shadows of the surfaces that float above the content (Element's `0 4px 24px` shadows).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadows {
    /// Menus and dialogs: `0 4px 24px rgb(0 0 0 / 10%)`, from the darkest grey.
    pub raised: Shadow,
    /// Toasts and the auth card: the same shadow, twice as dark.
    pub floating: Shadow,
}

impl Shadows {
    /// The shadows of the palette `colors`, drawn in its darkest grey.
    pub const fn from_colors(colors: &Colors) -> Self {
        // The scale goes from the background to the text: its dark end depends on the palette.
        let (first, last) = (colors.gray_100, colors.gray_1400);
        let darkest = if first.r + first.g + first.b < last.r + last.g + last.b {
            first
        } else {
            last
        };
        Self {
            raised: Shadow {
                color: Color { a: 0.1, ..darkest },
                offset: Vector { x: 0.0, y: 4.0 },
                blur_radius: 24.0,
            },
            floating: Shadow {
                color: Color { a: 0.2, ..darkest },
                offset: Vector { x: 0.0, y: 4.0 },
                blur_radius: 24.0,
            },
        }
    }
}

/// The active theme: colours, spacing, type scale, radii and shadows. Widgets read the active
/// value, never constants; a theme overrides any field.
#[derive(Clone, Debug, PartialEq)]
pub struct Tokens {
    /// Colour tokens.
    pub colors: Colors,
    /// Spacing scale.
    pub space: Space,
    /// Type scale.
    pub font: Font,
    /// Corner radii.
    pub radius: Radius,
    /// Shadows.
    pub shadow: Shadows,
}

impl Tokens {
    /// Compound light.
    pub const fn light() -> Self {
        Self::with_colors(light::palette())
    }

    /// Compound dark.
    pub const fn dark() -> Self {
        Self::with_colors(dark::palette())
    }

    /// Compound light, high contrast.
    pub const fn light_hc() -> Self {
        Self::with_colors(light_hc::palette())
    }

    /// Compound dark, high contrast.
    pub const fn dark_hc() -> Self {
        Self::with_colors(dark_hc::palette())
    }

    const fn with_colors(colors: Colors) -> Self {
        let shadow = Shadows::from_colors(&colors);
        Self {
            colors,
            space: Space::COMPOUND,
            font: Font::COMPOUND,
            radius: Radius::DEFAULT,
            shadow,
        }
    }

    /// The canvas colour made opaque: the surface of floating panels (menus, popovers,
    /// tooltips and toasts). A glass theme's canvas is translucent so the backdrop shows through
    /// the panes; a floating panel over them must stay opaque for its text to read.
    pub fn opaque_canvas(&self) -> Color {
        Color {
            a: 1.0,
            ..self.colors.bg_canvas_default
        }
    }
}

impl Default for Tokens {
    fn default() -> Self {
        Self::light()
    }
}

/// Every `--cpd-color-*` name, in field order (generated).
pub(crate) const COLOR_NAMES: &[&str] = &[
    "--cpd-color-theme-bg",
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
    "--cpd-color-red-100",
    "--cpd-color-red-200",
    "--cpd-color-red-300",
    "--cpd-color-red-400",
    "--cpd-color-red-500",
    "--cpd-color-red-600",
    "--cpd-color-red-700",
    "--cpd-color-red-800",
    "--cpd-color-red-900",
    "--cpd-color-red-1000",
    "--cpd-color-red-1100",
    "--cpd-color-red-1200",
    "--cpd-color-red-1300",
    "--cpd-color-red-1400",
    "--cpd-color-orange-100",
    "--cpd-color-orange-200",
    "--cpd-color-orange-300",
    "--cpd-color-orange-400",
    "--cpd-color-orange-500",
    "--cpd-color-orange-600",
    "--cpd-color-orange-700",
    "--cpd-color-orange-800",
    "--cpd-color-orange-900",
    "--cpd-color-orange-1000",
    "--cpd-color-orange-1100",
    "--cpd-color-orange-1200",
    "--cpd-color-orange-1300",
    "--cpd-color-orange-1400",
    "--cpd-color-yellow-100",
    "--cpd-color-yellow-200",
    "--cpd-color-yellow-300",
    "--cpd-color-yellow-400",
    "--cpd-color-yellow-500",
    "--cpd-color-yellow-600",
    "--cpd-color-yellow-700",
    "--cpd-color-yellow-800",
    "--cpd-color-yellow-900",
    "--cpd-color-yellow-1000",
    "--cpd-color-yellow-1100",
    "--cpd-color-yellow-1200",
    "--cpd-color-yellow-1300",
    "--cpd-color-yellow-1400",
    "--cpd-color-lime-100",
    "--cpd-color-lime-200",
    "--cpd-color-lime-300",
    "--cpd-color-lime-400",
    "--cpd-color-lime-500",
    "--cpd-color-lime-600",
    "--cpd-color-lime-700",
    "--cpd-color-lime-800",
    "--cpd-color-lime-900",
    "--cpd-color-lime-1000",
    "--cpd-color-lime-1100",
    "--cpd-color-lime-1200",
    "--cpd-color-lime-1300",
    "--cpd-color-lime-1400",
    "--cpd-color-green-100",
    "--cpd-color-green-200",
    "--cpd-color-green-300",
    "--cpd-color-green-400",
    "--cpd-color-green-500",
    "--cpd-color-green-600",
    "--cpd-color-green-700",
    "--cpd-color-green-800",
    "--cpd-color-green-900",
    "--cpd-color-green-1000",
    "--cpd-color-green-1100",
    "--cpd-color-green-1200",
    "--cpd-color-green-1300",
    "--cpd-color-green-1400",
    "--cpd-color-cyan-100",
    "--cpd-color-cyan-200",
    "--cpd-color-cyan-300",
    "--cpd-color-cyan-400",
    "--cpd-color-cyan-500",
    "--cpd-color-cyan-600",
    "--cpd-color-cyan-700",
    "--cpd-color-cyan-800",
    "--cpd-color-cyan-900",
    "--cpd-color-cyan-1000",
    "--cpd-color-cyan-1100",
    "--cpd-color-cyan-1200",
    "--cpd-color-cyan-1300",
    "--cpd-color-cyan-1400",
    "--cpd-color-blue-100",
    "--cpd-color-blue-200",
    "--cpd-color-blue-300",
    "--cpd-color-blue-400",
    "--cpd-color-blue-500",
    "--cpd-color-blue-600",
    "--cpd-color-blue-700",
    "--cpd-color-blue-800",
    "--cpd-color-blue-900",
    "--cpd-color-blue-1000",
    "--cpd-color-blue-1100",
    "--cpd-color-blue-1200",
    "--cpd-color-blue-1300",
    "--cpd-color-blue-1400",
    "--cpd-color-purple-100",
    "--cpd-color-purple-200",
    "--cpd-color-purple-300",
    "--cpd-color-purple-400",
    "--cpd-color-purple-500",
    "--cpd-color-purple-600",
    "--cpd-color-purple-700",
    "--cpd-color-purple-800",
    "--cpd-color-purple-900",
    "--cpd-color-purple-1000",
    "--cpd-color-purple-1100",
    "--cpd-color-purple-1200",
    "--cpd-color-purple-1300",
    "--cpd-color-purple-1400",
    "--cpd-color-fuchsia-100",
    "--cpd-color-fuchsia-200",
    "--cpd-color-fuchsia-300",
    "--cpd-color-fuchsia-400",
    "--cpd-color-fuchsia-500",
    "--cpd-color-fuchsia-600",
    "--cpd-color-fuchsia-700",
    "--cpd-color-fuchsia-800",
    "--cpd-color-fuchsia-900",
    "--cpd-color-fuchsia-1000",
    "--cpd-color-fuchsia-1100",
    "--cpd-color-fuchsia-1200",
    "--cpd-color-fuchsia-1300",
    "--cpd-color-fuchsia-1400",
    "--cpd-color-pink-100",
    "--cpd-color-pink-200",
    "--cpd-color-pink-300",
    "--cpd-color-pink-400",
    "--cpd-color-pink-500",
    "--cpd-color-pink-600",
    "--cpd-color-pink-700",
    "--cpd-color-pink-800",
    "--cpd-color-pink-900",
    "--cpd-color-pink-1000",
    "--cpd-color-pink-1100",
    "--cpd-color-pink-1200",
    "--cpd-color-pink-1300",
    "--cpd-color-pink-1400",
    "--cpd-color-alpha-gray-100",
    "--cpd-color-alpha-gray-200",
    "--cpd-color-alpha-gray-300",
    "--cpd-color-alpha-gray-400",
    "--cpd-color-alpha-gray-500",
    "--cpd-color-alpha-gray-600",
    "--cpd-color-alpha-gray-700",
    "--cpd-color-alpha-gray-800",
    "--cpd-color-alpha-gray-900",
    "--cpd-color-alpha-gray-1000",
    "--cpd-color-alpha-gray-1100",
    "--cpd-color-alpha-gray-1200",
    "--cpd-color-alpha-gray-1300",
    "--cpd-color-alpha-gray-1400",
    "--cpd-color-alpha-red-100",
    "--cpd-color-alpha-red-200",
    "--cpd-color-alpha-red-300",
    "--cpd-color-alpha-red-400",
    "--cpd-color-alpha-red-500",
    "--cpd-color-alpha-red-600",
    "--cpd-color-alpha-red-700",
    "--cpd-color-alpha-red-800",
    "--cpd-color-alpha-red-900",
    "--cpd-color-alpha-red-1000",
    "--cpd-color-alpha-red-1100",
    "--cpd-color-alpha-red-1200",
    "--cpd-color-alpha-red-1300",
    "--cpd-color-alpha-red-1400",
    "--cpd-color-alpha-orange-100",
    "--cpd-color-alpha-orange-200",
    "--cpd-color-alpha-orange-300",
    "--cpd-color-alpha-orange-400",
    "--cpd-color-alpha-orange-500",
    "--cpd-color-alpha-orange-600",
    "--cpd-color-alpha-orange-700",
    "--cpd-color-alpha-orange-800",
    "--cpd-color-alpha-orange-900",
    "--cpd-color-alpha-orange-1000",
    "--cpd-color-alpha-orange-1100",
    "--cpd-color-alpha-orange-1200",
    "--cpd-color-alpha-orange-1300",
    "--cpd-color-alpha-orange-1400",
    "--cpd-color-alpha-yellow-100",
    "--cpd-color-alpha-yellow-200",
    "--cpd-color-alpha-yellow-300",
    "--cpd-color-alpha-yellow-400",
    "--cpd-color-alpha-yellow-500",
    "--cpd-color-alpha-yellow-600",
    "--cpd-color-alpha-yellow-700",
    "--cpd-color-alpha-yellow-800",
    "--cpd-color-alpha-yellow-900",
    "--cpd-color-alpha-yellow-1000",
    "--cpd-color-alpha-yellow-1100",
    "--cpd-color-alpha-yellow-1200",
    "--cpd-color-alpha-yellow-1300",
    "--cpd-color-alpha-yellow-1400",
    "--cpd-color-alpha-lime-100",
    "--cpd-color-alpha-lime-200",
    "--cpd-color-alpha-lime-300",
    "--cpd-color-alpha-lime-400",
    "--cpd-color-alpha-lime-500",
    "--cpd-color-alpha-lime-600",
    "--cpd-color-alpha-lime-700",
    "--cpd-color-alpha-lime-800",
    "--cpd-color-alpha-lime-900",
    "--cpd-color-alpha-lime-1000",
    "--cpd-color-alpha-lime-1100",
    "--cpd-color-alpha-lime-1200",
    "--cpd-color-alpha-lime-1300",
    "--cpd-color-alpha-lime-1400",
    "--cpd-color-alpha-green-100",
    "--cpd-color-alpha-green-200",
    "--cpd-color-alpha-green-300",
    "--cpd-color-alpha-green-400",
    "--cpd-color-alpha-green-500",
    "--cpd-color-alpha-green-600",
    "--cpd-color-alpha-green-700",
    "--cpd-color-alpha-green-800",
    "--cpd-color-alpha-green-900",
    "--cpd-color-alpha-green-1000",
    "--cpd-color-alpha-green-1100",
    "--cpd-color-alpha-green-1200",
    "--cpd-color-alpha-green-1300",
    "--cpd-color-alpha-green-1400",
    "--cpd-color-alpha-cyan-100",
    "--cpd-color-alpha-cyan-200",
    "--cpd-color-alpha-cyan-300",
    "--cpd-color-alpha-cyan-400",
    "--cpd-color-alpha-cyan-500",
    "--cpd-color-alpha-cyan-600",
    "--cpd-color-alpha-cyan-700",
    "--cpd-color-alpha-cyan-800",
    "--cpd-color-alpha-cyan-900",
    "--cpd-color-alpha-cyan-1000",
    "--cpd-color-alpha-cyan-1100",
    "--cpd-color-alpha-cyan-1200",
    "--cpd-color-alpha-cyan-1300",
    "--cpd-color-alpha-cyan-1400",
    "--cpd-color-alpha-blue-100",
    "--cpd-color-alpha-blue-200",
    "--cpd-color-alpha-blue-300",
    "--cpd-color-alpha-blue-400",
    "--cpd-color-alpha-blue-500",
    "--cpd-color-alpha-blue-600",
    "--cpd-color-alpha-blue-700",
    "--cpd-color-alpha-blue-800",
    "--cpd-color-alpha-blue-900",
    "--cpd-color-alpha-blue-1000",
    "--cpd-color-alpha-blue-1100",
    "--cpd-color-alpha-blue-1200",
    "--cpd-color-alpha-blue-1300",
    "--cpd-color-alpha-blue-1400",
    "--cpd-color-alpha-purple-100",
    "--cpd-color-alpha-purple-200",
    "--cpd-color-alpha-purple-300",
    "--cpd-color-alpha-purple-400",
    "--cpd-color-alpha-purple-500",
    "--cpd-color-alpha-purple-600",
    "--cpd-color-alpha-purple-700",
    "--cpd-color-alpha-purple-800",
    "--cpd-color-alpha-purple-900",
    "--cpd-color-alpha-purple-1000",
    "--cpd-color-alpha-purple-1100",
    "--cpd-color-alpha-purple-1200",
    "--cpd-color-alpha-purple-1300",
    "--cpd-color-alpha-purple-1400",
    "--cpd-color-alpha-fuchsia-100",
    "--cpd-color-alpha-fuchsia-200",
    "--cpd-color-alpha-fuchsia-300",
    "--cpd-color-alpha-fuchsia-400",
    "--cpd-color-alpha-fuchsia-500",
    "--cpd-color-alpha-fuchsia-600",
    "--cpd-color-alpha-fuchsia-700",
    "--cpd-color-alpha-fuchsia-800",
    "--cpd-color-alpha-fuchsia-900",
    "--cpd-color-alpha-fuchsia-1000",
    "--cpd-color-alpha-fuchsia-1100",
    "--cpd-color-alpha-fuchsia-1200",
    "--cpd-color-alpha-fuchsia-1300",
    "--cpd-color-alpha-fuchsia-1400",
    "--cpd-color-alpha-pink-100",
    "--cpd-color-alpha-pink-200",
    "--cpd-color-alpha-pink-300",
    "--cpd-color-alpha-pink-400",
    "--cpd-color-alpha-pink-500",
    "--cpd-color-alpha-pink-600",
    "--cpd-color-alpha-pink-700",
    "--cpd-color-alpha-pink-800",
    "--cpd-color-alpha-pink-900",
    "--cpd-color-alpha-pink-1000",
    "--cpd-color-alpha-pink-1100",
    "--cpd-color-alpha-pink-1200",
    "--cpd-color-alpha-pink-1300",
    "--cpd-color-alpha-pink-1400",
    "--cpd-color-transparent",
    "--cpd-color-text-primary",
    "--cpd-color-text-secondary",
    "--cpd-color-text-disabled",
    "--cpd-color-text-action-primary",
    "--cpd-color-text-action-accent",
    "--cpd-color-text-action-success",
    "--cpd-color-text-link-external",
    "--cpd-color-text-critical-primary",
    "--cpd-color-text-success-primary",
    "--cpd-color-text-info-primary",
    "--cpd-color-text-on-solid-primary",
    "--cpd-color-text-decorative-1",
    "--cpd-color-text-decorative-2",
    "--cpd-color-text-decorative-3",
    "--cpd-color-text-decorative-4",
    "--cpd-color-text-decorative-5",
    "--cpd-color-text-decorative-6",
    "--cpd-color-text-badge-accent",
    "--cpd-color-text-badge-info",
    "--cpd-color-text-warning-primary",
    "--cpd-color-bg-subtle-primary",
    "--cpd-color-bg-subtle-secondary",
    "--cpd-color-bg-subtle-tertiary",
    "--cpd-color-bg-canvas-default",
    "--cpd-color-bg-canvas-disabled",
    "--cpd-color-bg-action-primary-rest",
    "--cpd-color-bg-action-primary-hovered",
    "--cpd-color-bg-action-primary-pressed",
    "--cpd-color-bg-action-primary-disabled",
    "--cpd-color-bg-action-secondary-rest",
    "--cpd-color-bg-action-secondary-hovered",
    "--cpd-color-bg-action-secondary-pressed",
    "--cpd-color-bg-action-tertiary-rest",
    "--cpd-color-bg-action-tertiary-hovered",
    "--cpd-color-bg-action-tertiary-selected",
    "--cpd-color-bg-critical-primary",
    "--cpd-color-bg-critical-hovered",
    "--cpd-color-bg-critical-subtle",
    "--cpd-color-bg-critical-subtle-hovered",
    "--cpd-color-bg-success-subtle",
    "--cpd-color-bg-success-rest",
    "--cpd-color-bg-success-hovered",
    "--cpd-color-bg-success-pressed",
    "--cpd-color-bg-info-subtle",
    "--cpd-color-bg-decorative-1",
    "--cpd-color-bg-decorative-2",
    "--cpd-color-bg-decorative-3",
    "--cpd-color-bg-decorative-4",
    "--cpd-color-bg-decorative-5",
    "--cpd-color-bg-decorative-6",
    "--cpd-color-bg-accent-rest",
    "--cpd-color-bg-accent-hovered",
    "--cpd-color-bg-accent-pressed",
    "--cpd-color-bg-accent-selected",
    "--cpd-color-bg-accent-subtle",
    "--cpd-color-bg-badge-accent",
    "--cpd-color-bg-badge-info",
    "--cpd-color-bg-badge-default",
    "--cpd-color-bg-badge-primary",
    "--cpd-color-bg-badge-secondary",
    "--cpd-color-bg-badge-critical",
    "--cpd-color-border-disabled",
    "--cpd-color-border-focused",
    "--cpd-color-border-interactive-primary",
    "--cpd-color-border-interactive-secondary",
    "--cpd-color-border-interactive-hovered",
    "--cpd-color-border-interactive-pressed",
    "--cpd-color-border-critical-primary",
    "--cpd-color-border-critical-hovered",
    "--cpd-color-border-critical-subtle",
    "--cpd-color-border-success-subtle",
    "--cpd-color-border-success-primary",
    "--cpd-color-border-info-subtle",
    "--cpd-color-border-accent-subtle",
    "--cpd-color-border-accent-primary",
    "--cpd-color-icon-primary",
    "--cpd-color-icon-secondary",
    "--cpd-color-icon-tertiary",
    "--cpd-color-icon-quaternary",
    "--cpd-color-icon-disabled",
    "--cpd-color-icon-primary-alpha",
    "--cpd-color-icon-secondary-alpha",
    "--cpd-color-icon-tertiary-alpha",
    "--cpd-color-icon-quaternary-alpha",
    "--cpd-color-icon-accent-tertiary",
    "--cpd-color-icon-accent-primary",
    "--cpd-color-icon-critical-primary",
    "--cpd-color-icon-success-primary",
    "--cpd-color-icon-info-primary",
    "--cpd-color-icon-on-solid-primary",
    "--cpd-color-icon-warning-primary",
    "--cpd-color-gradient-subtle-stop1",
    "--cpd-color-gradient-subtle-stop2",
    "--cpd-color-gradient-subtle-stop3",
    "--cpd-color-gradient-subtle-stop4",
    "--cpd-color-gradient-subtle-stop5",
    "--cpd-color-gradient-subtle-stop6",
    "--cpd-color-gradient-info-stop1",
    "--cpd-color-gradient-info-stop2",
    "--cpd-color-gradient-critical-stop1",
    "--cpd-color-gradient-critical-stop2",
    "--cpd-color-separator-primary",
    "--cpd-color-separator-secondary",
    "--cpd-color-bg-canvas-default-level-1",
    "--cpd-color-bg-subtle-secondary-level-0",
    "--cpd-color-gradient-action-stop1",
    "--cpd-color-gradient-action-stop2",
    "--cpd-color-gradient-action-stop3",
    "--cpd-color-gradient-action-stop4",
];

/// The primitive colour names: the first [`PRIMITIVES`] of [`COLOR_NAMES`]. Setting one of them
/// with [`Colors::set`] cascades to its semantic aliases; the semantic names do not.
pub(crate) fn primitive_color_names() -> &'static [&'static str] {
    &COLOR_NAMES[..PRIMITIVES]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primitive_color_names_are_the_first_slots() {
        let mut colors = Tokens::light().colors;
        for (position, name) in COLOR_NAMES.iter().enumerate() {
            let index = colors.slot(name).map(|(index, _)| index);
            assert_eq!(
                index.map(|index| index < PRIMITIVES),
                Some(position < PRIMITIVES),
                "{name}"
            );
        }
        assert_eq!(primitive_color_names().len(), PRIMITIVES);
    }

    fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color::from_rgb8(r, g, b)
    }

    #[test]
    fn light_theme_bg_is_white() {
        assert_eq!(Tokens::light().colors.theme_bg, rgb(255, 255, 255));
    }

    #[test]
    fn dark_theme_bg_matches_css() {
        assert_eq!(Tokens::dark().colors.theme_bg, rgb(0x10, 0x13, 0x17));
    }

    #[test]
    fn get_and_set_roundtrip_by_css_name() {
        let mut colors = Tokens::light().colors;
        let red = rgb(255, 0, 0);
        assert!(colors.set("--cpd-color-theme-bg", red));
        assert_eq!(colors.get("--cpd-color-theme-bg"), Some(red));
        assert_eq!(colors.theme_bg, red);
    }

    #[test]
    fn every_colour_name_roundtrips_through_get_and_set() {
        let probe = rgb(1, 2, 3);
        assert_eq!(COLOR_NAMES.len(), 419);
        for name in COLOR_NAMES {
            // A fresh theme per name: a primitive override cascades into its aliases.
            let mut colors = Tokens::light().colors;
            assert!(colors.set(name, probe), "{name}");
            assert_eq!(colors.get(name), Some(probe), "{name}");
        }
    }

    #[test]
    fn set_unknown_name_returns_false() {
        let mut colors = Tokens::light().colors;
        let before = colors.clone();
        assert!(!colors.set("--cpd-color-nope", rgb(0, 0, 0)));
        assert_eq!(colors, before);
        assert_eq!(colors.get("--cpd-color-nope"), None);
    }

    #[test]
    fn set_to_same_colour_keeps_colors_equal() {
        // Setting a token to the value it already has changes the explicit flags and the
        // cascade bookkeeping, not the colours: the values still compare equal.
        let before = Tokens::light().colors;
        let mut colors = before.clone();
        assert!(colors.set("--cpd-color-text-primary", before.text_primary));
        assert!(colors.set("--cpd-color-gray-1400", before.gray_1400));
        assert_eq!(colors, before);
    }

    #[test]
    fn palettes_differ_between_light_and_dark() {
        assert_ne!(Tokens::light().colors, Tokens::dark().colors);
    }

    #[test]
    fn opaque_canvas_strips_the_glass_alpha_and_keeps_the_hue() {
        let mut tokens = Tokens::dark();
        tokens.colors.bg_canvas_default = Color::from_rgba8(12, 34, 56, 0.5);
        let surface = tokens.opaque_canvas();
        assert_eq!(surface.a, 1.0);
        assert_eq!(
            (surface.r, surface.g, surface.b),
            (12.0 / 255.0, 34.0 / 255.0, 56.0 / 255.0)
        );
    }

    #[test]
    fn shadows_raised_is_lighter_than_floating() {
        for tokens in [Tokens::light(), Tokens::dark()] {
            let shadow = tokens.shadow;
            assert!(shadow.raised.color.a < shadow.floating.color.a);
            assert_eq!(shadow.raised.color.a, 0.1);
            assert_eq!(shadow.floating.color.a, 0.2);
            assert_eq!(shadow.raised.offset, Vector { x: 0.0, y: 4.0 });
            assert_eq!(shadow.floating.blur_radius, 24.0);
            // A shadow is dark in the dark palette too.
            assert!(shadow.floating.color.r < 0.2);
        }
    }

    #[test]
    fn space_scale_is_4px_and_x2_is_8px() {
        let space = Tokens::default().space;
        assert_eq!(space.scale, 4.0);
        assert_eq!(space.x2, 8.0);
    }

    #[test]
    fn high_contrast_palettes_differ_from_base() {
        assert_ne!(Tokens::light_hc().colors, Tokens::light().colors);
        assert_ne!(Tokens::dark_hc().colors, Tokens::dark().colors);
    }

    #[test]
    fn text_primary_resolves_in_light_and_dark() {
        let light = Tokens::light().colors.text_primary;
        let dark = Tokens::dark().colors.text_primary;
        assert_eq!(light, Tokens::light().colors.gray_1400);
        assert_ne!(light, dark);
    }

    #[test]
    fn semantic_alias_get_matches_field() {
        let colors = Tokens::dark().colors;
        assert_eq!(
            colors.get("--cpd-color-text-primary"),
            Some(colors.text_primary)
        );
        assert_eq!(
            colors.get("--cpd-color-bg-canvas-default"),
            Some(colors.bg_canvas_default)
        );
        assert_eq!(
            colors.get("--cpd-color-bg-canvas-default-level-1"),
            Some(colors.bg_canvas_default_level_1)
        );
    }

    #[test]
    fn overriding_primitive_cascades_to_semantic() {
        // text-primary, icon-primary and bg-action-primary-rest all resolve to gray-1400.
        let mut colors = Tokens::light().colors;
        let probe = rgb(1, 2, 3);
        assert!(colors.set("--cpd-color-gray-1400", probe));
        assert_eq!(colors.text_primary, probe);
        assert_eq!(colors.icon_primary, probe);
        assert_eq!(colors.bg_action_primary_rest, probe);
    }

    #[test]
    fn explicit_semantic_override_survives_primitive_override() {
        let mut colors = Tokens::light().colors;
        let explicit = rgb(1, 2, 3);
        let primitive = rgb(4, 5, 6);
        assert!(colors.set("--cpd-color-text-primary", explicit));
        assert!(colors.set("--cpd-color-gray-1400", primitive));
        assert_eq!(colors.text_primary, explicit);
        assert_eq!(colors.icon_primary, primitive);
    }

    #[test]
    fn override_does_not_touch_unrelated_semantics() {
        // text-secondary is gray-900, border-focused is blue-900: neither follows gray-1400.
        let before = Tokens::light().colors;
        let mut colors = before.clone();
        assert!(colors.set("--cpd-color-gray-1400", rgb(1, 2, 3)));
        assert_eq!(colors.text_secondary, before.text_secondary);
        assert_eq!(colors.border_focused, before.border_focused);
        assert_eq!(colors.bg_canvas_default, before.bg_canvas_default);
    }

    #[test]
    fn cascade_follows_theme_specific_alias() {
        // bg-canvas-default-level-1 is gray-300 in dark, theme-bg in light.
        let probe = rgb(1, 2, 3);
        let mut dark = Tokens::dark().colors;
        assert!(dark.set("--cpd-color-gray-300", probe));
        assert_eq!(dark.bg_canvas_default_level_1, probe);

        let mut light = Tokens::light().colors;
        assert!(light.set("--cpd-color-gray-300", probe));
        assert_ne!(light.bg_canvas_default_level_1, probe);
        assert!(light.set("--cpd-color-theme-bg", probe));
        assert_eq!(light.bg_canvas_default_level_1, probe);
    }
}
