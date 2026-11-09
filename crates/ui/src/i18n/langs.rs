//! The table of languages the app ships. [`languages`](super::languages) and
//! [`languages_with_qa`](super::languages_with_qa) read it.
//!
//! Format (5.11b, `tools/import_element_i18n.py`, will generate this file from element-web's
//! strings; until then it is written by hand, keep to this shape so the generator can replace
//! it whole):
//!
//! - one [`Language`] per folder `i18n/<tag>/`, `tag` is the BCP-47 folder name (`fr`, `pt-BR`);
//! - `sources` lists one `(file name, include_str!(...))` per workstream file of that folder
//!   (`w5.ftl`, `w6.ftl`, `w8.ftl`, `w10.ftl`, `w11.ftl`); a file that is not listed is not loaded;
//! - [`LANGUAGES`] is the user-facing list: English first, the others sorted by tag;
//! - [`QA_LANGUAGES`] holds the pseudo-locales (`qa: true`): listed only by
//!   `languages_with_qa()`, so QA can pick them, not the user.
//!
//! Adding a language: one entry in [`LANGUAGES`] plus the files `i18n/<tag>/<ws>.ftl`.

/// A language of the app.
pub struct Language {
    /// BCP-47 tag, also the folder name under `i18n/`.
    pub tag: &'static str,
    /// The language's own name (its endonym), shown in the language picker.
    pub name: &'static str,
    /// Written right to left. A flag only: layout mirroring is done by the screens.
    pub rtl: bool,
    /// A pseudo-locale for QA, not offered to the user.
    pub qa: bool,
    /// The Fluent sources, as (file name, contents), compiled into the binary.
    pub sources: &'static [(&'static str, &'static str)],
}

/// The English sources. The pseudo-locale is a transform of these, not a copy of files.
const ENGLISH: &[(&str, &str)] = &[
    ("w5.ftl", include_str!("../../../../i18n/en/w5.ftl")),
    ("w6.ftl", include_str!("../../../../i18n/en/w6.ftl")),
    ("w8.ftl", include_str!("../../../../i18n/en/w8.ftl")),
    ("w10.ftl", include_str!("../../../../i18n/en/w10.ftl")),
    ("w11.ftl", include_str!("../../../../i18n/en/w11.ftl")),
];

/// The tag used when nothing else is known. Always the first entry of [`LANGUAGES`].
pub const DEFAULT_TAG: &str = "en";

/// The languages offered to the user, English first.
pub static LANGUAGES: &[Language] = &[Language {
    tag: "en",
    name: "English",
    rtl: false,
    qa: false,
    sources: ENGLISH,
}];

/// The pseudo-locales, for QA only.
pub static QA_LANGUAGES: &[Language] = &[Language {
    tag: "en-XA",
    name: "English (pseudo-locale)",
    rtl: false,
    qa: true,
    sources: ENGLISH,
}];

/// The language with this tag (case-insensitive), user-facing or pseudo-locale.
pub fn find(tag: &str) -> Option<&'static Language> {
    LANGUAGES
        .iter()
        .chain(QA_LANGUAGES)
        .find(|language| language.tag.eq_ignore_ascii_case(tag))
}

/// Used only if the table lost its English entry, which the tests rule out.
const FALLBACK_ENGLISH: Language = Language {
    tag: DEFAULT_TAG,
    name: "English",
    rtl: false,
    qa: false,
    sources: ENGLISH,
};

/// The English language, the fallback of every other one.
pub fn english() -> &'static Language {
    LANGUAGES.first().unwrap_or(&FALLBACK_ENGLISH)
}
