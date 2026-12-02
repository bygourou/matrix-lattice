//! Windows spellcheck: the OS spell checker (`ISpellCheckerFactory` / `ISpellChecker`, Windows 8
//! and later), in the languages the user has installed, and the user's preferred languages
//! (`GetUserPreferredUILanguages`) as the default choice. Tags are BCP 47 (`fr-FR`).
//!
//! The COM objects are not shared between threads: one worker thread (started on first use,
//! living as long as the process) owns the factory and the checkers, in the multithreaded
//! apartment. [`NativeChecker`] sends it each word and waits for the answer, an in-process call
//! that takes microseconds, so the UI thread can check a composer text directly as on Linux.
//!
//! Hunspell dictionaries in a `dictionaries` folder next to the executable are still read, so a
//! language Windows lacks can be added by hand.
//!
//! This file cannot be compiled on Linux. It was type-checked with clippy for the Windows target
//! on its own (the whole crate needs the Windows SDK for its C dependencies) and has not run on
//! Windows.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, Sender, SyncSender, channel, sync_channel};

use windows::Win32::Foundation::S_OK;
use windows::Win32::Globalization::{
    CORRECTIVE_ACTION_NONE, GetUserPreferredUILanguages, ISpellChecker, ISpellCheckerFactory,
    ISpellingError, MUI_LANGUAGE_NAME, SpellCheckerFactory,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    IEnumString,
};
use windows::core::{HSTRING, IUnknown, PWSTR};

use super::{SpellError, WordChecker};

/// The directories searched for hunspell dictionaries: the `dictionaries` folder next to the
/// executable.
pub fn dictionary_dirs() -> Vec<PathBuf> {
    let Some(dir) = exe_dir() else {
        return Vec::new();
    };
    vec![dir.join("dictionaries")]
}

/// The user's first preferred language, such as `fr-FR`.
pub fn system_locale() -> Option<String> {
    system_languages().into_iter().next()
}

/// The user's preferred languages, in order (Settings > Time & language > Language).
pub fn system_languages() -> Vec<String> {
    let mut count = 0u32;
    let mut len = 0u32;
    // SAFETY: first call with no buffer asks for the needed length (in UTF-16 units).
    if unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, None, &mut len) }
        .is_err()
        || len == 0
    {
        return Vec::new();
    }
    let mut buffer = vec![0u16; len as usize];
    // SAFETY: `buffer` holds `len` units, the length the first call asked for.
    if unsafe {
        GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &mut count,
            Some(PWSTR(buffer.as_mut_ptr())),
            &mut len,
        )
    }
    .is_err()
    {
        return Vec::new();
    }
    // A list of NUL-terminated names, ending with an empty one.
    buffer
        .split(|unit| *unit == 0)
        .filter(|name| !name.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

/// The languages the OS spell checker supports.
pub fn native_languages() -> Vec<String> {
    let (reply, answer) = sync_channel(1);
    if !send(Request::Languages(reply)) {
        return Vec::new();
    }
    answer.recv().unwrap_or_default()
}

/// A checker for `tag` from the OS spell checker. [`SpellError::NotFound`] when the OS does not
/// support the language.
pub fn native_checker(tag: &str) -> Result<Box<dyn WordChecker>, SpellError> {
    let (reply, answer) = sync_channel(1);
    if !send(Request::Create(tag.to_owned(), reply)) {
        return Err(SpellError::NotFound(tag.to_owned()));
    }
    match answer.recv() {
        Ok(true) => Ok(Box::new(NativeChecker {
            tag: tag.to_owned(),
        })),
        _ => Err(SpellError::NotFound(tag.to_owned())),
    }
}

/// One language of the OS spell checker, checked on the worker thread.
#[derive(Debug)]
struct NativeChecker {
    tag: String,
}

impl WordChecker for NativeChecker {
    fn check(&self, word: &str) -> bool {
        let (reply, answer) = sync_channel(1);
        if !send(Request::Check(self.tag.clone(), word.to_owned(), reply)) {
            return true;
        }
        // No answer (the worker has gone) marks nothing.
        answer.recv().unwrap_or(true)
    }

    fn suggest(&self, word: &str, out: &mut Vec<String>) {
        let (reply, answer) = sync_channel(1);
        if send(Request::Suggest(self.tag.clone(), word.to_owned(), reply))
            && let Ok(found) = answer.recv()
        {
            out.extend(found);
        }
    }
}

/// A call for the worker thread, with the channel for its answer.
enum Request {
    Languages(SyncSender<Vec<String>>),
    /// Makes the checker of a tag; answers whether the OS supports it.
    Create(String, SyncSender<bool>),
    /// Answers whether the word is correct.
    Check(String, String, SyncSender<bool>),
    Suggest(String, String, SyncSender<Vec<String>>),
}

/// Sends `request` to the worker, starting it on first use. `false` when there is no worker.
fn send(request: Request) -> bool {
    static WORKER: OnceLock<Option<Sender<Request>>> = OnceLock::new();
    let worker = WORKER.get_or_init(|| {
        let (sender, receiver) = channel();
        std::thread::Builder::new()
            .name("spellcheck".to_owned())
            .spawn(move || run_worker(receiver))
            .map_err(|err| tracing::warn!(%err, "no spellcheck thread"))
            .ok()
            .map(|_| sender)
    });
    worker
        .as_ref()
        .is_some_and(|sender| sender.send(request).is_ok())
}

/// The worker loop: owns the factory and one checker per tag.
fn run_worker(requests: Receiver<Request>) {
    // SAFETY: initialises COM on this new thread, which owns it for its whole life.
    let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    if hr.is_err() {
        tracing::warn!(?hr, "spellcheck: CoInitializeEx failed");
    }
    // SAFETY: SpellCheckerFactory is the class id of ISpellCheckerFactory; COM is set up above.
    let factory: Option<ISpellCheckerFactory> = unsafe {
        CoCreateInstance(
            &SpellCheckerFactory,
            None::<&IUnknown>,
            CLSCTX_INPROC_SERVER,
        )
    }
    .map_err(|err| tracing::warn!(%err, "no Windows spell checker"))
    .ok();
    let mut checkers: HashMap<String, ISpellChecker> = HashMap::new();
    for request in requests {
        match request {
            Request::Languages(reply) => {
                let _ = reply.send(factory.as_ref().map(languages).unwrap_or_default());
            }
            Request::Create(tag, reply) => {
                let made = match (&factory, checkers.contains_key(&tag)) {
                    (_, true) => true,
                    (Some(factory), false) => match create(factory, &tag) {
                        Some(checker) => {
                            checkers.insert(tag, checker);
                            true
                        }
                        None => false,
                    },
                    (None, false) => false,
                };
                let _ = reply.send(made);
            }
            Request::Check(tag, word, reply) => {
                let correct = checkers
                    .get(&tag)
                    .is_none_or(|checker| is_correct(checker, &word));
                let _ = reply.send(correct);
            }
            Request::Suggest(tag, word, reply) => {
                let found = checkers
                    .get(&tag)
                    .map(|checker| suggestions(checker, &word))
                    .unwrap_or_default();
                let _ = reply.send(found);
            }
        }
    }
}

/// The checker of `tag`, when the OS supports the language.
fn create(factory: &ISpellCheckerFactory, tag: &str) -> Option<ISpellChecker> {
    let tag = HSTRING::from(tag);
    // SAFETY: `factory` is a live factory of this thread; the tag outlives both calls.
    unsafe {
        if !factory.IsSupported(&tag).ok()?.as_bool() {
            return None;
        }
        factory.CreateSpellChecker(&tag).ok()
    }
}

/// The supported language tags.
fn languages(factory: &ISpellCheckerFactory) -> Vec<String> {
    // SAFETY: `factory` is a live factory of this thread.
    match unsafe { factory.SupportedLanguages() } {
        Ok(list) => strings(&list),
        Err(_) => Vec::new(),
    }
}

/// Whether the OS knows `word`. A failed call counts as correct, so nothing is marked.
fn is_correct(checker: &ISpellChecker, word: &str) -> bool {
    let text = HSTRING::from(word);
    // SAFETY: `checker` is a live checker of this thread; `text` outlives the call.
    let Ok(errors) = (unsafe { checker.Check(&text) }) else {
        return true;
    };
    let mut error: Option<ISpellingError> = None;
    // SAFETY: `Next` writes one error, or nothing with S_FALSE when there is none.
    if unsafe { errors.Next(&mut error) } != S_OK {
        return true;
    }
    let Some(error) = error else {
        return true;
    };
    // SAFETY: plain property read on the error the enumerator gave.
    match unsafe { error.CorrectiveAction() } {
        Ok(action) => action == CORRECTIVE_ACTION_NONE,
        Err(_) => true,
    }
}

/// The OS replacements for `word`.
fn suggestions(checker: &ISpellChecker, word: &str) -> Vec<String> {
    let text = HSTRING::from(word);
    // SAFETY: `checker` is a live checker of this thread; `text` outlives the call.
    match unsafe { checker.Suggest(&text) } {
        Ok(list) => strings(&list),
        Err(_) => Vec::new(),
    }
}

/// Drains a COM string enumerator, freeing each string.
fn strings(list: &IEnumString) -> Vec<String> {
    let mut out = Vec::new();
    loop {
        let mut item = [PWSTR::null()];
        let mut fetched = 0u32;
        // SAFETY: asks for one string into `item`; `fetched` says whether one came.
        let hr = unsafe { list.Next(&mut item, Some(&raw mut fetched)) };
        if hr != S_OK || fetched == 0 || item[0].is_null() {
            break;
        }
        // SAFETY: the enumerator gave a NUL-terminated string allocated with CoTaskMemAlloc;
        // it is read once, then freed once.
        unsafe {
            if let Ok(text) = item[0].to_string() {
                out.push(text);
            }
            CoTaskMemFree(Some(item[0].0 as *const _));
        }
    }
    out
}

/// The folder that holds the executable.
fn exe_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    exe.parent().map(Path::to_path_buf)
}
