//! macOS spellcheck: the OS spell checker (`NSSpellChecker`), in the languages it has
//! (`availableLanguages`), and the user's spelling languages (`userPreferredLanguages`, System
//! Settings > Keyboard > Text input) as the default choice. Tags are the checker's own (`en`,
//! `fr`, `en_GB`).
//!
//! Each word is checked with an explicit language. AppKit's shared spell checker is called from
//! the calling thread (the UI thread for checks, a loader thread for the language list); the
//! checking calls are documented as usable off the main thread.
//!
//! Hunspell dictionaries bundled in `Contents/MacOS/dictionaries` or
//! `Contents/Resources/dictionaries` are still read, so a language macOS lacks can be added.
//!
//! This file cannot be compiled on Linux. It was type-checked with clippy for the macOS target
//! on its own (the whole crate needs the macOS SDK for its C dependencies) and has not run on
//! macOS.

use std::path::{Path, PathBuf};

use objc2_app_kit::NSSpellChecker;
use objc2_foundation::{NSArray, NSNotFound, NSRange, NSString};

use super::{SpellError, WordChecker};

/// The directories searched for hunspell dictionaries, in order: next to the executable, then
/// in the bundle's `Resources` folder.
pub fn dictionary_dirs() -> Vec<PathBuf> {
    let Some(dir) = exe_dir() else {
        return Vec::new();
    };
    vec![
        dir.join("dictionaries"),
        dir.join("..").join("Resources").join("dictionaries"),
    ]
}

/// The user's first spelling language, such as `fr`.
pub fn system_locale() -> Option<String> {
    system_languages().into_iter().next()
}

/// The user's spelling languages, in order.
pub fn system_languages() -> Vec<String> {
    to_strings(&NSSpellChecker::sharedSpellChecker().userPreferredLanguages())
}

/// The languages the OS spell checker has.
pub fn native_languages() -> Vec<String> {
    to_strings(&NSSpellChecker::sharedSpellChecker().availableLanguages())
}

/// A checker for `tag`. [`SpellError::NotFound`] when the OS spell checker lacks the language.
pub fn native_checker(tag: &str) -> Result<Box<dyn WordChecker>, SpellError> {
    if native_languages().iter().any(|known| known == tag) {
        Ok(Box::new(NativeChecker {
            language: tag.to_owned(),
        }))
    } else {
        Err(SpellError::NotFound(tag.to_owned()))
    }
}

/// One language of the OS spell checker.
#[derive(Debug)]
struct NativeChecker {
    language: String,
}

impl WordChecker for NativeChecker {
    fn check(&self, word: &str) -> bool {
        let checker = NSSpellChecker::sharedSpellChecker();
        let text = NSString::from_str(word);
        let language = NSString::from_str(&self.language);
        // SAFETY: `word_count` may be null; the strings outlive the call. Tag 0 is the default
        // spell document.
        let misspelled = unsafe {
            checker.checkSpellingOfString_startingAt_language_wrap_inSpellDocumentWithTag_wordCount(
                &text,
                0,
                Some(&language),
                false,
                0,
                std::ptr::null_mut(),
            )
        };
        misspelled.location == NSNotFound as usize || misspelled.length == 0
    }

    fn suggest(&self, word: &str, out: &mut Vec<String>) {
        let checker = NSSpellChecker::sharedSpellChecker();
        let text = NSString::from_str(word);
        let language = NSString::from_str(&self.language);
        let range = NSRange::new(0, text.length());
        if let Some(guesses) = checker.guessesForWordRange_inString_language_inSpellDocumentWithTag(
            range,
            &text,
            Some(&language),
            0,
        ) {
            out.extend(to_strings(&guesses));
        }
    }
}

/// The Rust strings of an `NSArray<NSString>`.
fn to_strings(list: &NSArray<NSString>) -> Vec<String> {
    list.iter().map(|item| item.to_string()).collect()
}

/// The folder that holds the executable.
fn exe_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    exe.parent().map(Path::to_path_buf)
}
