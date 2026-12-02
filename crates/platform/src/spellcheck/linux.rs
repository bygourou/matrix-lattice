//! Linux spellcheck: the hunspell dictionaries of the user (the data directory) and of the
//! system (where the distributions install them), and the locale from the environment.

use std::path::PathBuf;

use directories::BaseDirs;

use super::{SpellError, WordChecker};

/// The directories searched for dictionaries, in order: the user's, then the system's.
pub fn dictionary_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = BaseDirs::new()
        .map(|base| base.data_dir().join("hunspell"))
        .into_iter()
        .collect();
    dirs.extend(
        [
            "/usr/share/hunspell",
            "/usr/share/myspell",
            "/usr/share/myspell/dicts",
            "/usr/local/share/hunspell",
        ]
        .map(PathBuf::from),
    );
    dirs
}

/// The user's locale (`LC_ALL`, then `LC_MESSAGES`, then `LANG`) as a tag such as `fr_FR`.
/// `None` when no variable is set to a locale (unset, empty, `C` or `POSIX`).
pub fn system_locale() -> Option<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(|var| std::env::var(var).ok())
        .map(|value| strip_locale(&value))
        .find(|locale| !locale.is_empty() && locale != "C" && locale != "POSIX")
}

/// The user's languages: the locale only (see [`system_locale`]).
pub fn system_languages() -> Vec<String> {
    system_locale().into_iter().collect()
}

/// Linux has no OS spell checker here: no language.
pub fn native_languages() -> Vec<String> {
    Vec::new()
}

/// Linux has no OS spell checker here: always [`SpellError::NotFound`].
pub fn native_checker(tag: &str) -> Result<Box<dyn WordChecker>, SpellError> {
    Err(SpellError::NotFound(tag.to_owned()))
}

/// Drops the encoding and the modifier of a locale: `fr_FR.UTF-8@euro` becomes `fr_FR`.
fn strip_locale(value: &str) -> String {
    let without_modifier = value.split('@').next().unwrap_or(value);
    without_modifier
        .split('.')
        .next()
        .unwrap_or(without_modifier)
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_drops_encoding_and_modifier() {
        assert_eq!(strip_locale("fr_FR.UTF-8"), "fr_FR");
        assert_eq!(strip_locale("sr_RS@latin"), "sr_RS");
        assert_eq!(strip_locale("C.UTF-8"), "C");
    }
}
