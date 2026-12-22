//! Bundled fonts (D23), from `ui-kit/assets/fonts/` (see `SOURCES.md` there).
//!
//! - Inter (SIL OFL 1.1) for all text: `SANS` is the family, `weight` picks the weight.
//! - Twemoji (Mozilla's COLR build, `Twemoji Mozilla`) for colour emoji: `EMOJI`.
//!
//! Attribution (Help & About must show it): the Twemoji emoji art is CC-BY 4.0, so
//! `w5-emoji-attribution` (`i18n/en/w5.ftl`) is required wherever the fonts ship.

use std::borrow::Cow;
use std::sync::{Mutex, PoisonError, RwLock};

use iced::Font;
use iced::font::{Family, Weight};

/// Inter, regular weight.
pub const INTER_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");
/// Inter, medium weight.
pub const INTER_MEDIUM: &[u8] = include_bytes!("../../../assets/fonts/Inter-Medium.ttf");
/// Inter, semibold weight.
pub const INTER_SEMIBOLD: &[u8] = include_bytes!("../../../assets/fonts/Inter-SemiBold.ttf");
/// Inter, bold weight.
pub const INTER_BOLD: &[u8] = include_bytes!("../../../assets/fonts/Inter-Bold.ttf");
/// Inter, italic.
pub const INTER_ITALIC: &[u8] = include_bytes!("../../../assets/fonts/Inter-Italic.ttf");
/// Twemoji, COLR v0 colour glyphs (Mozilla build).
pub const TWEMOJI: &[u8] = include_bytes!("../../../assets/fonts/Twemoji.Mozilla.ttf");

/// The family name of the Inter faces, as the font database reads it.
const SANS_NAME: &str = "Inter";
/// The family name of the Twemoji face, as the font database reads it.
const EMOJI_NAME: &str = "Twemoji Mozilla";

/// The text font: Inter, at the regular weight.
pub const SANS: Font = Font::with_name(SANS_NAME);

/// The colour emoji font.
pub const EMOJI: Font = Font::with_name(EMOJI_NAME);

/// Every bundled font file, for `Settings::fonts` or `iced::font::load`.
pub fn bundled() -> Vec<Cow<'static, [u8]>> {
    [
        INTER_REGULAR,
        INTER_MEDIUM,
        INTER_SEMIBOLD,
        INTER_BOLD,
        INTER_ITALIC,
        TWEMOJI,
    ]
    .into_iter()
    .map(Cow::Borrowed)
    .collect()
}

/// The text family of the app, which a settings change replaces while the app runs. A name is
/// leaked once (names are interned) because a [`Font`] holds a `&'static str`.
struct TextFamily {
    /// The chosen system family, `None` for the bundled Inter.
    current: RwLock<Option<&'static str>>,
    /// Every name given so far: a family is leaked once however often it is chosen again.
    interned: Mutex<Vec<&'static str>>,
}

impl TextFamily {
    const fn new() -> Self {
        Self {
            current: RwLock::new(None),
            interned: Mutex::new(Vec::new()),
        }
    }

    /// Sets the family from the setting: a blank name or `None` means the bundled font. Returns
    /// whether the family changed.
    fn set(&self, name: Option<&str>) -> bool {
        let wanted = chosen_family(name).map(|name| self.intern(name));
        let mut current = self.current.write().unwrap_or_else(PoisonError::into_inner);
        let changed = *current != wanted;
        *current = wanted;
        changed
    }

    fn intern(&self, name: &str) -> &'static str {
        let mut names = self.interned.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(known) = names.iter().copied().find(|known| *known == name) {
            return known;
        }
        let leaked: &'static str = Box::leak(name.to_owned().into_boxed_str());
        names.push(leaked);
        leaked
    }

    fn get(&self) -> &'static str {
        self.current
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .unwrap_or(SANS_NAME)
    }
}

/// The family of the running app.
static TEXT_FAMILY: TextFamily = TextFamily::new();

/// Sets the text family: the system font of Appearance ("Use a system font"), or the bundled
/// Inter for `None` or a blank name. It applies live: every text is drawn with [`text_font`] or
/// [`weight`], read at each view, so the next frame uses the new family. An unknown family is not
/// an error: the text system falls back to another face. Returns whether the family changed.
pub fn set_text_family(name: Option<&str>) -> bool {
    TEXT_FAMILY.set(name)
}

/// The family a stored name asks for: the trimmed name, `None` when it is blank.
fn chosen_family(name: Option<&str>) -> Option<&str> {
    name.map(str::trim).filter(|name| !name.is_empty())
}

/// The family of the text: the system font chosen in Appearance, else Inter.
fn text_family() -> &'static str {
    TEXT_FAMILY.get()
}

/// The font of the text without its own font: the text family.
///
/// iced fixes its default font when the window opens, so the app never relies on it: [`text`],
/// [`weight`] and the inputs give this font to every widget, and a change of family reaches them
/// at the next view.
pub fn text_font() -> Font {
    Font::with_name(text_family())
}

/// iced's `text` widget with the text family (see [`text_font`]). Use it instead of
/// `iced::widget::text`: that one draws with the font iced fixed at start-up.
pub fn text<'a, Theme, Renderer>(
    content: impl iced::widget::text::IntoFragment<'a>,
) -> iced::widget::Text<'a, Theme, Renderer>
where
    Theme: iced::widget::text::Catalog + 'a,
    Renderer: iced::advanced::text::Renderer<Font = Font>,
{
    iced::widget::Text::new(content).font(text_font())
}

/// The text family at `weight` (regular, medium, semibold or bold are bundled for Inter; a system
/// font draws the weights it has).
pub fn weight(weight: Weight) -> Font {
    Font {
        family: Family::Name(text_family()),
        weight,
        ..Font::DEFAULT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every bundled file, with the name it is shipped under.
    fn files() -> [(&'static str, &'static [u8]); 6] {
        [
            ("Inter-Regular", INTER_REGULAR),
            ("Inter-Medium", INTER_MEDIUM),
            ("Inter-SemiBold", INTER_SEMIBOLD),
            ("Inter-Bold", INTER_BOLD),
            ("Inter-Italic", INTER_ITALIC),
            ("Twemoji.Mozilla", TWEMOJI),
        ]
    }

    #[test]
    fn bundled_fonts_parse() {
        for (name, bytes) in files() {
            assert!(!bytes.is_empty(), "{name} is empty");
            let magic = &bytes[..4];
            assert!(
                magic == [0x00, 0x01, 0x00, 0x00] || magic == b"OTTO",
                "{name} does not start with a TrueType or OpenType magic: {magic:?}"
            );
        }
        assert_eq!(bundled().len(), files().len());
    }

    #[test]
    fn bundled_fonts_have_expected_family_names() {
        let Ok(mut system) = iced::advanced::graphics::text::font_system().write() else {
            panic!("font system lock poisoned");
        };
        for bytes in bundled() {
            system.load_font(bytes);
        }
        let faces: Vec<(Vec<String>, u16, bool)> = system
            .raw()
            .db()
            .faces()
            .map(|face| {
                let families = face.families.iter().map(|(name, _)| name.clone()).collect();
                // `fontdb` is not a dependency of ui: read the style through its Debug name.
                let italic = format!("{:?}", face.style) == "Italic";
                (families, face.weight.0, italic)
            })
            .collect();
        let inter = |weight: u16, italic: bool| {
            faces.iter().any(|(families, w, it)| {
                *w == weight && *it == italic && families.iter().any(|f| f == SANS_NAME)
            })
        };
        assert!(inter(400, false), "Inter Regular not found");
        assert!(inter(500, false), "Inter Medium not found");
        assert!(inter(600, false), "Inter SemiBold not found");
        assert!(inter(700, false), "Inter Bold not found");
        assert!(inter(400, true), "Inter Italic not found");
        assert!(
            faces
                .iter()
                .any(|(families, _, _)| families.iter().any(|f| f == EMOJI_NAME)),
            "Twemoji Mozilla not found"
        );
    }

    #[test]
    fn chosen_family_is_trimmed_and_blank_means_bundled() {
        assert_eq!(chosen_family(None), None);
        assert_eq!(chosen_family(Some("")), None);
        assert_eq!(chosen_family(Some("  \t ")), None);
        assert_eq!(
            chosen_family(Some("  Atkinson Hyperlegible ")),
            Some("Atkinson Hyperlegible")
        );
    }

    #[test]
    fn text_family_changes_live_and_reports_the_change() {
        let family = TextFamily::new();
        assert_eq!(family.get(), SANS_NAME);
        assert!(!family.set(None), "no change from the default");
        assert!(family.set(Some(" Atkinson Hyperlegible ")));
        assert_eq!(family.get(), "Atkinson Hyperlegible");
        assert!(!family.set(Some("Atkinson Hyperlegible")), "same family");
        assert!(family.set(Some("DejaVu Sans")));
        assert_eq!(family.get(), "DejaVu Sans");
        assert!(
            family.set(Some("  ")),
            "blank goes back to the bundled font"
        );
        assert_eq!(family.get(), SANS_NAME);
    }

    #[test]
    fn a_family_is_leaked_once() {
        let family = TextFamily::new();
        family.set(Some("Atkinson"));
        let first = family.get().as_ptr();
        family.set(Some("Other"));
        family.set(Some("Atkinson"));
        assert_eq!(family.get().as_ptr(), first);
    }

    #[test]
    fn text_font_is_the_bundled_default_until_a_family_is_set() {
        // Nothing in the tests sets the global family (tests run in parallel).
        assert_eq!(text_family(), SANS_NAME);
        assert_eq!(weight(Weight::Semibold).family, Family::Name(SANS_NAME));
        assert_eq!(text_font().family, Family::Name(SANS_NAME));
    }
}
