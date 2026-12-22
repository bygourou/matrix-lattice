//! Choosing the language at start-up. Pure functions, so the rules are tested without the
//! machine's environment: the caller passes what the system asks for.
//!
//! The platform hook: [`negotiate`] is what a platform feeds with its own preferences. On
//! Unix [`system_languages`] reads the environment; on Windows and macOS the platform crate
//! (W7) will read the user's language list and pass it to [`negotiate`] the same way.

use unic_langid::LanguageIdentifier;

use super::langs::DEFAULT_TAG;

/// The first available language among `requested` (in order of preference), else English.
///
/// For each requested tag, in order, the first hit wins:
/// 1. the same tag (`pt-BR` is `pt-BR`, case-insensitively);
/// 2. the same language and script without its region (`fr-CA` gives `fr`);
/// 3. for a language-only tag, a regional variant of it (`pt` gives `pt-BR`).
///
/// Invalid tags are skipped. The result is the tag as written in `available`.
///
/// Limits: tags are compared field by field (language, script, region), with no CLDR alias
/// table. `zh-TW` does not match `zh-Hant` (a script, not a region), and `no` does not match
/// `nb`. A tag that matches only through an alias must be listed in the table under the tag
/// the system uses.
pub fn negotiate(requested: &[String], available: &[&str]) -> String {
    let available: Vec<(&str, LanguageIdentifier)> = available
        .iter()
        .filter_map(|tag| tag.parse().ok().map(|parsed| (*tag, parsed)))
        .collect();
    for raw in requested {
        let Ok(wanted) = raw.parse::<LanguageIdentifier>() else {
            continue;
        };
        if let Some(tag) = best_match(&wanted, &available) {
            return tag.to_owned();
        }
    }
    DEFAULT_TAG.to_owned()
}

/// The available tag matching one requested tag, by the three steps of [`negotiate`].
fn best_match<'a>(
    wanted: &LanguageIdentifier,
    available: &[(&'a str, LanguageIdentifier)],
) -> Option<&'a str> {
    if let Some((tag, _)) = available.iter().find(|(_, parsed)| parsed == wanted) {
        return Some(*tag);
    }
    if wanted.region.is_some() {
        let without_region = available.iter().find(|(_, parsed)| {
            parsed.language == wanted.language
                && parsed.script == wanted.script
                && parsed.region.is_none()
        });
        if let Some((tag, _)) = without_region {
            return Some(*tag);
        }
    } else {
        let regional = available.iter().find(|(_, parsed)| {
            parsed.language == wanted.language
                && (wanted.script.is_none() || parsed.script == wanted.script)
                && parsed.region.is_some()
        });
        if let Some((tag, _)) = regional {
            return Some(*tag);
        }
    }
    None
}

/// The languages the system asks for, most preferred first, from environment variables read
/// by `read` (a closure, so tests inject their own). On Unix, as GNU gettext does: the
/// effective locale is the first set (non-empty) variable of `LC_ALL`, `LC_MESSAGES`, `LANG`.
/// When it is `C`, `POSIX` or unset, there are no languages and `LANGUAGE` is ignored.
/// Otherwise `LANGUAGE` (colon-separated) comes first, then the effective locale. Each value
/// is normalised: `en_US.UTF-8@x` gives `en-US`.
pub fn system_languages_from(read: impl Fn(&str) -> Option<String>) -> Vec<String> {
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|name| read(name).filter(|value| !value.trim().is_empty()));
    let Some(primary) = locale.as_deref().and_then(normalise_posix) else {
        return Vec::new();
    };
    let mut languages = Vec::new();
    if let Some(list) = read("LANGUAGE") {
        languages.extend(list.split(':').filter_map(normalise_posix));
    }
    languages.push(primary);
    languages
}

/// [`system_languages_from`] with the process environment.
pub fn system_languages() -> Vec<String> {
    system_languages_from(|name| std::env::var(name).ok())
}

/// A POSIX locale value as a BCP-47 tag: the codeset (`.UTF-8`) and the modifier (`@euro`)
/// are dropped, `_` becomes `-`. `None` for the C locale and for an empty value.
fn normalise_posix(raw: &str) -> Option<String> {
    let base = raw.trim().split(['.', '@']).next()?.trim();
    if base.is_empty() || base.eq_ignore_ascii_case("C") || base.eq_ignore_ascii_case("POSIX") {
        return None;
    }
    Some(base.replace('_', "-"))
}

/// The language to start in: `saved` (the user's choice, when it is one of `available`),
/// else the negotiated `requested` list, else English.
pub fn choose_initial(saved: Option<&str>, requested: &[String], available: &[&str]) -> String {
    let saved_tag = saved.and_then(|saved| {
        available
            .iter()
            .find(|tag| tag.eq_ignore_ascii_case(saved.trim()))
    });
    match saved_tag {
        Some(tag) => (*tag).to_owned(),
        None => negotiate(requested, available),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    const AVAILABLE: [&str; 4] = ["en", "de", "fr", "pt-BR"];

    fn req(tags: &[&str]) -> Vec<String> {
        tags.iter().map(|tag| (*tag).to_owned()).collect()
    }

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        move |name| map.get(name).cloned()
    }

    #[test]
    fn exact_match_wins() {
        assert_eq!(negotiate(&req(&["fr"]), &AVAILABLE), "fr");
        assert_eq!(negotiate(&req(&["pt-BR"]), &AVAILABLE), "pt-BR");
    }

    #[test]
    fn tags_are_case_insensitive_and_keep_the_available_spelling() {
        assert_eq!(negotiate(&req(&["FR"]), &AVAILABLE), "fr");
        assert_eq!(negotiate(&req(&["pt-br"]), &AVAILABLE), "pt-BR");
        assert_eq!(negotiate(&req(&["PT_br"]), &AVAILABLE), "pt-BR");
    }

    #[test]
    fn region_is_dropped_when_the_language_is_available() {
        assert_eq!(negotiate(&req(&["fr-CA"]), &AVAILABLE), "fr");
        assert_eq!(negotiate(&req(&["en-GB"]), &AVAILABLE), "en");
    }

    #[test]
    fn language_only_takes_a_regional_variant() {
        assert_eq!(negotiate(&req(&["pt"]), &AVAILABLE), "pt-BR");
    }

    #[test]
    fn a_regional_variant_is_not_taken_for_another_region() {
        // pt-PT has no match with pt-BR; the region is not dropped to reach a variant.
        assert_eq!(negotiate(&req(&["pt-PT"]), &AVAILABLE), "en");
    }

    #[test]
    fn exact_beats_the_base_language_and_the_variant() {
        assert_eq!(negotiate(&req(&["pt-BR"]), &["pt", "pt-BR"]), "pt-BR");
        assert_eq!(negotiate(&req(&["pt-PT"]), &["pt-BR", "pt"]), "pt");
    }

    #[test]
    fn preference_order_is_respected() {
        assert_eq!(negotiate(&req(&["de", "fr"]), &AVAILABLE), "de");
        assert_eq!(negotiate(&req(&["es", "fr"]), &AVAILABLE), "fr");
        assert_eq!(negotiate(&req(&["es-MX", "de"]), &AVAILABLE), "de");
    }

    #[test]
    fn invalid_tags_are_skipped() {
        assert_eq!(negotiate(&req(&["", "???", "fr"]), &AVAILABLE), "fr");
        assert_eq!(negotiate(&req(&["x-", "de"]), &AVAILABLE), "de");
    }

    #[test]
    fn no_match_gives_english() {
        assert_eq!(negotiate(&req(&["es", "ja"]), &AVAILABLE), "en");
        assert_eq!(negotiate(&[], &AVAILABLE), "en");
        assert_eq!(negotiate(&req(&["fr"]), &[]), "en");
    }

    #[test]
    fn pseudo_locale_is_not_negotiated_when_not_available() {
        assert_eq!(negotiate(&req(&["en-XA"]), &AVAILABLE), "en");
    }

    #[test]
    fn posix_values_are_normalised() {
        assert_eq!(normalise_posix("fr_CA.UTF-8").as_deref(), Some("fr-CA"));
        assert_eq!(normalise_posix("de_DE@euro").as_deref(), Some("de-DE"));
        assert_eq!(normalise_posix("pt_BR.utf8@x").as_deref(), Some("pt-BR"));
        assert_eq!(normalise_posix("fr").as_deref(), Some("fr"));
        assert_eq!(normalise_posix("C"), None);
        assert_eq!(normalise_posix("C.UTF-8"), None);
        assert_eq!(normalise_posix("POSIX"), None);
        assert_eq!(normalise_posix(""), None);
        assert_eq!(normalise_posix("  "), None);
    }

    #[test]
    fn system_languages_reads_lang() {
        let read = env(&[("LANG", "fr_FR.UTF-8")]);
        assert_eq!(system_languages_from(read), ["fr-FR"]);
    }

    #[test]
    fn lc_all_beats_lc_messages_beats_lang() {
        let read = env(&[
            ("LANG", "de_DE"),
            ("LC_MESSAGES", "fr_FR"),
            ("LC_ALL", "pt_BR"),
        ]);
        assert_eq!(system_languages_from(read), ["pt-BR"]);
        let read = env(&[("LANG", "de_DE"), ("LC_MESSAGES", "fr_FR")]);
        assert_eq!(system_languages_from(read), ["fr-FR"]);
    }

    #[test]
    fn an_empty_variable_falls_through_to_the_next() {
        let read = env(&[("LC_ALL", "  "), ("LANG", "de_DE")]);
        assert_eq!(system_languages_from(read), ["de-DE"]);
    }

    #[test]
    fn language_list_comes_first() {
        let read = env(&[("LANGUAGE", "fr_FR:de:en_GB"), ("LANG", "pt_BR.UTF-8")]);
        assert_eq!(
            system_languages_from(read),
            ["fr-FR", "de", "en-GB", "pt-BR"]
        );
    }

    #[test]
    fn c_locale_gives_no_language() {
        let read = env(&[("LANG", "C.UTF-8")]);
        assert!(system_languages_from(read).is_empty());
        let read = env(&[]);
        assert!(system_languages_from(read).is_empty());
    }

    #[test]
    fn language_is_ignored_under_the_c_locale() {
        let read = env(&[("LC_ALL", "C"), ("LANGUAGE", "fr")]);
        assert!(system_languages_from(read).is_empty());
        let read = env(&[("LANGUAGE", "fr"), ("LANG", "C")]);
        assert!(system_languages_from(read).is_empty());
        let read = env(&[("LANGUAGE", "fr")]);
        assert!(system_languages_from(read).is_empty());
    }

    #[test]
    fn negotiation_of_the_environment() {
        let read = env(&[("LANGUAGE", "es:fr_CA"), ("LANG", "de_DE.UTF-8")]);
        let requested = system_languages_from(read);
        assert_eq!(requested, ["es", "fr-CA", "de-DE"]);
        assert_eq!(negotiate(&requested, &AVAILABLE), "fr");
    }

    #[test]
    fn initial_uses_a_valid_saved_choice_first() {
        let requested = req(&["de"]);
        assert_eq!(choose_initial(Some("fr"), &requested, &AVAILABLE), "fr");
        assert_eq!(choose_initial(Some(" FR "), &requested, &AVAILABLE), "fr");
        assert_eq!(choose_initial(Some("pt"), &requested, &AVAILABLE), "de");
    }

    #[test]
    fn initial_ignores_an_invalid_saved_choice() {
        let requested = req(&["de"]);
        assert_eq!(choose_initial(Some("xx"), &requested, &AVAILABLE), "de");
        assert_eq!(choose_initial(Some(""), &requested, &AVAILABLE), "de");
        assert_eq!(choose_initial(Some("en-XA"), &requested, &AVAILABLE), "de");
    }

    #[test]
    fn initial_without_saved_or_system_is_english() {
        assert_eq!(choose_initial(None, &[], &AVAILABLE), "en");
        assert_eq!(choose_initial(None, &req(&["ja"]), &AVAILABLE), "en");
    }
}
