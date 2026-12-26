//! Best-effort reading of a custom theme in the format of Element Web (`custom_themes`):
//! `{"name", "is_dark"?, "colors"?, "compound"?, "fonts"?, "source_url"?}`. An `is_dark` flag
//! seeds the overrides with the whole primitive palette (dark or light). The legacy `colors` are
//! mapped to the Compound tokens they stand for, and the `compound` tokens become overrides.
//! `fonts` and `source_url` are not read.
//!
//! The text is read as a `serde_json::Value`. This crate does not enable `preserve_order`, so the
//! entries of an object come back sorted by key, not in the order of the file: the `compound`
//! overrides are applied in key order. A key written twice keeps its last value.

use iced::Color;
use serde_json::{Map, Value};

use super::{CustomTheme, ThemeError, TokenOverride, ensure_usable, is_usable};
use crate::theme::tokens::{Tokens, primitive_color_names};

/// The legacy `colors` keys, each with the Compound tokens it sets. Listed in the order they are
/// applied: a later entry wins over an earlier one for the same token.
const LEGACY: &[(&str, &[&str])] = &[
    (
        "accent-color",
        &[
            "cpd-color-text-action-accent",
            "cpd-color-icon-accent-primary",
            "cpd-color-bg-accent-rest",
        ],
    ),
    (
        "primary-color",
        &[
            "cpd-color-bg-action-primary-rest",
            "cpd-color-text-link-external",
        ],
    ),
    (
        "warning-color",
        &[
            "cpd-color-text-critical-primary",
            "cpd-color-icon-critical-primary",
            "cpd-color-bg-critical-primary",
        ],
    ),
    (
        "timeline-background-color",
        &["cpd-color-bg-canvas-default"],
    ),
    ("timeline-text-color", &["cpd-color-text-primary"]),
    (
        "timeline-text-secondary-color",
        &["cpd-color-text-secondary"],
    ),
    (
        "sidebar-color",
        &[
            "cpd-color-bg-subtle-secondary",
            "cpd-color-bg-subtle-primary",
        ],
    ),
    (
        "roomlist-background-color",
        &[
            "cpd-color-bg-subtle-secondary",
            "cpd-color-bg-subtle-primary",
        ],
    ),
];

/// Whether `value` is a theme of the Element format: an object without our `overrides` key, with
/// at least one of `compound`, `colors` or `is_dark`.
pub fn is_element_theme(value: &Value) -> bool {
    let Some(object) = value.as_object() else {
        return false;
    };
    !object.contains_key("overrides")
        && ["compound", "colors", "is_dark"]
            .iter()
            .any(|key| object.contains_key(*key))
}

/// Reads a theme of the Element format, already parsed, with the id `id`. The name is required.
/// The overrides are, in order: when `is_dark` is a boolean, every primitive colour of the dark
/// (`true`) or light (`false`) base palette, as `#rrggbbaa`; then the legacy colours that map to a
/// known token and have a readable colour; then the `compound` entries whose name starts with
/// `cpd-` (after an optional `--`). A compound name this app does not know is kept, as in
/// [`super::from_json`], so that the UI can count it. A value that is not a string is skipped, and
/// a non-boolean `is_dark` counts as absent. The theme has no background. A theme with no usable
/// override is refused with [`ThemeError::Empty`]. The size of the text is checked by the caller,
/// before it is parsed.
pub fn from_element_value(value: &Value, id: String) -> Result<CustomTheme, ThemeError> {
    let object = value
        .as_object()
        .ok_or_else(|| ThemeError::Json("an Element theme must be an object".to_owned()))?;
    let name = object
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| ThemeError::Json("an Element theme needs a string name".to_owned()))?;
    let is_dark = object.get("is_dark").and_then(Value::as_bool);

    let mut overrides = base_overrides(is_dark);
    if let Some(colors) = object.get("colors").and_then(Value::as_object) {
        overrides.extend(legacy_overrides(colors));
    }
    if let Some(compound) = object.get("compound").and_then(Value::as_object) {
        for (key, value) in compound {
            let token = key.strip_prefix("--").unwrap_or(key);
            if !token.starts_with("cpd-") {
                continue;
            }
            let Some(value) = value.as_str() else {
                continue;
            };
            overrides.push(TokenOverride {
                token: token.to_owned(),
                value: value.to_owned(),
            });
        }
    }

    let theme = CustomTheme {
        id,
        name: name.to_owned(),
        author: String::new(),
        description: String::new(),
        overrides,
        background: None,
        glass: false,
        blurred_background: false,
        recipe: None,
    };
    ensure_usable(&theme)?;
    Ok(theme)
}

/// Overrides that set every primitive colour to the value of the base palette chosen by `is_dark`
/// (dark for `true`, light for `false`). Nothing when the flag is absent. Only the primitives are
/// set: a semantic token left unset keeps following the primitive it aliases, so a compound
/// primitive given later still reaches it. Each colour is written as `#rrggbbaa`, so that it reads
/// back to the same colour.
fn base_overrides(is_dark: Option<bool>) -> Vec<TokenOverride> {
    let base = match is_dark {
        Some(true) => Tokens::dark(),
        Some(false) => Tokens::light(),
        None => return Vec::new(),
    };
    primitive_color_names()
        .iter()
        .filter_map(|name| {
            let color = base.colors.get(name)?;
            Some(TokenOverride {
                token: name.trim_start_matches("--").to_owned(),
                value: hex(color),
            })
        })
        .collect()
}

/// A colour as `#rrggbbaa`, each channel rounded to the nearest byte from 0-1 to 0-255.
fn hex(color: Color) -> String {
    let [r, g, b, a] = [color.r, color.g, color.b, color.a].map(|channel| {
        // The channel is in 0-1, so the product is in 0-255 and fits a byte once rounded.
        (channel * 255.0).round() as u8
    });
    format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
}

/// The overrides of the legacy `colors` that map to a known token with a readable colour, in the
/// order of [`LEGACY`].
fn legacy_overrides(colors: &Map<String, Value>) -> Vec<TokenOverride> {
    let base = Tokens::light();
    let mut overrides = Vec::new();
    for (key, tokens) in LEGACY {
        let Some(value) = colors.get(*key).and_then(Value::as_str) else {
            continue;
        };
        for token in *tokens {
            let part = TokenOverride {
                token: (*token).to_owned(),
                value: value.to_owned(),
            };
            if is_usable(&base, &part) {
                overrides.push(part);
            }
        }
    }
    overrides
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::custom::{apply, parse_color, to_json, unknown_tokens};

    fn read(text: &str) -> Result<CustomTheme, ThemeError> {
        let value: Value =
            serde_json::from_str(text).map_err(|error| ThemeError::Json(error.to_string()))?;
        from_element_value(&value, String::new())
    }

    fn colour_of(theme: &CustomTheme, css_name: &str) -> Option<Color> {
        apply(&Tokens::light(), &[theme]).colors.get(css_name)
    }

    #[test]
    fn element_compound_tokens_become_overrides() {
        let text = r##"{"name":"Mine","compound":{"--cpd-color-gray-100":"#111111","cpd-color-gray-200":"#222222","--cpd-color-nope":"#333333","--foo":"#444444","--cpd-color-gray-300":5}}"##;
        let theme = read(text).unwrap();
        let mut tokens: Vec<(&str, &str)> = theme
            .overrides
            .iter()
            .map(|part| (part.token.as_str(), part.value.as_str()))
            .collect();
        tokens.sort();
        assert_eq!(
            tokens,
            [
                ("cpd-color-gray-100", "#111111"),
                ("cpd-color-gray-200", "#222222"),
                ("cpd-color-nope", "#333333"),
            ]
        );
        assert_eq!(unknown_tokens(&theme), vec!["cpd-color-nope"]);
        assert_eq!(theme.name, "Mine");
        assert_eq!(theme.background, None);
    }

    #[test]
    fn element_legacy_colors_map_to_tokens() {
        let text = r##"{"name":"Legacy","colors":{"accent-color":"#ff0000","timeline-text-color":"#00ff00","sidebar-color":"#0000ff","not-a-key":"#123456"}}"##;
        let theme = read(text).unwrap();
        let red = parse_color("#ff0000");
        assert_eq!(colour_of(&theme, "--cpd-color-text-action-accent"), red);
        assert_eq!(colour_of(&theme, "--cpd-color-icon-accent-primary"), red);
        assert_eq!(colour_of(&theme, "--cpd-color-bg-accent-rest"), red);
        assert_eq!(
            colour_of(&theme, "--cpd-color-text-primary"),
            parse_color("#00ff00")
        );
        assert_eq!(
            colour_of(&theme, "--cpd-color-bg-subtle-primary"),
            parse_color("#0000ff")
        );
        assert_eq!(theme.overrides.len(), 3 + 1 + 2);
    }

    #[test]
    fn element_compound_wins_over_legacy() {
        let text = r##"{"name":"Both","colors":{"primary-color":"#111111"},"compound":{"--cpd-color-bg-action-primary-rest":"#222222"}}"##;
        let theme = read(text).unwrap();
        assert_eq!(
            colour_of(&theme, "--cpd-color-bg-action-primary-rest"),
            parse_color("#222222")
        );
        assert_eq!(
            colour_of(&theme, "--cpd-color-text-link-external"),
            parse_color("#111111")
        );
    }

    #[test]
    fn element_duplicate_keys_keep_the_last_value() {
        let text = r##"{"name":"Dup","colors":{"accent-color":"#f00","accent-color":"#0f0"},"compound":{"--cpd-color-gray-100":"#111","--cpd-color-gray-100":"#222"}}"##;
        let theme = read(text).unwrap();
        assert_eq!(
            colour_of(&theme, "--cpd-color-gray-100"),
            parse_color("#222")
        );
        assert_eq!(
            colour_of(&theme, "--cpd-color-bg-accent-rest"),
            parse_color("#0f0")
        );
        let gray: Vec<&TokenOverride> = theme
            .overrides
            .iter()
            .filter(|part| part.token == "cpd-color-gray-100")
            .collect();
        assert_eq!(gray.len(), 1);
    }

    #[test]
    fn element_without_name_is_refused() {
        let text = r##"{"compound":{"--cpd-color-gray-100":"#111111"}}"##;
        assert!(matches!(read(text), Err(ThemeError::Json(_))));
    }

    #[test]
    fn element_is_dark_seeds_dark_base() {
        let dark = r##"{"name":"Dark","is_dark":true,"compound":{"--cpd-color-gray-100":"#111"}}"##;
        let theme = read(dark).unwrap();
        assert_eq!(
            colour_of(&theme, "--cpd-color-theme-bg"),
            Tokens::dark().colors.get("--cpd-color-theme-bg")
        );
        assert_eq!(
            colour_of(&theme, "--cpd-color-gray-100"),
            parse_color("#111")
        );

        let light =
            r##"{"name":"Light","is_dark":false,"compound":{"--cpd-color-gray-100":"#111"}}"##;
        let theme = read(light).unwrap();
        assert_eq!(
            colour_of(&theme, "--cpd-color-theme-bg"),
            Tokens::light().colors.get("--cpd-color-theme-bg")
        );
    }

    #[test]
    fn element_is_dark_keeps_compound_primitives_cascading() {
        let text =
            r##"{"name":"Cascade","is_dark":true,"compound":{"--cpd-color-gray-1400":"#123"}}"##;
        let theme = read(text).unwrap();
        let effective = apply(&Tokens::dark(), &[&theme]);
        assert_eq!(
            effective.colors.get("--cpd-color-gray-1400"),
            parse_color("#123")
        );
        assert_eq!(
            effective.colors.get("--cpd-color-text-primary"),
            parse_color("#123")
        );
    }

    #[test]
    fn element_non_boolean_is_dark_is_absent() {
        let text = r##"{"name":"Yes","is_dark":"yes","compound":{"--cpd-color-gray-100":"#111"}}"##;
        let theme = read(text).unwrap();
        assert_eq!(theme.overrides.len(), 1);
    }

    #[test]
    fn element_with_only_unknown_tokens_is_empty() {
        let text = r##"{"name":"Nope","compound":{"--cpd-color-nope":"#111111"},"colors":{"not-a-key":"#222222"}}"##;
        assert!(matches!(read(text), Err(ThemeError::Empty)));
    }

    #[test]
    fn our_own_output_is_not_an_element_theme() {
        let theme = CustomTheme {
            id: "id".to_owned(),
            name: "Ours".to_owned(),
            author: String::new(),
            description: String::new(),
            overrides: vec![TokenOverride {
                token: "cpd-color-gray-100".to_owned(),
                value: "#111".to_owned(),
            }],
            background: None,
            glass: false,
            blurred_background: false,
            recipe: None,
        };
        let json = to_json(&theme).unwrap();
        let value: Value = serde_json::from_str(&json).unwrap();
        assert!(!is_element_theme(&value));

        let element: Value =
            serde_json::from_str(r##"{"name":"Mine","compound":{"--cpd-color-gray-100":"#111"}}"##)
                .unwrap();
        assert!(is_element_theme(&element));
    }
}
