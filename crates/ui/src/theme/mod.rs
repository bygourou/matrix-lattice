//! Theme tokens (W5.2): colours, spacing, radii, fonts. The only place with colour values.
//!
//! The palette is chosen from the user's [`Mode`] and the OS setting ([`detect_system`],
//! or [`system_theme_changes`] to follow it live). Bundled fonts live in [`fonts`].

pub mod fonts;
pub mod tokens;

use iced::Subscription;
use iced::futures::channel::mpsc;
use iced::futures::{SinkExt, Stream};

pub use tokens::Tokens;

/// Smallest font scale [`Tokens::scaled`] applies.
const MIN_SCALE: f32 = 0.5;
/// Largest font scale [`Tokens::scaled`] applies.
const MAX_SCALE: f32 = 3.0;

/// The user's theme setting. `System` follows the OS light/dark preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// Follow the OS setting.
    #[default]
    System,
    /// Always light.
    Light,
    /// Always dark.
    Dark,
}

/// A concrete light or dark variant, as the OS reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Variant {
    /// Light.
    Light,
    /// Dark.
    Dark,
}

/// The OS light/dark setting now. Light when the platform cannot tell (error or no
/// preference), which is logged at debug level.
pub fn detect_system() -> Variant {
    match dark_light::detect() {
        Ok(dark_light::Mode::Unspecified) => {
            tracing::debug!("system theme unspecified, using light");
            Variant::Light
        }
        Ok(mode) => variant_of(mode),
        Err(error) => {
            tracing::debug!(%error, "system theme unknown, using light");
            Variant::Light
        }
    }
}

/// The OS light/dark setting, each time it changes. The stream ends when the platform
/// cannot watch the setting (logged at debug level); the app then keeps its last value.
pub fn system_theme_changes() -> Subscription<Variant> {
    Subscription::run(watch_system)
}

fn watch_system() -> impl Stream<Item = Variant> {
    iced::stream::channel(4, async |mut output: mpsc::Sender<Variant>| {
        let (changes_tx, mut changes) = tokio::sync::mpsc::channel(4);
        // dark_light's watcher blocks on its own thread: pump it from a blocking task.
        let _pump = tokio::task::spawn_blocking(move || match dark_light::subscribe() {
            Ok(watcher) => {
                for mode in watcher.iter() {
                    if changes_tx.blocking_send(variant_of(mode)).is_err() {
                        break;
                    }
                }
            }
            Err(error) => tracing::debug!(%error, "system theme watch unavailable"),
        });
        while let Some(variant) = changes.recv().await {
            if output.send(variant).await.is_err() {
                break;
            }
        }
    })
}

/// Maps dark_light's mode: anything but dark is light.
fn variant_of(mode: dark_light::Mode) -> Variant {
    match mode {
        dark_light::Mode::Dark => Variant::Dark,
        dark_light::Mode::Light | dark_light::Mode::Unspecified => Variant::Light,
    }
}

impl Tokens {
    /// The tokens for `mode`. `system` is the detected OS variant (see [`detect_system`]),
    /// used only for [`Mode::System`]: this function is pure, so it can be tested.
    pub fn for_mode(mode: Mode, system: Variant, high_contrast: bool) -> Self {
        let variant = match mode {
            Mode::System => system,
            Mode::Light => Variant::Light,
            Mode::Dark => Variant::Dark,
        };
        match (variant, high_contrast) {
            (Variant::Light, false) => Self::light(),
            (Variant::Light, true) => Self::light_hc(),
            (Variant::Dark, false) => Self::dark(),
            (Variant::Dark, true) => Self::dark_hc(),
        }
    }

    /// These tokens with the font sizes multiplied by `factor`, for the user's text
    /// scaling. Line heights are unitless ratios, so they follow the sizes. Spacing,
    /// radii and colours are unchanged. `factor` is
    /// clamped to `0.5..=3.0`; NaN means 1.0.
    pub fn scaled(&self, factor: f32) -> Self {
        let factor = if factor.is_nan() {
            1.0
        } else {
            factor.clamp(MIN_SCALE, MAX_SCALE)
        };
        let mut tokens = self.clone();
        let font = &mut tokens.font;
        for value in [
            &mut font.size_body_xs,
            &mut font.size_body_sm,
            &mut font.size_body_md,
            &mut font.size_body_lg,
            &mut font.size_heading_sm,
            &mut font.size_heading_md,
            &mut font.size_heading_lg,
            &mut font.size_heading_xl,
            &mut font.size_root,
        ] {
            *value *= factor;
        }
        tokens
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_defaults_to_system() {
        assert_eq!(Mode::default(), Mode::System);
    }

    #[test]
    fn for_mode_system_follows_detected_variant() {
        assert_eq!(
            Tokens::for_mode(Mode::System, Variant::Light, false),
            Tokens::light()
        );
        assert_eq!(
            Tokens::for_mode(Mode::System, Variant::Dark, false),
            Tokens::dark()
        );
        assert_eq!(
            Tokens::for_mode(Mode::System, Variant::Light, true),
            Tokens::light_hc()
        );
        assert_eq!(
            Tokens::for_mode(Mode::System, Variant::Dark, true),
            Tokens::dark_hc()
        );
    }

    #[test]
    fn for_mode_explicit_ignores_system() {
        assert_eq!(
            Tokens::for_mode(Mode::Light, Variant::Dark, false),
            Tokens::light()
        );
        assert_eq!(
            Tokens::for_mode(Mode::Dark, Variant::Light, false),
            Tokens::dark()
        );
        assert_eq!(
            Tokens::for_mode(Mode::Dark, Variant::Light, true),
            Tokens::dark_hc()
        );
    }

    #[test]
    fn scaled_multiplies_sizes_not_spacing() {
        let base = Tokens::light();
        let scaled = base.scaled(2.0);
        assert_eq!(scaled.font.size_body_md, base.font.size_body_md * 2.0);
        assert_eq!(scaled.font.size_heading_xl, base.font.size_heading_xl * 2.0);
        assert_eq!(scaled.font.size_root, base.font.size_root * 2.0);
        // Line heights are unitless ratios of the font size: they follow the size already.
        assert_eq!(
            scaled.font.line_height_regular,
            base.font.line_height_regular
        );
        assert_eq!(scaled.font.weight_medium, base.font.weight_medium);
        assert_eq!(scaled.space, base.space);
        assert_eq!(scaled.radius, base.radius);
        assert_eq!(scaled.colors, base.colors);
    }

    #[test]
    fn scaled_clamps_and_handles_nan() {
        let base = Tokens::light();
        assert_eq!(base.scaled(10.0), base.scaled(3.0));
        assert_eq!(base.scaled(0.0), base.scaled(0.5));
        assert_eq!(base.scaled(f32::NAN), base);
        assert_eq!(base.scaled(1.0), base);
    }
}
