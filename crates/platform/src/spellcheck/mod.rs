//! Spellcheck: the words of the composer that no dictionary knows. On Linux the `spellbook`
//! crate reads the hunspell dictionaries (`<tag>.aff` and `<tag>.dic` files); on Windows and
//! macOS the OS spell checker answers (D39), and hunspell files next to the app still count.
//!
//! This file holds the errors, the [`DictionarySource`] port, the one-language checker
//! ([`WordChecker`]), the word splitter ([`words`]), the loaded languages ([`Speller`]), the
//! language choice ([`default_languages_for`]) and [`SpellService`], the handle the app shares.
//! The per-OS parts are in `linux.rs` (the system dictionary directories and the locale),
//! `windows.rs` (`ISpellChecker` on a worker thread, the user's preferred languages) and
//! `macos.rs` (`NSSpellChecker`, the user's spelling languages). Only the file for the target
//! OS is compiled. `macos.rs` and `windows.rs` cannot be built on Linux.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fmt;
use std::fs;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::PoisonError;
use std::sync::RwLock;
use std::sync::atomic::{AtomicU64, Ordering};

use thiserror::Error;

#[cfg(all(unix, not(target_os = "macos")))]
#[path = "linux.rs"]
mod os;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod os;
#[cfg(target_os = "windows")]
#[path = "windows.rs"]
mod os;

pub use os::{system_languages, system_locale};

/// Errors from the spellcheck dictionaries.
#[derive(Debug, Error)]
pub enum SpellError {
    /// No installed dictionary has this tag.
    #[error("no spellcheck dictionary for {0}")]
    NotFound(String),
    /// A dictionary file could not be read.
    #[error("cannot read spellcheck dictionary {}: {source}", path.display())]
    Io {
        /// Path that failed.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: io::Error,
    },
    /// The dictionary files are not valid hunspell.
    #[error("invalid spellcheck dictionary: {0}")]
    Parse(String),
}

/// One loaded language: says whether a word is correct and suggests replacements. A hunspell
/// dictionary, or a language of the OS spell checker.
pub trait WordChecker: Send + Sync {
    /// Whether `word` is spelled correctly.
    fn check(&self, word: &str) -> bool;

    /// Appends replacements for `word` to `out`, best first.
    fn suggest(&self, word: &str, out: &mut Vec<String>);
}

impl WordChecker for spellbook::Dictionary {
    fn check(&self, word: &str) -> bool {
        spellbook::Dictionary::check(self, word)
    }

    fn suggest(&self, word: &str, out: &mut Vec<String>) {
        spellbook::Dictionary::suggest(self, word, out);
    }
}

/// Where the languages come from. A hunspell dictionary is a pair of files with the same stem
/// (its tag, such as `en_US`); an OS spell checker names its languages its own way (`en-US`,
/// `en`).
pub trait DictionarySource: Send + Sync + 'static {
    /// The tags of the installed languages, sorted and without duplicates.
    fn available(&self) -> Vec<String>;

    /// Reads the affix and word-list text of the hunspell dictionary `tag`. The bytes are
    /// decoded as UTF-8 with lossy replacement: a Latin-1 dictionary keeps its ASCII words, but
    /// its accented words are then not recognised.
    fn read(&self, tag: &str) -> Result<(String, String), SpellError>;

    /// Loads the language `tag`. By default its hunspell files are read and parsed.
    fn load(&self, tag: &str) -> Result<Box<dyn WordChecker>, SpellError> {
        let (aff, dic) = self.read(tag)?;
        let dictionary = spellbook::Dictionary::new(&aff, &dic)
            .map_err(|err| SpellError::Parse(format!("{tag}: {err}")))?;
        Ok(Box::new(dictionary))
    }
}

/// The languages of this system: the hunspell dictionaries found in the directories of the OS
/// (see the per-OS `dictionary_dirs`), and the languages of the OS spell checker (Windows,
/// macOS; none on Linux). A tag with hunspell files uses them.
#[derive(Debug, Clone)]
pub struct SystemDictionaries {
    dirs: Vec<PathBuf>,
    /// Whether the OS spell checker's languages are offered too.
    native: bool,
}

impl SystemDictionaries {
    /// The dictionaries in the directories of this OS, and the OS spell checker.
    pub fn new() -> Self {
        Self {
            dirs: os::dictionary_dirs(),
            native: true,
        }
    }

    /// The hunspell dictionaries in `dirs` only, searched in order. A directory that does not
    /// exist is ignored; when two directories hold the same tag, the first one wins.
    pub fn with_dirs(dirs: Vec<PathBuf>) -> Self {
        Self {
            dirs,
            native: false,
        }
    }

    /// The `(aff, dic)` paths of `tag` in the first directory that holds both files.
    fn locate(&self, tag: &str) -> Option<(PathBuf, PathBuf)> {
        if tag.is_empty() || tag.contains(['/', '\\']) {
            return None;
        }
        self.dirs.iter().find_map(|dir| {
            let aff = dir.join(format!("{tag}.aff"));
            let dic = dir.join(format!("{tag}.dic"));
            (aff.is_file() && dic.is_file()).then_some((aff, dic))
        })
    }
}

impl Default for SystemDictionaries {
    fn default() -> Self {
        Self::new()
    }
}

impl DictionarySource for SystemDictionaries {
    fn available(&self) -> Vec<String> {
        let mut tags = BTreeSet::new();
        for dir in &self.dirs {
            let Ok(entries) = fs::read_dir(dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension() != Some(OsStr::new("dic")) {
                    continue;
                }
                let Some(tag) = path.file_stem().and_then(OsStr::to_str) else {
                    continue;
                };
                if path.with_extension("aff").is_file() {
                    tags.insert(tag.to_owned());
                }
            }
        }
        if self.native {
            tags.extend(os::native_languages());
        }
        tags.into_iter().collect()
    }

    fn read(&self, tag: &str) -> Result<(String, String), SpellError> {
        let (aff, dic) = self
            .locate(tag)
            .ok_or_else(|| SpellError::NotFound(tag.to_owned()))?;
        Ok((read_text(&aff)?, read_text(&dic)?))
    }

    fn load(&self, tag: &str) -> Result<Box<dyn WordChecker>, SpellError> {
        if self.native && self.locate(tag).is_none() {
            return os::native_checker(tag);
        }
        let (aff, dic) = self.read(tag)?;
        let dictionary = spellbook::Dictionary::new(&aff, &dic)
            .map_err(|err| SpellError::Parse(format!("{tag}: {err}")))?;
        Ok(Box::new(dictionary))
    }
}

/// Reads a dictionary file as text, lossy on bad UTF-8.
fn read_text(path: &Path) -> Result<String, SpellError> {
    let bytes = fs::read(path).map_err(|source| SpellError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Dictionaries held in memory. For tests.
#[derive(Debug, Default, Clone)]
pub struct MemoryDictionaries(BTreeMap<String, (String, String)>);

impl MemoryDictionaries {
    /// No dictionary.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds the dictionary `tag` with the affix text `aff` and the word-list text `dic`.
    pub fn with(mut self, tag: &str, aff: &str, dic: &str) -> Self {
        self.0
            .insert(tag.to_owned(), (aff.to_owned(), dic.to_owned()));
        self
    }
}

impl DictionarySource for MemoryDictionaries {
    fn available(&self) -> Vec<String> {
        self.0.keys().cloned().collect()
    }

    fn read(&self, tag: &str) -> Result<(String, String), SpellError> {
        self.0
            .get(tag)
            .cloned()
            .ok_or_else(|| SpellError::NotFound(tag.to_owned()))
    }
}

/// Byte ranges of the words of `text` to check. The text is split on whitespace, then:
/// - a chunk with a digit, `://`, a leading `@`, `#`, `!` or `+`, or a `:` that is not its
///   last character (a Matrix ID, a URL, an emoji shortcode such as `:smile:`) is skipped;
/// - a word is a run of letters, with an apostrophe (`'` or `’`) allowed between two letters;
/// - one-letter words and all-uppercase words (acronyms) are skipped.
pub fn words(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut chunk_start = None;
    for (index, c) in text.char_indices() {
        match (c.is_whitespace(), chunk_start) {
            (true, Some(start)) => {
                push_chunk_words(text, start..index, &mut out);
                chunk_start = None;
            }
            (false, None) => chunk_start = Some(index),
            _ => {}
        }
    }
    if let Some(start) = chunk_start {
        push_chunk_words(text, start..text.len(), &mut out);
    }
    out
}

/// Appends the words of one whitespace-free `chunk` of `text` to `out`.
fn push_chunk_words(text: &str, chunk: Range<usize>, out: &mut Vec<Range<usize>>) {
    let body = &text[chunk.clone()];
    if is_skipped_chunk(body) {
        return;
    }
    let chars: Vec<(usize, char)> = body.char_indices().collect();
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].1.is_alphabetic() {
            i += 1;
            continue;
        }
        let mut end = i + 1;
        while end < chars.len() {
            let c = chars[end].1;
            let joins = is_apostrophe(c)
                && chars
                    .get(end + 1)
                    .is_some_and(|(_, next)| next.is_alphabetic());
            if c.is_alphabetic() || joins {
                end += 1;
            } else {
                break;
            }
        }
        let start_byte = chars[i].0;
        let end_byte = chars.get(end).map_or(body.len(), |(byte, _)| *byte);
        let word = &body[start_byte..end_byte];
        // One-letter words and acronyms (no lowercase letter) are not checked.
        if word.chars().count() > 1 && word.chars().any(char::is_lowercase) {
            let base = chunk.start;
            out.push(base + start_byte..base + end_byte);
        }
        i = end;
    }
}

/// True for a whole whitespace-free chunk that is not prose: a number, a URL, a Matrix ID,
/// an emoji shortcode or a command.
fn is_skipped_chunk(chunk: &str) -> bool {
    let colon_inside = chunk.strip_suffix(':').unwrap_or(chunk).contains(':');
    chunk.chars().any(char::is_numeric)
        || chunk.contains("://")
        || chunk.starts_with(['@', '#', '!', '+'])
        || colon_inside
}

fn is_apostrophe(c: char) -> bool {
    c == '\'' || c == '\u{2019}'
}

/// The loaded languages, checked in order. A word is correct when any of them knows it.
pub struct Speller {
    dictionaries: Vec<(String, Box<dyn WordChecker>)>,
}

impl Speller {
    /// No dictionary: every check passes and nothing is marked.
    pub fn empty() -> Self {
        Self {
            dictionaries: Vec::new(),
        }
    }

    /// Loads the dictionaries `languages`, in order. A dictionary that fails to load is left
    /// out and returned with its error.
    pub fn load(
        source: &dyn DictionarySource,
        languages: &[String],
    ) -> (Self, Vec<(String, SpellError)>) {
        let mut dictionaries = Vec::new();
        let mut errors = Vec::new();
        for tag in languages {
            match source.load(tag) {
                Ok(dictionary) => dictionaries.push((tag.clone(), dictionary)),
                Err(err) => errors.push((tag.clone(), err)),
            }
        }
        (Self { dictionaries }, errors)
    }

    /// The tags of the loaded dictionaries, in order.
    pub fn languages(&self) -> Vec<String> {
        self.dictionaries
            .iter()
            .map(|(tag, _)| tag.clone())
            .collect()
    }

    /// The byte ranges of `text` that no loaded dictionary accepts (see [`words`]). Empty when
    /// no dictionary is loaded.
    pub fn check(&self, text: &str) -> Vec<Range<usize>> {
        if self.dictionaries.is_empty() {
            return Vec::new();
        }
        words(text)
            .into_iter()
            .filter(|range| {
                let word = &text[range.clone()];
                !self
                    .dictionaries
                    .iter()
                    .any(|(_, dictionary)| dictionary.check(word))
            })
            .collect()
    }

    /// Up to `limit` replacements for `word`, from each dictionary in order, without repeats.
    pub fn suggest(&self, word: &str, limit: usize) -> Vec<String> {
        let mut out = Vec::new();
        for (_, dictionary) in &self.dictionaries {
            let mut found = Vec::new();
            dictionary.suggest(word, &mut found);
            for candidate in found {
                if out.len() == limit {
                    return out;
                }
                if !out.contains(&candidate) {
                    out.push(candidate);
                }
            }
        }
        out
    }
}

impl fmt::Debug for Speller {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Speller")
            .field("languages", &self.languages())
            .finish()
    }
}

/// The language part of a tag or locale: `fr` for `fr_FR`, `fr-CA`.
fn language_part(tag: &str) -> &str {
    tag.split(['_', '-']).next().unwrap_or(tag)
}

/// Whether two tags name the same language and region, `-` and `_` alike (`en-US`, `en_US`).
fn same_tag(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.chars()
            .zip(b.chars())
            .all(|(x, y)| x == y || (matches!(x, '-' | '_') && matches!(y, '-' | '_')))
}

/// The tag among `available` for one `locale`: the same tag, else the first one with the same
/// language (`fr` matches `fr_FR`).
fn pick<'a>(available: &'a [String], locale: &str) -> Option<&'a String> {
    available
        .iter()
        .find(|tag| same_tag(tag, locale))
        .or_else(|| {
            available
                .iter()
                .find(|tag| language_part(tag) == language_part(locale))
        })
}

/// The dictionary tags to use for `locale` among `available`: the exact tag when it is
/// installed, else the first one with the same language (`fr` matches `fr_FR`), else `en_US`
/// when installed, else none.
pub fn default_languages(available: &[String], locale: Option<&str>) -> Vec<String> {
    let locales: Vec<String> = locale.map(str::to_owned).into_iter().collect();
    default_languages_for(available, &locales)
}

/// The dictionary tags to use for the user's `locales` (in order of preference) among
/// `available`: one tag per locale (see [`default_languages`]), without repeats. When no locale
/// matches, the fallback of [`fallback_language`] is used (logged at info); none when nothing is
/// installed.
pub fn default_languages_for(available: &[String], locales: &[String]) -> Vec<String> {
    let mut picked: Vec<String> = Vec::new();
    for locale in locales {
        if let Some(tag) = pick(available, locale)
            && !picked.contains(tag)
        {
            picked.push(tag.clone());
        }
    }
    if picked.is_empty() {
        match fallback_language(available) {
            Some(tag) => {
                tracing::info!(%tag, "no spellcheck dictionary for the system languages: using this one");
                picked.push(tag.clone());
            }
            None => tracing::info!("no spellcheck dictionary is installed"),
        }
    }
    picked
}

/// The dictionary to use when no system language has one: `en_US`, else the first `en_*`, else
/// the first installed (`available` is sorted). `None` when nothing is installed.
fn fallback_language(available: &[String]) -> Option<&String> {
    available
        .iter()
        .find(|tag| same_tag(tag, "en_US"))
        .or_else(|| available.iter().find(|tag| language_part(tag) == "en"))
        .or_else(|| available.first())
}

/// The handle the app uses: check the composer, suggest replacements, change the languages.
/// Cheap to clone (the state is shared).
#[derive(Clone)]
pub struct SpellService {
    source: Arc<dyn DictionarySource>,
    speller: Arc<RwLock<Speller>>,
    /// Counts the configure calls. A load that started before the latest one is not stored.
    generation: Arc<AtomicU64>,
}

impl SpellService {
    /// A service with no dictionary loaded, reading from `source`.
    pub fn new(source: Arc<dyn DictionarySource>) -> Self {
        Self {
            source,
            speller: Arc::new(RwLock::new(Speller::empty())),
            generation: Arc::new(AtomicU64::new(0)),
        }
    }

    /// The tags the source has installed.
    pub fn available(&self) -> Vec<String> {
        self.source.available()
    }

    /// The tags of the dictionaries loaded now.
    pub fn active(&self) -> Vec<String> {
        self.speller
            .read()
            .map(|speller| speller.languages())
            .unwrap_or_default()
    }

    /// The byte ranges of `text` to underline (see [`Speller::check`]). Empty when the lock is
    /// poisoned.
    pub fn check(&self, text: &str) -> Vec<Range<usize>> {
        self.speller
            .read()
            .map(|speller| speller.check(text))
            .unwrap_or_default()
    }

    /// Replacements for `word` (see [`Speller::suggest`]). Empty when the lock is poisoned.
    pub fn suggest(&self, word: &str, limit: usize) -> Vec<String> {
        self.speller
            .read()
            .map(|speller| speller.suggest(word, limit))
            .unwrap_or_default()
    }

    /// Applies the spellcheck settings. Disabled: the dictionaries are dropped at once. Enabled:
    /// the dictionaries `languages` load on a thread of their own (or the system languages' when
    /// `None`, chosen on that thread too: listing the OS languages may take a while), then
    /// `on_ready` runs. A load that a newer call has overtaken is not stored.
    pub fn configure(
        &self,
        enabled: bool,
        languages: Option<Vec<String>>,
        on_ready: impl FnOnce() + Send + 'static,
    ) {
        let Some((generation, languages)) = self.begin(enabled, languages) else {
            on_ready();
            return;
        };
        let service = self.clone();
        std::thread::spawn(move || {
            service.finish(generation, languages);
            on_ready();
        });
    }

    /// [`SpellService::configure`] on the calling thread, returning once the dictionaries are
    /// stored. For tests.
    pub fn configure_blocking(&self, enabled: bool, languages: Option<Vec<String>>) {
        if let Some((generation, languages)) = self.begin(enabled, languages) {
            self.finish(generation, languages);
        }
    }

    /// Starts a configure: takes a generation number. Returns the languages still to load
    /// (`None`: the system's), or `None` when the dictionaries were dropped (disabled).
    fn begin(
        &self,
        enabled: bool,
        languages: Option<Vec<String>>,
    ) -> Option<(u64, Option<Vec<String>>)> {
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        if !enabled {
            self.store_if_current(generation, Speller::empty());
            return None;
        }
        Some((generation, languages))
    }

    /// Loads `languages` (the system languages' when `None`) and stores them if `generation` is
    /// still the latest.
    fn finish(&self, generation: u64, languages: Option<Vec<String>>) {
        let languages = languages.unwrap_or_else(|| {
            default_languages_for(&self.source.available(), &system_languages())
        });
        let (speller, errors) = Speller::load(self.source.as_ref(), &languages);
        for (tag, err) in &errors {
            tracing::warn!(%tag, error = %err, "spellcheck dictionary not loaded");
        }
        self.store_if_current(generation, speller);
    }

    /// Replaces the loaded dictionaries when no newer configure started. The check and the
    /// write happen under the lock, so an older load cannot overwrite a newer one.
    fn store_if_current(&self, generation: u64, speller: Speller) {
        let mut current = self.speller.write().unwrap_or_else(PoisonError::into_inner);
        if self.generation.load(Ordering::SeqCst) == generation {
            *current = speller;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tiny dictionary: `hello`, `world` and `it's`.
    const AFF: &str = "SET UTF-8\n";
    const DIC: &str = "3\nhello\nworld\nit's\n";

    fn sample() -> MemoryDictionaries {
        MemoryDictionaries::new().with("en_US", AFF, DIC)
    }

    fn load_sample(tags: &[&str]) -> Speller {
        let languages: Vec<String> = tags.iter().map(|tag| (*tag).to_owned()).collect();
        Speller::load(&sample(), &languages).0
    }

    fn word_list(text: &str) -> Vec<&str> {
        words(text).into_iter().map(|range| &text[range]).collect()
    }

    fn misspelled(speller: &Speller, text: &str) -> Vec<String> {
        speller
            .check(text)
            .into_iter()
            .map(|range| text[range].to_owned())
            .collect()
    }

    #[test]
    fn words_skips_urls_mentions_digits_acronyms() {
        let text = "Hello @alice:example.org https://a.b/c 42px NASA :smile: #room x ok";
        assert_eq!(word_list(text), ["Hello", "ok"]);
    }

    #[test]
    fn words_keeps_inner_apostrophes() {
        let text = "it's don’t 'quoted' rock'n it''s";
        assert_eq!(word_list(text), ["it's", "don’t", "quoted", "rock'n", "it"]);
    }

    #[test]
    fn check_marks_unknown_words() {
        let speller = load_sample(&["en_US"]);
        assert_eq!(
            misspelled(&speller, "hello wrld, it's Wolrd"),
            ["wrld", "Wolrd"]
        );
    }

    #[test]
    fn check_is_empty_without_dictionary() {
        assert!(Speller::empty().check("wrld zzz").is_empty());
    }

    #[test]
    fn check_accepts_a_word_known_by_any_language() {
        let source = sample().with("fr_FR", AFF, "1\nbonjour\n");
        let languages = ["en_US".to_owned(), "fr_FR".to_owned()];
        let (speller, errors) = Speller::load(&source, &languages);
        assert!(errors.is_empty());
        assert_eq!(misspelled(&speller, "bonjour hello zzz"), ["zzz"]);
    }

    #[test]
    fn load_skips_missing_languages() {
        let languages = ["en_US".to_owned(), "de_DE".to_owned()];
        let (speller, errors) = Speller::load(&sample(), &languages);
        assert_eq!(speller.languages(), ["en_US"]);
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].0, "de_DE");
        assert!(matches!(errors[0].1, SpellError::NotFound(_)));
    }

    #[test]
    fn default_languages_for_follows_each_system_language() {
        let available: Vec<String> = ["de-DE", "en-GB", "en-US", "fr-FR"]
            .map(str::to_owned)
            .to_vec();
        let locales = |tags: &[&str]| tags.iter().map(|tag| (*tag).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            default_languages_for(&available, &locales(&["fr-FR", "en-GB"])),
            ["fr-FR", "en-GB"]
        );
        // `_` and `-` name the same tag; a repeat is dropped.
        assert_eq!(
            default_languages_for(&available, &locales(&["fr_FR", "fr-CA", "de"])),
            ["fr-FR", "de-DE"]
        );
        // Nothing matches: en-US stands for en_US.
        assert_eq!(
            default_languages_for(&available, &locales(&["it-IT"])),
            ["en-US"]
        );
        assert!(default_languages_for(&[], &locales(&["fr"])).is_empty());
    }

    #[test]
    fn default_languages_prefers_locale_then_language_then_en_us() {
        let available: Vec<String> = ["de_DE", "en_GB", "en_US", "fr_FR"]
            .iter()
            .map(|tag| (*tag).to_owned())
            .collect();
        assert_eq!(default_languages(&available, Some("fr_FR")), ["fr_FR"]);
        assert_eq!(default_languages(&available, Some("fr_CA")), ["fr_FR"]);
        assert_eq!(default_languages(&available, Some("en_AU")), ["en_GB"]);
        assert_eq!(default_languages(&available, Some("it_IT")), ["en_US"]);
        assert_eq!(default_languages(&available, None), ["en_US"]);
        assert_eq!(default_languages(&available, Some("de")), ["de_DE"]);
        // No en_US and no system language installed: the first installed dictionary.
        let without_en = vec!["de_DE".to_owned()];
        assert_eq!(default_languages(&without_en, None), ["de_DE"]);
    }

    #[test]
    fn default_languages_falls_back_to_any_installed_dictionary()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        for tag in ["ru_RU", "de_DE", "it_IT"] {
            fs::write(dir.path().join(format!("{tag}.dic")), DIC)?;
            fs::write(dir.path().join(format!("{tag}.aff")), AFF)?;
        }
        let source = SystemDictionaries::with_dirs(vec![dir.path().to_path_buf()]);
        let available = source.available();
        // Nothing for fr_FR and no en_*: the first installed tag, in sorted order.
        assert_eq!(
            default_languages_for(&available, &["fr_FR".to_owned()]),
            ["de_DE"]
        );
        // Same language first, then en_* over other languages.
        assert_eq!(
            default_languages_for(&available, &["it-CH".to_owned()]),
            ["it_IT"]
        );
        fs::write(dir.path().join("en_GB.dic"), DIC)?;
        fs::write(dir.path().join("en_GB.aff"), AFF)?;
        let available = source.available();
        assert_eq!(
            default_languages_for(&available, &["fr_FR".to_owned()]),
            ["en_GB"]
        );
        // en_US, once installed, wins over the other en_*.
        fs::write(dir.path().join("en_US.dic"), DIC)?;
        fs::write(dir.path().join("en_US.aff"), AFF)?;
        let available = source.available();
        assert_eq!(
            default_languages_for(&available, &["fr_FR".to_owned()]),
            ["en_US"]
        );
        // Nothing installed at all: no language, and no error.
        let empty = tempfile::tempdir()?;
        let none = SystemDictionaries::with_dirs(vec![empty.path().to_path_buf()]);
        assert!(default_languages_for(&none.available(), &["fr_FR".to_owned()]).is_empty());
        Ok(())
    }

    #[test]
    fn system_dictionaries_lists_pairs_only() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join("a.dic"), DIC)?;
        fs::write(dir.path().join("a.aff"), AFF)?;
        fs::write(dir.path().join("b.dic"), DIC)?;
        let missing = dir.path().join("does-not-exist");
        let source = SystemDictionaries::with_dirs(vec![missing, dir.path().to_path_buf()]);
        assert_eq!(source.available(), ["a"]);
        let (aff, dic) = source.read("a")?;
        assert_eq!((aff.as_str(), dic.as_str()), (AFF, DIC));
        assert!(matches!(source.read("b"), Err(SpellError::NotFound(_))));
        Ok(())
    }

    #[test]
    fn service_disabled_checks_nothing() {
        let service = SpellService::new(Arc::new(sample()));
        service.configure_blocking(true, Some(vec!["en_US".to_owned()]));
        assert!(!service.check("wrld").is_empty());
        assert_eq!(service.active(), ["en_US"]);
        service.configure_blocking(false, None);
        assert!(service.check("wrld").is_empty());
        assert!(service.active().is_empty());
    }

    #[test]
    fn service_newer_configure_wins() {
        let service = SpellService::new(Arc::new(sample()));
        // A load that starts first and finishes after a newer configure must not be stored.
        let stale = service.begin(true, Some(vec!["en_US".to_owned()]));
        service.configure_blocking(false, None);
        if let Some((generation, languages)) = stale {
            service.finish(generation, languages);
        }
        assert!(service.active().is_empty());

        service.configure_blocking(true, Some(vec!["en_US".to_owned()]));
        assert_eq!(service.active(), ["en_US"]);
    }
}
