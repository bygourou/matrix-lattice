//! User-visible strings, from Fluent files (`i18n/<lang>/<ws>.ftl`).
//!
//! English-only for now; W5.11 adds languages, a runtime switch and RTL behind the
//! same [`t!`](crate::t) macro. Call sites never change when that lands.

use fluent::{FluentArgs, FluentBundle, FluentResource};
use unic_langid::LanguageIdentifier;

/// A value of a Fluent argument: a string or a number (`i64`, `u64`, `usize`, `f64`, ...).
/// `t!` converts its `name = value` pairs with `From`, so call sites pass the value as is.
pub use fluent::FluentValue;

/// The Fluent sources compiled into the binary, as (file name, contents), one per workstream.
const SOURCES: [(&str, &str); 4] = [
    ("w5.ftl", include_str!("../../../../i18n/en/w5.ftl")),
    ("w6.ftl", include_str!("../../../../i18n/en/w6.ftl")),
    ("w8.ftl", include_str!("../../../../i18n/en/w8.ftl")),
    ("w10.ftl", include_str!("../../../../i18n/en/w10.ftl")),
];

/// The English bundle and the problems met while building it.
struct Loaded {
    bundle: FluentBundle<FluentResource>,
    errors: Vec<String>,
}

thread_local! {
    static LOADED: Loaded = load();
}

/// Builds the en-US bundle from [`SOURCES`]. Broken messages are skipped, logged and kept
/// in `errors`.
fn load() -> Loaded {
    let mut errors = Vec::new();
    // "en-US" always parses; the fallback only matters if that ever changes.
    let langid: LanguageIdentifier = "en-US".parse().unwrap_or_default();
    let mut bundle = FluentBundle::new(vec![langid]);
    bundle.set_use_isolating(false);
    for (name, source) in SOURCES {
        let resource = match FluentResource::try_new(source.to_owned()) {
            Ok(resource) => resource,
            Err((resource, parse_errors)) => {
                for e in &parse_errors {
                    report(&mut errors, format!("{name}: parse error: {e:?}"));
                }
                resource
            }
        };
        if let Err(overlap) = bundle.add_resource(resource) {
            for e in &overlap {
                report(&mut errors, format!("{name}: overlap: {e}"));
            }
        }
    }
    Loaded { bundle, errors }
}

/// Logs a bundle problem at error level and keeps it for [`load_errors`].
fn report(errors: &mut Vec<String>, message: String) {
    tracing::error!("{message}");
    errors.push(message);
}

/// Formats the message `key` for the current language, with `args` when there are some.
/// Returns the key itself when the message is missing, so a gap shows up on screen instead
/// of crashing. Fluent errors (a missing argument, say) are logged and the text is kept.
fn format_message(
    bundle: &FluentBundle<FluentResource>,
    key: &str,
    args: Option<&FluentArgs>,
) -> String {
    let Some(message) = bundle.get_message(key) else {
        tracing::debug!(key, "missing translation key");
        return key.to_owned();
    };
    let Some(pattern) = message.value() else {
        tracing::debug!(key, "translation message has no value");
        return key.to_owned();
    };
    let mut errors = Vec::new();
    let text = bundle.format_pattern(pattern, args, &mut errors);
    if !errors.is_empty() {
        tracing::debug!(key, ?errors, "translation formatting errors");
    }
    text.into_owned()
}

/// Formats the message `key` for the current language. Returns the key itself when the
/// message is missing, so a gap shows up on screen instead of crashing.
pub fn tr(key: &str) -> String {
    LOADED.with(|loaded| format_message(&loaded.bundle, key, None))
}

/// Formats the message `key` with the named arguments `args` (`{ $name }` in the message).
/// Prefer the [`t!`](crate::t) macro, which builds `args` from `name = value` pairs.
pub fn tr_args<'a, const N: usize>(key: &str, args: [(&'a str, FluentValue<'a>); N]) -> String {
    let mut fluent_args = FluentArgs::with_capacity(N);
    for (name, value) in args {
        fluent_args.set(name, value);
    }
    LOADED.with(|loaded| format_message(&loaded.bundle, key, Some(&fluent_args)))
}

/// Parse and overlap errors found while building the bundle. Empty when all is well.
pub fn load_errors() -> Vec<String> {
    LOADED.with(|loaded| loaded.errors.clone())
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

#[cfg(test)]
mod tests {
    use super::*;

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
    fn every_ftl_file_is_embedded() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../i18n/en");
        let entries = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("cannot list {dir}: {e}"));
        let embedded: Vec<&str> = SOURCES.iter().map(|(name, _)| *name).collect();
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
                    "{name} is not embedded in SOURCES"
                );
            }
        }
        assert!(found > 0, "no .ftl files found in {dir}");
    }
}
