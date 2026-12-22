//! User-visible strings, from Fluent files (`i18n/<tag>/<ws>.ftl`, listed in `langs.rs`).
//!
//! ## How `t!` resolves
//!
//! `t!("key")` and `t!("key", name = value)` format the message `key` in the selected
//! language. The selection is process-wide ([`set_language`]), so every thread (iced view
//! code, tokio tasks) sees the same language. The lookup has three steps:
//!
//! 1. the selected language's message;
//! 2. the English message (languages other than English fall back to it);
//! 3. the key itself, so a gap shows on screen instead of crashing.
//!
//! A key missing from the selected language is logged at debug once per key and language,
//! not on every frame. Fluent errors (a missing argument) are logged and the text is kept.
//! Plurals and numbers follow the CLDR rules of the selected language, through the bundle's
//! memoizer.
//!
//! The pseudo-locale `en-XA` ([`languages_with_qa`]) formats the English messages, then
//! accents every ASCII letter and wraps the result in brackets. Untranslated or hard-coded
//! text stands out in screenshots. String arguments (`name = "Ada"`) are wrapped in private-use
//! delimiters before formatting and kept as written, so a name stays readable; numbers are
//! formatted before the transform, so plurals stay correct. A string used as a Fluent selector
//! is wrapped too and no longer matches its variant under the pseudo-locale.
//!
//! ## Languages and switching
//!
//! - [`languages`] is the user-facing list (English first); [`language_name`] gives the
//!   endonym of a tag.
//! - [`current_language`], [`is_rtl`] and [`direction`] describe the selection.
//! - [`set_language`] switches (an unknown tag is an error and changes nothing). Every switch
//!   bumps [`revision`], so a screen or subscription can detect it cheaply. Views call `t!`
//!   on each frame, so the new language shows on the next redraw; the app must send a
//!   message (or request a redraw) for a change that happens while nothing else moves.
//! - [`initial_language`] picks the start language: the saved choice, else the system
//!   language (negotiated), else English. The app persists the choice; W6's picker calls
//!   [`set_language`].
//!
//! ## Adding a language
//!
//! Add one entry to `LANGUAGES` in `langs.rs` (tag, endonym, `rtl`, `sources` listing each
//! `i18n/<tag>/<ws>.ftl` with `include_str!`) and create those files. `langs.rs` will be
//! generated from element-web's strings by `tools/import_element_i18n.py` (5.11b).
//! Every embedded file must parse: [`load_errors`] and the tests check every language.
//!
//! ## Direction
//!
//! RTL is a flag only today: [`is_rtl`] is true for a right-to-left language. iced 0.14 does
//! not mirror layouts, so a screen reads it to flip the order of its row where that matters.
//! Real mirroring is a later task.
//!
//! TODO (RTL task): `set_use_isolating(false)` is set on every bundle, so Fluent adds no
//! bidi isolation marks around placeables. In a right-to-left message, a placeable such as
//! `{ $name }` then takes its direction from the surrounding text and can reorder punctuation
//! next to it. The RTL task must choose between isolation marks around placeables and a check
//! of the rendered text, and test both with a right-to-left message that has a placeable.

mod langs;
mod negotiate;

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashSet;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError, RwLock};

use fluent::concurrent::FluentBundle as Bundle;
use fluent::{FluentArgs, FluentResource};
use unic_langid::LanguageIdentifier;

/// A value of a Fluent argument: a string or a number (`i64`, `u64`, `usize`, `f64`, ...).
/// `t!` converts its `name = value` pairs with `From`, so call sites pass the value as is.
pub use fluent::FluentValue;
pub use langs::Language;
/// The platform hooks: [`negotiate`] takes a list of preferred tags (the platform's own on
/// Windows and macOS), [`system_languages`] reads the environment on Unix.
pub use negotiate::{negotiate, system_languages};

/// Direction of the text of the selected language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Ltr,
    Rtl,
}

/// A language tag that is not in the table.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LanguageError {
    #[error("unknown language tag `{0}`")]
    Unknown(String),
}

/// The languages offered to the user, English first, then by tag.
pub fn languages() -> &'static [Language] {
    langs::LANGUAGES
}

/// The user-facing languages and the pseudo-locales for QA.
pub fn languages_with_qa() -> Vec<&'static Language> {
    langs::LANGUAGES.iter().chain(langs::QA_LANGUAGES).collect()
}

/// The endonym of the language with this tag (`"Français"` for `fr`), if the table has it.
pub fn language_name(tag: &str) -> Option<&'static str> {
    langs::find(tag).map(|language| language.name)
}

/// The tag of the selected language, as written in the table (`"en"` by default).
pub fn current_language() -> &'static str {
    current().tag
}

/// True when the selected language is written right to left.
pub fn is_rtl() -> bool {
    current().rtl
}

/// The direction of the selected language.
pub fn direction() -> Direction {
    if is_rtl() {
        Direction::Rtl
    } else {
        Direction::Ltr
    }
}

/// Counts the switches of [`set_language`] since start-up.
pub fn revision() -> u64 {
    let isolated = ISOLATED.with(|slot| slot.borrow().as_ref().map(|i| i.revision));
    isolated.unwrap_or_else(|| REVISION.load(Ordering::SeqCst))
}

/// Switches the process to the language with this tag (case-insensitive). An unknown tag is
/// an error and the selection stays as it was. Switching to the current language does
/// nothing.
pub fn set_language(tag: &str) -> Result<(), LanguageError> {
    let language = langs::find(tag).ok_or_else(|| LanguageError::Unknown(tag.to_owned()))?;
    if current().tag == language.tag {
        return Ok(());
    }
    // Built outside the lock: the lock is held only for the swap.
    install(Arc::new(Catalog::for_language(language)));
    Ok(())
}

/// The language to start in: `saved` when it is a user-facing tag, else the first system
/// language that is available (see [`system_languages`]), else English.
pub fn initial_language(saved: Option<&str>) -> String {
    let available: Vec<&str> = languages().iter().map(|language| language.tag).collect();
    negotiate::choose_initial(saved, &system_languages(), &available)
}

/// Formats the message `key` for the current language. Returns the key itself when the
/// message is missing, so a gap shows up on screen instead of crashing.
pub fn tr(key: &str) -> String {
    current().format(key, None)
}

/// Formats the message `key` with the named arguments `args` (`{ $name }` in the message).
/// Prefer the [`t!`](crate::t) macro, which builds `args` from `name = value` pairs.
pub fn tr_args<'a, const N: usize>(key: &str, args: [(&'a str, FluentValue<'a>); N]) -> String {
    let catalog = current();
    let mut fluent_args = FluentArgs::with_capacity(N);
    for (name, value) in args {
        let value = match value {
            FluentValue::String(text) if catalog.pseudo => {
                FluentValue::String(Cow::Owned(format!("{GUARD_OPEN}{text}{GUARD_CLOSE}")))
            }
            other => other,
        };
        fluent_args.set(name, value);
    }
    catalog.format(key, Some(&fluent_args))
}

/// Problems found while building the selected language's bundles (parse and overlap
/// errors). Empty when all is well.
pub fn load_errors() -> Vec<String> {
    current().errors.clone()
}

/// Looks up a user-visible string by its Fluent key, e.g. `t!("w5-placeholder")`.
/// Every string shown to the user goes through this macro.
///
/// With arguments: `t!("w5-test-greeting", name = "Ada")`, `t!("w6-x", count = 3usize)`.
/// Numbers select plural variants in the message (`{ $count -> [one] ... *[other] ... }`).
#[macro_export]
macro_rules! t {
    ($key:literal) => {
        $crate::i18n::tr($key)
    };
    ($key:literal, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::i18n::tr_args(
            $key,
            [$((stringify!($name), $crate::i18n::FluentValue::from($value))),+],
        )
    };
}

/// The selected language and the lookup chain over its bundles.
struct Catalog {
    /// The tag, as written in the table.
    tag: &'static str,
    rtl: bool,
    /// Accents the output (the pseudo-locale).
    pseudo: bool,
    /// The selected language's messages.
    primary: Bundle<FluentResource>,
    /// The English messages, for a language that lacks some. `None` for English itself and
    /// for the pseudo-locale (which is English).
    fallback: Option<Bundle<FluentResource>>,
    errors: Vec<String>,
    /// The keys whose problems were already logged (missing, or a formatting error), so a
    /// frame that asks for the same key again logs nothing. Capped by [`MAX_REPORTED`].
    seen: Mutex<HashSet<String>>,
}

/// The longest list of keys remembered per language. Past it, new problems are not logged.
const MAX_REPORTED: usize = 1024;

/// The process-wide selection. Readers clone the `Arc` under a short read lock and format
/// without holding it.
static CURRENT: LazyLock<RwLock<Arc<Catalog>>> =
    LazyLock::new(|| RwLock::new(Arc::new(Catalog::for_language(langs::english()))));

/// Bumped by every switch of [`set_language`].
static REVISION: AtomicU64 = AtomicU64::new(0);

/// A thread's own selection and revision, while its [`IsolationGuard`] lives.
struct Isolated {
    catalog: Arc<Catalog>,
    revision: u64,
}

thread_local! {
    /// `Some` while this thread is isolated (tests only, see [`isolate_for_tests`]).
    static ISOLATED: RefCell<Option<Isolated>> = const { RefCell::new(None) };
}

fn current() -> Arc<Catalog> {
    let isolated = ISOLATED.with(|slot| slot.borrow().as_ref().map(|i| Arc::clone(&i.catalog)));
    isolated.unwrap_or_else(|| {
        let guard = CURRENT.read().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(&guard)
    })
}

/// Makes the selection of the calling thread its own, starting in English, until the guard is
/// dropped. Only tests call it: a test that switches language takes the guard first, so it
/// never changes the process-wide selection the other tests read. Production code never calls
/// it. The guard must be dropped on the thread that created it.
#[doc(hidden)]
#[must_use = "the isolation ends when the guard is dropped"]
pub fn isolate_for_tests() -> IsolationGuard {
    let fresh = Isolated {
        catalog: Arc::new(Catalog::for_language(langs::english())),
        revision: 0,
    };
    let previous = ISOLATED.with(|slot| slot.borrow_mut().replace(fresh));
    IsolationGuard {
        previous,
        _thread_bound: PhantomData,
    }
}

/// Ends the isolation of [`isolate_for_tests`] and restores the previous state of the thread.
#[doc(hidden)]
pub struct IsolationGuard {
    previous: Option<Isolated>,
    /// Not `Send`: the guard ends the isolation of the thread it was created on.
    _thread_bound: PhantomData<*const ()>,
}

impl Drop for IsolationGuard {
    fn drop(&mut self) {
        let previous = self.previous.take();
        ISOLATED.with(|slot| *slot.borrow_mut() = previous);
    }
}

/// Makes `catalog` the selection, on this thread when it is isolated, else process-wide.
fn install(catalog: Arc<Catalog>) {
    let rejected = ISOLATED.with(move |slot| match slot.borrow_mut().as_mut() {
        Some(isolated) => {
            isolated.catalog = catalog;
            isolated.revision += 1;
            None
        }
        None => Some(catalog),
    });
    if let Some(catalog) = rejected {
        let mut guard = CURRENT.write().unwrap_or_else(PoisonError::into_inner);
        *guard = catalog;
        REVISION.fetch_add(1, Ordering::SeqCst);
    }
}

impl Catalog {
    /// The catalog of a table entry. A pseudo-locale is English with the accents on.
    fn for_language(language: &'static Language) -> Self {
        let english = langs::english();
        let fallback = (!language.qa && language.tag != english.tag).then_some(english);
        Self::build(
            language.tag,
            language.rtl,
            language.qa,
            language.sources,
            fallback.map(|english| english.sources),
        )
    }

    /// A catalog from inline sources, with English as the fallback. Tests use it to check the
    /// RTL flag and the fallback chain with a language that is not shipped.
    #[cfg(test)]
    fn from_sources(tag: &'static str, rtl: bool, sources: &[(&str, &str)]) -> Self {
        Self::build(tag, rtl, false, sources, Some(langs::english().sources))
    }

    fn build(
        tag: &'static str,
        rtl: bool,
        pseudo: bool,
        sources: &[(&str, &str)],
        fallback: Option<&[(&str, &str)]>,
    ) -> Self {
        let mut errors = Vec::new();
        let primary = build_bundle(tag, sources, &mut errors);
        let fallback =
            fallback.map(|sources| build_bundle(langs::DEFAULT_TAG, sources, &mut errors));
        Self {
            tag,
            rtl,
            pseudo,
            primary,
            fallback,
            errors,
            seen: Mutex::new(HashSet::new()),
        }
    }

    /// The lookup chain of [`tr`]: the selected language, English, then the key.
    fn format(&self, key: &str, args: Option<&FluentArgs>) -> String {
        if let Some(text) = format_in(&self.primary, key, args, self) {
            return if self.pseudo { pseudo(&text) } else { text };
        }
        note_once(self, key, || {
            tracing::debug!(tag = self.tag, key, "missing translation key");
        });
        if let Some(text) = self
            .fallback
            .as_ref()
            .and_then(|bundle| format_in(bundle, key, args, self))
        {
            return text;
        }
        key.to_owned()
    }
}

/// Builds the bundle of one language from its sources. Broken messages are skipped and
/// reported in `errors`.
fn build_bundle(
    tag: &'static str,
    sources: &[(&str, &str)],
    errors: &mut Vec<String>,
) -> Bundle<FluentResource> {
    let langid: LanguageIdentifier = tag.parse().unwrap_or_else(|e| {
        report(errors, format!("{tag}: invalid language tag: {e}"));
        LanguageIdentifier::default()
    });
    let mut bundle = Bundle::new_concurrent(vec![langid]);
    bundle.set_use_isolating(false);
    for (name, source) in sources {
        let resource = match FluentResource::try_new((*source).to_owned()) {
            Ok(resource) => resource,
            Err((resource, parse_errors)) => {
                for e in &parse_errors {
                    report(errors, format!("{tag}/{name}: parse error: {e:?}"));
                }
                resource
            }
        };
        if let Err(overlap) = bundle.add_resource(resource) {
            for e in &overlap {
                report(errors, format!("{tag}/{name}: overlap: {e}"));
            }
        }
    }
    bundle
}

/// Logs a bundle problem at error level and keeps it for [`load_errors`].
fn report(errors: &mut Vec<String>, message: String) {
    tracing::error!("{message}");
    errors.push(message);
}

/// Runs `log` for a problem with `key`, unless it was already logged for this language. The
/// check does not allocate when the key is known; the list stops growing at [`MAX_REPORTED`].
fn note_once(catalog: &Catalog, key: &str, log: impl FnOnce()) {
    let mut seen = catalog.seen.lock().unwrap_or_else(PoisonError::into_inner);
    if seen.contains(key) || seen.len() >= MAX_REPORTED {
        return;
    }
    seen.insert(key.to_owned());
    log();
}

/// The text of `key` in one bundle, `None` when the bundle has no value for it.
fn format_in(
    bundle: &Bundle<FluentResource>,
    key: &str,
    args: Option<&FluentArgs>,
    catalog: &Catalog,
) -> Option<String> {
    let message = bundle.get_message(key)?;
    let pattern = message.value()?;
    let mut errors = Vec::new();
    let text = bundle.format_pattern(pattern, args, &mut errors);
    if !errors.is_empty() {
        note_once(catalog, key, || {
            tracing::debug!(
                tag = catalog.tag,
                key,
                ?errors,
                "translation formatting errors"
            );
        });
    }
    Some(text.into_owned())
}

/// Lookalike accents for `a`-`z` and `A`-`Z`, in alphabetical order.
const ACCENTED_LOWER: [char; 26] = [
    'à', 'ƀ', 'ç', 'đ', 'é', 'ƒ', 'ğ', 'ħ', 'í', 'ĵ', 'ķ', 'ŀ', 'ḿ', 'ñ', 'ö', 'þ', 'ǫ', 'ŕ', 'š',
    'ŧ', 'ú', 'ṽ', 'ŵ', 'ẋ', 'ý', 'ž',
];
const ACCENTED_UPPER: [char; 26] = [
    'Å', 'Ɓ', 'Ç', 'Đ', 'É', 'Ƒ', 'Ğ', 'Ħ', 'Í', 'Ĵ', 'Ķ', 'Ŀ', 'Ḿ', 'Ñ', 'Ö', 'Þ', 'Ǫ', 'Ŕ', 'Š',
    'Ŧ', 'Ú', 'Ṽ', 'Ŵ', 'Ẋ', 'Ý', 'Ž',
];

/// The pseudo-localisation of formatted text: ASCII letters get accents, the text is wrapped
/// in brackets. Other characters (digits, punctuation, placeables already formatted) stay.
fn pseudo(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('[');
    let mut guarded = false;
    for c in text.chars() {
        match c {
            GUARD_OPEN => guarded = true,
            GUARD_CLOSE => guarded = false,
            _ if guarded => out.push(c),
            _ => {
                let accented = if c.is_ascii_lowercase() {
                    ACCENTED_LOWER.get(usize::from(c as u8 - b'a'))
                } else if c.is_ascii_uppercase() {
                    ACCENTED_UPPER.get(usize::from(c as u8 - b'A'))
                } else {
                    None
                };
                out.push(accented.copied().unwrap_or(c));
            }
        }
    }
    out.push(']');
    out
}

/// Brackets a string argument before formatting in the pseudo-locale: the span is kept as
/// written by [`pseudo`], and the brackets are removed. Private-use characters, so no text
/// contains them.
const GUARD_OPEN: char = '\u{E000}';
const GUARD_CLOSE: char = '\u{E001}';

#[cfg(test)]
mod tests {
    use super::*;

    const RTL_SOURCE: &str = "\
greeting = مرحبا { $name }
only-in-arabic = نص عربي
";

    #[test]
    fn placeholder_keys_resolve() {
        assert_eq!(tr("w5-placeholder"), "W5");
        assert_eq!(tr("w6-placeholder"), "W6");
        assert_eq!(tr("w8-placeholder"), "W8");
        assert_eq!(tr("w10-placeholder"), "W10");
    }

    #[test]
    fn missing_key_returns_key() {
        assert_eq!(tr("no-such-key"), "no-such-key");
    }

    #[test]
    fn string_argument_is_interpolated() {
        assert_eq!(crate::t!("w5-test-greeting", name = "Ada"), "Hello Ada");
        let owned = String::from("Grace");
        assert_eq!(crate::t!("w5-test-greeting", name = owned), "Hello Grace");
    }

    #[test]
    fn number_argument_selects_the_plural_variant() {
        assert_eq!(crate::t!("w5-test-count", count = 1usize), "1 item");
        assert_eq!(crate::t!("w5-test-count", count = 3usize), "3 items");
        assert_eq!(crate::t!("w5-test-count", count = 0i64), "0 items");
        assert_eq!(crate::t!("w5-test-count", count = 1u32,), "1 item");
    }

    #[test]
    fn missing_argument_keeps_the_text() {
        // Fluent reports the missing variable and writes it as `{$name}`: no panic.
        assert_eq!(tr_args("w5-test-greeting", []), "Hello {$name}");
    }

    #[test]
    fn missing_key_with_arguments_returns_key() {
        assert_eq!(crate::t!("no-such-key", name = "Ada"), "no-such-key");
    }

    #[test]
    fn ftl_files_load_without_errors() {
        let errors = load_errors();
        assert!(errors.is_empty(), "Fluent errors: {errors:?}");
    }

    #[test]
    fn every_language_loads_without_errors() {
        for language in languages_with_qa() {
            let catalog = Catalog::for_language(language);
            assert!(
                catalog.errors.is_empty(),
                "{}: Fluent errors: {:?}",
                language.tag,
                catalog.errors
            );
        }
    }

    #[test]
    fn every_ftl_file_is_embedded() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../i18n/en");
        let entries = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("cannot list {dir}: {e}"));
        let embedded: Vec<&str> = langs::english()
            .sources
            .iter()
            .map(|(name, _)| *name)
            .collect();
        let mut found = 0;
        for entry in entries {
            let path = entry
                .unwrap_or_else(|e| panic!("cannot read {dir}: {e}"))
                .path();
            if path.extension().is_some_and(|ext| ext == "ftl") {
                found += 1;
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or_default();
                assert!(
                    embedded.contains(&name),
                    "{name} is not embedded in the English sources"
                );
            }
        }
        assert!(found > 0, "no .ftl files found in {dir}");
    }

    #[test]
    fn the_table_lists_english_first_then_sorted() {
        let tags: Vec<&str> = languages().iter().map(|language| language.tag).collect();
        assert_eq!(tags.first(), Some(&"en"));
        let rest = &tags[1..];
        assert!(rest.windows(2).all(|pair| pair[0] < pair[1]), "{tags:?}");
        assert!(languages().iter().all(|language| !language.qa));
    }

    #[test]
    fn the_pseudo_locale_is_only_listed_with_qa() {
        assert!(languages().iter().all(|language| language.tag != "en-XA"));
        let with_qa: Vec<&str> = languages_with_qa()
            .iter()
            .map(|language| language.tag)
            .collect();
        assert!(with_qa.contains(&"en-XA"));
        assert_eq!(language_name("en-XA"), Some("English (pseudo-locale)"));
        assert_eq!(language_name("xx"), None);
    }

    #[test]
    fn pseudo_accents_letters_and_keeps_the_rest() {
        assert_eq!(pseudo("items"), "[íŧéḿš]");
        assert_eq!(pseudo("3 Items!"), "[3 Íŧéḿš!]");
        assert_eq!(pseudo(""), "[]");
    }

    #[test]
    fn pseudo_keeps_guarded_spans_as_written() {
        let guarded = format!("Hi {GUARD_OPEN}Ada{GUARD_CLOSE}!");
        assert_eq!(pseudo(&guarded), "[Ħí Ada!]");
    }

    #[test]
    fn a_string_argument_stays_as_written_under_the_pseudo_locale() {
        let _isolation = isolate_for_tests();
        assert!(set_language("en-XA").is_ok());
        assert_eq!(crate::t!("w5-test-greeting", name = "Ada"), "[Ħéŀŀö Ada]");
        assert!(set_language("en").is_ok());
    }

    #[test]
    fn rtl_selection_on_an_isolated_thread_goes_through_the_real_path() {
        let _isolation = isolate_for_tests();
        let before = revision();
        install(Arc::new(Catalog::from_sources(
            "ar",
            true,
            &[("ar.ftl", RTL_SOURCE)],
        )));
        assert_eq!(revision(), before + 1);
        assert_eq!(current_language(), "ar");
        assert!(is_rtl());
        assert_eq!(direction(), Direction::Rtl);
        assert_eq!(crate::t!("greeting", name = "Ada"), "مرحبا Ada");
        // Not in Arabic: the English text, then the key for a key nobody has.
        assert_eq!(tr("w5-placeholder"), "W5");
        assert_eq!(tr("no-such-key"), "no-such-key");
    }

    #[test]
    fn pseudo_keeps_plural_output_correct() {
        let catalog = Catalog::for_language(
            langs::find("en-XA").unwrap_or_else(|| panic!("en-XA is in the table")),
        );
        let mut args = FluentArgs::new();
        args.set("count", 3usize);
        assert_eq!(catalog.format("w5-test-count", Some(&args)), "[3 íŧéḿš]");
        args.set("count", 1usize);
        assert_eq!(catalog.format("w5-test-count", Some(&args)), "[1 íŧéḿ]");
    }

    #[test]
    fn rtl_flag_and_fallback_with_an_inline_language() {
        let catalog = Catalog::from_sources("ar", true, &[("ar.ftl", RTL_SOURCE)]);
        assert!(catalog.rtl);
        assert!(catalog.errors.is_empty(), "{:?}", catalog.errors);
        let mut args = FluentArgs::new();
        args.set("name", "Ada");
        assert_eq!(catalog.format("greeting", Some(&args)), "مرحبا Ada");
        assert_eq!(catalog.format("only-in-arabic", None), "نص عربي");
        // Not translated: the English text, then the key for a key nobody has.
        assert_eq!(catalog.format("w5-placeholder", None), "W5");
        assert_eq!(catalog.format("no-such-key", None), "no-such-key");
    }

    #[test]
    fn a_language_without_rtl_is_ltr() {
        let catalog = Catalog::from_sources("fr", false, &[("fr.ftl", "x = oui")]);
        assert!(!catalog.rtl);
        assert_eq!(catalog.format("x", None), "oui");
        assert_eq!(catalog.format("w5-placeholder", None), "W5");
    }

    #[test]
    fn a_broken_message_is_reported_and_the_rest_still_loads() {
        let catalog = Catalog::from_sources("fr", false, &[("fr.ftl", "bad = }\nok = fine\n")]);
        assert!(!catalog.errors.is_empty());
        assert_eq!(catalog.format("ok", None), "fine");
    }

    #[test]
    fn the_process_wide_selection_is_english_and_unchanged_by_no_op_calls() {
        // The one test of the real global path. It never switches away from English, so it
        // is safe next to the other tests.
        assert_eq!(current_language(), "en");
        let before = revision();
        assert!(set_language("en").is_ok());
        assert!(set_language("EN").is_ok());
        assert_eq!(revision(), before);
        let error = set_language("xx-YY");
        assert_eq!(error, Err(LanguageError::Unknown("xx-YY".to_owned())));
        assert_eq!(current_language(), "en");
        assert_eq!(revision(), before);
    }

    #[test]
    fn set_language_switches_and_restores() {
        let _isolation = isolate_for_tests();
        let before = revision();
        assert_eq!(current_language(), "en");
        assert!(set_language("en-XA").is_ok());
        assert_eq!(current_language(), "en-XA");
        assert!(revision() > before);
        assert!(tr("w5-emoji-search").starts_with('['));
        assert_eq!(crate::t!("w5-test-count", count = 3usize), "[3 íŧéḿš]");
        assert!(set_language("en").is_ok());
        assert_eq!(current_language(), "en");
        assert_eq!(tr("w5-emoji-search"), "Search emoji");
        assert_eq!(crate::t!("w5-test-count", count = 3usize), "3 items");
    }

    #[test]
    fn isolation_starts_in_english_and_ends_with_the_guard() {
        let outer = current_language();
        {
            let _isolation = isolate_for_tests();
            assert_eq!(current_language(), "en");
            assert!(set_language("en-XA").is_ok());
            assert_eq!(current_language(), "en-XA");
        }
        assert_eq!(current_language(), outer);
    }

    #[test]
    fn set_language_accepts_any_case_and_keeps_state_on_unknown_tags() {
        let _isolation = isolate_for_tests();
        assert!(set_language("EN-xa").is_ok());
        assert_eq!(current_language(), "en-XA");
        let before = revision();
        let error = set_language("xx-YY");
        assert_eq!(error, Err(LanguageError::Unknown("xx-YY".to_owned())));
        assert_eq!(current_language(), "en-XA");
        assert_eq!(revision(), before);
    }

    #[test]
    fn switching_to_the_current_language_does_not_bump_the_revision() {
        let _isolation = isolate_for_tests();
        let before = revision();
        assert!(set_language("en").is_ok());
        assert_eq!(revision(), before);
    }

    #[test]
    fn direction_follows_the_selected_language() {
        let _isolation = isolate_for_tests();
        assert_eq!(direction(), Direction::Ltr);
        assert!(!is_rtl());
        assert!(set_language("en-XA").is_ok());
        assert_eq!(direction(), Direction::Ltr);
    }

    #[test]
    fn every_language_can_be_selected() {
        let _isolation = isolate_for_tests();
        for language in languages_with_qa() {
            assert!(set_language(language.tag).is_ok(), "{}", language.tag);
            assert_eq!(current_language(), language.tag);
            assert_eq!(is_rtl(), language.rtl);
        }
    }
}
