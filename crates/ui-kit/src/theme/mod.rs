//! Theme tokens (W5.2): colours, spacing, radii, fonts. The only place with colour values.
//!
//! The palette is chosen from the user's [`Mode`] and the OS setting ([`detect_system`],
//! or [`system_theme_changes`] to follow it live). Bundled fonts live in [`fonts`].
//! Views read the active tokens ([`active`]), set by the app ([`set_active`]).

pub mod colour;
pub mod custom;
pub mod fonts;
pub mod ink;
pub mod tokens;

use std::cell::RefCell;
use std::sync::{Arc, LazyLock, PoisonError, RwLock};

use iced::Subscription;
use iced::futures::channel::mpsc;
use iced::futures::{SinkExt, Stream};

pub use tokens::Tokens;

/// A colour the message itself gives (a `font color` or a `data-mx-color`), as red, green and blue.
/// It is the content's colour, not the palette's: it is built here, with the other colours the UI
/// draws from.
pub fn message_colour([red, green, blue]: [u8; 3]) -> iced::Color {
    iced::Color::from_rgb8(red, green, blue)
}

/// The active tokens and the iced theme built from them, kept together so that
/// [`active_iced_theme`] clones a cached value.
#[derive(Clone)]
struct Active {
    tokens: Arc<Tokens>,
    iced: iced::Theme,
}

impl Active {
    /// The active state for `tokens`: builds the iced theme once, here.
    fn of(tokens: Tokens) -> Self {
        let iced = tokens.iced_theme(ICED_THEME_NAME);
        Self {
            tokens: Arc::new(tokens),
            iced,
        }
    }
}

/// Name of the iced theme built from the active tokens.
const ICED_THEME_NAME: &str = "Lattice";

/// The active tokens: what every view reads. Process-wide, starts as [`Tokens::default`].
static ACTIVE: LazyLock<RwLock<Active>> =
    LazyLock::new(|| RwLock::new(Active::of(Tokens::default())));

/// The active tokens. A cheap clone of an `Arc`: views call it once per `view()` and pass
/// the value down. A poisoned lock is recovered (the value is replaced whole, never half
/// written), so this never panics.
pub fn active() -> Arc<Tokens> {
    if let Some(tokens) = SCOPE.with_borrow(Clone::clone) {
        return tokens;
    }
    ACTIVE
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .tokens
        .clone()
}

thread_local! {
    /// The tokens [`scoped`] gives to what is built inside it.
    static SCOPE: RefCell<Option<Arc<Tokens>>> = const { RefCell::new(None) };
}

/// Runs `build` with `tokens` in place of the active ones, on this thread: the widgets it builds
/// are drawn with them. The theme editor keeps its own controls readable this way while the
/// rest of the app shows a draft. A widget that reads [`active`] later (when it is drawn) is not
/// covered: build those outside.
pub fn scoped<T>(tokens: Arc<Tokens>, build: impl FnOnce() -> T) -> T {
    /// Puts the previous scope back, even if `build` panics.
    struct Restore(Option<Arc<Tokens>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            SCOPE.set(self.0.take());
        }
    }
    let _restore = Restore(SCOPE.replace(Some(tokens)));
    build()
}

/// Makes `tokens` the active tokens. The app calls it on startup and whenever the theme,
/// the font scale or the system variant changes; views built after the call see it.
/// The iced theme is built here, once, not on every read.
pub fn set_active(tokens: Tokens) {
    let next = Active::of(tokens);
    *ACTIVE.write().unwrap_or_else(PoisonError::into_inner) = next;
}

/// The iced theme of the active tokens (see [`Tokens::iced_theme`]). A clone of the value
/// cached by [`set_active`].
pub fn active_iced_theme() -> iced::Theme {
    ACTIVE
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .iced
        .clone()
}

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
        // dark_light's watcher blocks forever: pump it from a detached thread, never from a
        // `spawn_blocking` task. Dropping a tokio runtime waits for its blocking tasks, so a
        // pump on iced's runtime froze the window on quit, when iced drops that runtime.
        let pump = std::thread::Builder::new()
            .name("theme-watch".to_owned())
            .spawn(move || match dark_light::subscribe() {
                Ok(watcher) => {
                    for mode in watcher.iter() {
                        if changes_tx.blocking_send(variant_of(mode)).is_err() {
                            break;
                        }
                    }
                }
                Err(error) => tracing::debug!(%error, "system theme watch unavailable"),
            });
        if let Err(error) = pump {
            tracing::debug!(%error, "cannot start the system theme watch");
        }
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

    /// An iced theme whose palette is these tokens: stock iced widgets (text inputs,
    /// buttons, scrollbars) then match the screens. `name` is shown in iced's theme list.
    pub fn iced_theme(&self, name: &'static str) -> iced::Theme {
        let colors = &self.colors;
        iced::Theme::custom(
            name,
            iced::theme::Palette {
                background: colors.bg_canvas_default,
                text: colors.text_primary,
                primary: colors.bg_action_primary_rest,
                success: colors.text_success_primary,
                warning: colors.text_warning_primary,
                danger: colors.text_critical_primary,
            },
        )
    }
}

/// The tests share the process-wide active tokens: they run one at a time.
#[cfg(test)]
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_defaults_to_light_tokens() {
        let _serial = serial();
        assert_eq!(*active(), Tokens::light());
    }

    #[test]
    fn set_active_is_seen_by_active() {
        let _serial = serial();
        set_active(Tokens::dark());
        assert_eq!(*active(), Tokens::dark());
        set_active(Tokens::default());
        assert_eq!(*active(), Tokens::light());
    }

    #[test]
    fn scoped_tokens_last_as_long_as_the_build() {
        let _serial = serial();
        let inside = scoped(Arc::new(Tokens::dark()), || {
            scoped(Arc::new(Tokens::dark_hc()), active);
            active()
        });
        assert_eq!(*inside, Tokens::dark());
        assert_eq!(*active(), Tokens::light());
    }

    #[test]
    fn active_survives_poisoned_lock() {
        let _serial = serial();
        let poisoner = std::thread::spawn(|| {
            let _held = ACTIVE.write();
            panic!("poison the active tokens");
        });
        assert!(poisoner.join().is_err());
        assert!(ACTIVE.is_poisoned());
        assert_eq!(*active(), Tokens::light());
        set_active(Tokens::dark());
        assert_eq!(*active(), Tokens::dark());
        set_active(Tokens::default());
    }

    #[test]
    fn active_iced_theme_follows_set_active() {
        let _serial = serial();
        set_active(Tokens::dark());
        let palette = active_iced_theme().palette();
        assert_eq!(palette.background, Tokens::dark().colors.bg_canvas_default);
        set_active(Tokens::default());
        let palette = active_iced_theme().palette();
        assert_eq!(palette.background, Tokens::light().colors.bg_canvas_default);
    }

    #[test]
    fn iced_theme_palette_uses_token_colours() {
        let _serial = serial();
        let tokens = Tokens::light();
        let palette = tokens.iced_theme("test").palette();
        assert_eq!(palette.background, tokens.colors.bg_canvas_default);
        assert_eq!(palette.text, tokens.colors.text_primary);
        assert_eq!(palette.primary, tokens.colors.bg_action_primary_rest);
        assert_eq!(palette.danger, tokens.colors.text_critical_primary);
    }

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
