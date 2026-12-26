//! Custom themes (W10.13): Compound token overrides on top of the active [`Tokens`], an
//! optional background, and the `glass` / `blurred_background` flags.
//!
//! A theme is plain data, stored and shared as JSON ([`from_json`], [`to_json`]); a theme
//! written as CSS is read best-effort by [`css::from_css`]. A theme that comes from outside
//! the app is read with [`import_json`], which also checks its file background. Themes stack:
//! [`apply`] takes them in order and a later theme wins; [`layers`] chooses the palette under them. The three themes of the
//! elements-modding mod are bundled ([`bundled`]).

pub mod css;
pub mod element;
pub mod image;
pub mod layers;
mod paint;
pub mod recipe;

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

use iced::Color;
use serde::{Deserialize, Serialize};

use crate::theme::tokens::{Shadows, Tokens};

/// A theme: a stable id, its metadata, the token overrides, and the look of the background.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CustomTheme {
    /// Stable id: `bundled:oled` for a bundled theme, a generated id for a user one.
    pub id: String,
    /// Name shown in the theme list.
    pub name: String,
    /// Author, as written by the theme. Empty when unknown.
    #[serde(default)]
    pub author: String,
    /// One-line description. Empty when unknown.
    #[serde(default)]
    pub description: String,
    /// Token overrides, applied in order.
    pub overrides: Vec<TokenOverride>,
    /// Background behind the panels, if the theme has one.
    #[serde(default)]
    pub background: Option<ThemeBackground>,
    /// Panels are translucent over the background.
    #[serde(default)]
    pub glass: bool,
    /// Informational: the background of a theme from an image is already blurred in its pixels
    /// (done once, when the image is imported), and nothing blurs it again when it is shown.
    #[serde(default)]
    pub blurred_background: bool,
    /// The choices of the theme editor the overrides were made from, if it made the theme (see
    /// [`recipe`]).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "recipe::lenient"
    )]
    pub recipe: Option<recipe::Recipe>,
}

/// One Compound token set to a colour.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TokenOverride {
    /// The Compound name without the leading `--`, for example `cpd-color-gray-100`.
    pub token: String,
    /// A colour: `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `rgb(…)`, `rgba(…)` (channels 0-255,
    /// alpha 0-1 or a percentage), or a bare `R, G, B` triplet.
    pub value: String,
}

/// The background image or gradient of a theme.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ThemeBackground {
    /// An image shipped with the app, by asset name.
    Bundled(String),
    /// An image file on disk. Only a file inside the app's `themes` data folder is accepted
    /// (see [`check_file_background`]).
    File(PathBuf),
    /// A linear gradient between two colours (same syntax as [`TokenOverride::value`]).
    Gradient {
        /// Start colour.
        from: String,
        /// End colour.
        to: String,
    },
}

/// The largest theme text that is read, JSON or CSS. A bigger text is refused before parsing.
pub const MAX_THEME_BYTES: usize = 1 << 20;

/// Why a theme could not be read.
#[derive(Debug, thiserror::Error)]
pub enum ThemeError {
    /// The text is not a theme of our JSON format.
    #[error("invalid theme: {0}")]
    Json(String),
    /// The text is larger than [`MAX_THEME_BYTES`].
    #[error("the theme is larger than 1 MiB")]
    TooLarge,
    /// The theme has no override that names a known token with a usable colour.
    #[error("the theme sets no known token to a usable colour")]
    Empty,
    /// A colour of the gradient background is not a colour.
    #[error("the gradient colour {0:?} is not understood")]
    Gradient(String),
    /// The file background is not inside the app's `themes` data folder.
    #[error("the background file is outside the themes folder")]
    BackgroundOutside,
    /// The theme could not be written as JSON.
    #[error("the theme could not be written: {0}")]
    Write(String),
}

/// Parses a colour: `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `rgb()` / `rgba()` with channels
/// 0-255 (or a percentage) and alpha 0-1 (or a percentage), or a bare `R, G, B` triplet
/// (opaque). `None` for anything else, and for out-of-range values.
pub fn parse_color(value: &str) -> Option<Color> {
    let value = value.trim();
    if let Some(hex) = value.strip_prefix('#') {
        return parse_hex(hex);
    }
    let lower = value.to_ascii_lowercase();
    if let Some(args) = function_args(&lower, "rgba").or_else(|| function_args(&lower, "rgb")) {
        return parse_components(args);
    }
    // A bare triplet must be comma-separated: `R, G, B`.
    if value.contains(',') {
        return parse_components(value);
    }
    None
}

/// The arguments of `name(…)` in `text` (already lowercased), if `text` is that call.
fn function_args<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.strip_prefix(name)?
        .trim_start()
        .strip_prefix('(')?
        .strip_suffix(')')
}

/// `#` followed by 3, 4, 6 or 8 hex digits.
fn parse_hex(hex: &str) -> Option<Color> {
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let digits: Vec<u8> = hex
        .chars()
        .filter_map(|c| c.to_digit(16).and_then(|d| u8::try_from(d).ok()))
        .collect();
    let nibble = |i: usize| digits.get(i).copied();
    let pair = |i: usize| Some(nibble(i)? * 16 + nibble(i + 1)?);
    let (r, g, b, a) = match digits.len() {
        3 | 4 => (
            nibble(0)? * 17,
            nibble(1)? * 17,
            nibble(2)? * 17,
            if digits.len() == 4 {
                nibble(3)? * 17
            } else {
                255
            },
        ),
        6 | 8 => (
            pair(0)?,
            pair(2)?,
            pair(4)?,
            if digits.len() == 8 { pair(6)? } else { 255 },
        ),
        _ => return None,
    };
    Some(Color::from_rgba8(r, g, b, f32::from(a) / 255.0))
}

/// `R, G, B` or `R, G, B, A` (commas), or `R G B / A` (CSS space syntax), in `rgb()` form.
fn parse_components(args: &str) -> Option<Color> {
    let parts: Vec<&str> = if args.contains(',') {
        args.split(',').map(str::trim).collect()
    } else {
        args.split(|c: char| c.is_whitespace() || c == '/')
            .filter(|part| !part.is_empty())
            .collect()
    };
    let (channels, alpha) = match parts.as_slice() {
        [r, g, b] => ([r, g, b], None),
        [r, g, b, a] => ([r, g, b], Some(a)),
        _ => return None,
    };
    let mut bytes = [0u8; 3];
    for (byte, part) in bytes.iter_mut().zip(channels) {
        *byte = channel(part)?;
    }
    let alpha = match alpha {
        None => 1.0,
        Some(part) => unit(part)?,
    };
    Some(Color::from_rgba8(bytes[0], bytes[1], bytes[2], alpha))
}

/// A channel: `0-255`, or a percentage of 255.
fn channel(part: &str) -> Option<u8> {
    let value = match part.strip_suffix('%') {
        Some(percent) => percent.trim().parse::<f32>().ok()? * 2.55,
        None => part.parse::<f32>().ok()?,
    };
    (value.is_finite() && (0.0..=255.0).contains(&value)).then_some(value.round() as u8)
}

/// An alpha: `0-1`, or a percentage.
fn unit(part: &str) -> Option<f32> {
    let value = match part.strip_suffix('%') {
        Some(percent) => percent.trim().parse::<f32>().ok()? / 100.0,
        None => part.parse::<f32>().ok()?,
    };
    (value.is_finite() && (0.0..=1.0).contains(&value)).then_some(value)
}

/// The Compound name of a token as [`crate::theme::tokens::Colors::set`] expects it
/// (`--cpd-…`). Accepts the name with or without the leading `--`.
fn css_name(token: &str) -> String {
    format!("--{}", token.trim_start_matches("--"))
}

/// Applies `themes` in order on top of `tokens`: each override sets its token, so a later
/// theme wins. An unknown token or an unreadable colour is skipped (logged). Setting a
/// primitive also updates its semantic aliases, as in [`crate::theme::tokens::Colors::set`].
/// The shadows are rebuilt from the new colours.
///
/// Stacking keeps explicit semantic tokens: a semantic token that an earlier theme set by name
/// (`--cpd-color-text-primary`) survives a later theme that only changes a primitive it resolves
/// to (`--cpd-color-gray-1400`), as an explicit CSS declaration is not replaced by a change of
/// the variable it refers to.
pub fn apply(tokens: &Tokens, themes: &[&CustomTheme]) -> Tokens {
    let mut next = tokens.clone();
    for theme in themes {
        for part in &theme.overrides {
            let Some(color) = parse_color(&part.value) else {
                tracing::warn!(theme = %theme.id, token = %part.token, "theme colour not understood, skipped");
                continue;
            };
            if !next.colors.set(&css_name(&part.token), color) {
                tracing::warn!(theme = %theme.id, token = %part.token, "unknown theme token, skipped");
            }
        }
    }
    next.shadow = Shadows::from_colors(&next.colors);
    next
}

/// The overrides of `theme` that name a token this app does not know, for the UI to warn
/// about. Names are returned as written in the theme.
pub fn unknown_tokens(theme: &CustomTheme) -> Vec<String> {
    let base = Tokens::light();
    theme
        .overrides
        .iter()
        .filter(|part| base.colors.get(&css_name(&part.token)).is_none())
        .map(|part| part.token.clone())
        .collect()
}

/// Whether an override names a known token (in `base`) and sets it to a readable colour.
fn is_usable(base: &Tokens, part: &TokenOverride) -> bool {
    base.colors.get(&css_name(&part.token)).is_some() && parse_color(&part.value).is_some()
}

/// `Err(Empty)` when no override is usable, so that a theme that would change nothing is
/// refused.
fn ensure_usable(theme: &CustomTheme) -> Result<(), ThemeError> {
    let base = Tokens::light();
    if theme.overrides.iter().any(|part| is_usable(&base, part)) {
        Ok(())
    } else {
        Err(ThemeError::Empty)
    }
}

/// `Err(Gradient)` when a colour of a gradient background does not parse.
fn ensure_gradient_colours(theme: &CustomTheme) -> Result<(), ThemeError> {
    if let Some(ThemeBackground::Gradient { from, to }) = &theme.background {
        for colour in [from, to] {
            if parse_color(colour).is_none() {
                return Err(ThemeError::Gradient(colour.clone()));
            }
        }
    }
    Ok(())
}

/// Reads a theme of our JSON format. The colours of a gradient are checked, but a file
/// background is not: the path is only checked by [`import_json`], which is the entry point
/// for a theme that comes from outside the app.
pub fn from_json(text: &str) -> Result<CustomTheme, ThemeError> {
    if text.len() > MAX_THEME_BYTES {
        return Err(ThemeError::TooLarge);
    }
    let theme: CustomTheme =
        serde_json::from_str(text).map_err(|error| ThemeError::Json(error.to_string()))?;
    ensure_usable(&theme)?;
    ensure_gradient_colours(&theme)?;
    Ok(theme)
}

/// Reads a theme that comes from outside the app (an import): [`from_json`], then
/// [`check_file_background`] against the app's `data_dir`. A theme whose file background is
/// outside `<data_dir>/themes/` is refused.
pub fn import_json(text: &str, data_dir: &Path) -> Result<CustomTheme, ThemeError> {
    let theme = from_json(text)?;
    check_file_background(data_dir, &theme)?;
    Ok(theme)
}

/// Refuses a file background that is not a file inside `<data_dir>/themes/`, the folder where the
/// app keeps the copies it makes of background images. The path must be absolute, must not have
/// a `..` component, and must not be a symlink (even one that points inside the folder). Its
/// resolved location must be inside the resolved `themes` folder. The check fails closed: a path
/// that cannot be resolved is refused. Other backgrounds are accepted as they are.
pub fn check_file_background(data_dir: &Path, theme: &CustomTheme) -> Result<(), ThemeError> {
    let Some(ThemeBackground::File(path)) = &theme.background else {
        return Ok(());
    };
    if is_inside_themes(data_dir, path) {
        Ok(())
    } else {
        Err(ThemeError::BackgroundOutside)
    }
}

/// Whether `path` passes the rules of [`check_file_background`].
fn is_inside_themes(data_dir: &Path, path: &Path) -> bool {
    if !path.is_absolute() || path.components().any(|part| part == Component::ParentDir) {
        return false;
    }
    if fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink()) {
        return false;
    }
    match (canonical(path), canonical(&data_dir.join("themes"))) {
        (Some(file), Some(root)) => file.starts_with(root),
        _ => false,
    }
}

/// `path` with its symlinks resolved: the path itself when it exists, else its folder resolved
/// with the file name kept. `None` when neither the path nor its folder can be resolved.
fn canonical(path: &Path) -> Option<PathBuf> {
    if let Ok(resolved) = path.canonicalize() {
        return Some(resolved);
    }
    let dir = path.parent()?.canonicalize().ok()?;
    Some(dir.join(path.file_name()?))
}

/// Writes a theme as pretty JSON, the format [`from_json`] reads.
pub fn to_json(theme: &CustomTheme) -> Result<String, ThemeError> {
    serde_json::to_string_pretty(theme).map_err(|error| ThemeError::Write(error.to_string()))
}

/// Writes a theme to be shared, as `name`: without its id, and without the path of a background
/// file, which says where the files of this computer are.
pub fn to_shared_json(theme: &CustomTheme, name: &str) -> Result<String, ThemeError> {
    let mut shared = CustomTheme {
        id: String::new(),
        name: name.to_owned(),
        ..theme.clone()
    };
    if matches!(shared.background, Some(ThemeBackground::File(_))) {
        shared.background = None;
    }
    to_json(&shared)
}

/// The bundled themes (oled, tokyo-night, vibrant-glass), parsed once. A broken asset is
/// logged and left out (a test checks that none is).
pub fn bundled() -> Vec<CustomTheme> {
    static BUNDLED: OnceLock<Vec<CustomTheme>> = OnceLock::new();
    BUNDLED
        .get_or_init(|| {
            const SOURCES: [(&str, &str); 3] = [
                ("oled", include_str!("../../../assets/themes/oled.json")),
                (
                    "tokyo-night",
                    include_str!("../../../assets/themes/tokyo-night.json"),
                ),
                (
                    "vibrant-glass",
                    include_str!("../../../assets/themes/vibrant-glass.json"),
                ),
            ];
            SOURCES
                .iter()
                .filter_map(|(name, text)| match from_json(text) {
                    Ok(theme) => Some(theme),
                    Err(error) => {
                        tracing::warn!(theme = %name, %error, "bundled theme skipped");
                        None
                    }
                })
                .collect()
        })
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Channels within one 8-bit step, alpha within a thousandth.
    fn assert_color(value: &str, r: u8, g: u8, b: u8, a: f32) {
        let color = parse_color(value).unwrap_or_else(|| panic!("{value} should parse"));
        let expected = Color::from_rgba8(r, g, b, a);
        let step = 1.0 / 255.0 + 1e-4;
        assert!((color.r - expected.r).abs() <= step, "{value}: red");
        assert!((color.g - expected.g).abs() <= step, "{value}: green");
        assert!((color.b - expected.b).abs() <= step, "{value}: blue");
        assert!((color.a - expected.a).abs() <= 1e-3, "{value}: alpha");
    }

    fn theme(overrides: &[(&str, &str)]) -> CustomTheme {
        CustomTheme {
            id: "test:theme".to_owned(),
            name: "Test".to_owned(),
            author: String::new(),
            description: String::new(),
            overrides: overrides
                .iter()
                .map(|(token, value)| TokenOverride {
                    token: (*token).to_owned(),
                    value: (*value).to_owned(),
                })
                .collect(),
            background: None,
            glass: false,
            blurred_background: false,
            recipe: None,
        }
    }

    #[test]
    fn parse_color_hex_forms_expand_and_keep_alpha() {
        assert_color("#fff", 255, 255, 255, 1.0);
        assert_color("#0008", 0, 0, 0, f32::from(0x88_u8) / 255.0);
        assert_color("#102030", 0x10, 0x20, 0x30, 1.0);
        assert_color("#10203080", 0x10, 0x20, 0x30, f32::from(0x80_u8) / 255.0);
        assert_color("  #1FC090  ", 0x1f, 0xc0, 0x90, 1.0);
    }

    #[test]
    fn parse_color_rgb_function_takes_numbers_and_percentages() {
        assert_color("rgb(255, 0, 0)", 255, 0, 0, 1.0);
        assert_color("RGB(0 0 255)", 0, 0, 255, 1.0);
        assert_color("rgb(100%, 0%, 50%)", 255, 0, 128, 1.0);
    }

    #[test]
    fn parse_color_rgba_alpha_is_a_unit_or_a_percentage() {
        assert_color("rgba(122, 162, 247, 0.3)", 122, 162, 247, 0.3);
        assert_color("rgba(0, 0, 0, 50%)", 0, 0, 0, 0.5);
        assert_color("rgb(72 222 233 / 0.5)", 72, 222, 233, 0.5);
    }

    #[test]
    fn parse_color_bare_triplet_is_opaque() {
        assert_color("72, 222, 233", 72, 222, 233, 1.0);
    }

    #[test]
    fn parse_color_garbage_and_out_of_range_is_none() {
        for value in [
            "",
            "blue",
            "#12",
            "#12345",
            "#gggggg",
            "rgb(300, 0, 0)",
            "rgba(0, 0, 0, 2)",
            "rgb(0, 0)",
            "1 2 3",
            "1, 2",
            "var(--cpd-color-gray-100)",
        ] {
            assert!(parse_color(value).is_none(), "{value:?} should not parse");
        }
    }

    #[test]
    fn apply_sets_semantic_token() {
        let base = Tokens::light();
        let red = theme(&[("cpd-color-text-primary", "#ff0000")]);
        let out = apply(&base, &[&red]);
        assert_eq!(out.colors.text_primary, parse_color("#ff0000").unwrap());
        assert_eq!(out.colors.gray_100, base.colors.gray_100);
    }

    #[test]
    fn apply_primitive_cascades_to_alias() {
        // text-primary and icon-primary both resolve to gray-1400 in light.
        let base = Tokens::light();
        let blue = theme(&[("cpd-color-gray-1400", "#0000ff")]);
        let out = apply(&base, &[&blue]);
        let expected = parse_color("#0000ff").unwrap();
        assert_eq!(out.colors.gray_1400, expected);
        assert_eq!(out.colors.text_primary, expected);
        assert_eq!(out.colors.icon_primary, expected);
    }

    #[test]
    fn apply_later_theme_wins() {
        let first = theme(&[("cpd-color-gray-1400", "#111111")]);
        let second = theme(&[("cpd-color-gray-1400", "#222222")]);
        let out = apply(&Tokens::light(), &[&first, &second]);
        assert_eq!(out.colors.gray_1400, parse_color("#222222").unwrap());
        let out = apply(&Tokens::light(), &[&second, &first]);
        assert_eq!(out.colors.gray_1400, parse_color("#111111").unwrap());
    }

    #[test]
    fn apply_skips_unknown_token_and_keeps_the_rest() {
        let base = Tokens::light();
        let mixed = theme(&[
            ("cpd-color-nope", "#000000"),
            ("cpd-color-gray-1400", "#333333"),
        ]);
        let valid = theme(&[("cpd-color-gray-1400", "#333333")]);
        let out = apply(&base, &[&mixed]);
        assert_eq!(out.colors, apply(&base, &[&valid]).colors);
    }

    #[test]
    fn apply_skips_unreadable_colour() {
        let base = Tokens::light();
        let bad = theme(&[("cpd-color-gray-1400", "not a colour")]);
        assert_eq!(apply(&base, &[&bad]).colors, base.colors);
    }

    #[test]
    fn apply_rebuilds_shadows_from_new_colours() {
        let blue = theme(&[("cpd-color-gray-1400", "#0000ff")]);
        let out = apply(&Tokens::light(), &[&blue]);
        assert_eq!(out.shadow, Shadows::from_colors(&out.colors));
        assert_eq!(out.shadow.raised.color.b, 1.0);
    }

    #[test]
    fn unknown_tokens_lists_names_the_app_does_not_know() {
        let mixed = theme(&[
            ("cpd-color-text-primary", "#ffffff"),
            ("cpd-color-nope", "#000000"),
            ("--cpd-color-also-nope", "#000000"),
        ]);
        assert_eq!(
            unknown_tokens(&mixed),
            vec!["cpd-color-nope", "--cpd-color-also-nope"]
        );
    }

    #[test]
    fn from_json_refuses_theme_without_usable_override() {
        let text =
            r##"{"id":"x","name":"x","overrides":[{"token":"cpd-color-nope","value":"#000"}]}"##;
        assert!(matches!(from_json(text), Err(ThemeError::Empty)));
        assert!(matches!(from_json("{ not json"), Err(ThemeError::Json(_))));
    }

    #[test]
    fn from_json_defaults_optional_fields() {
        let text = r##"{"id":"x","name":"X","overrides":[{"token":"cpd-color-gray-100","value":"#000"}]}"##;
        let parsed = from_json(text).unwrap();
        assert_eq!(parsed.author, "");
        assert_eq!(parsed.background, None);
        assert!(!parsed.glass);
        assert!(!parsed.blurred_background);
    }

    #[test]
    fn json_round_trip_keeps_theme() {
        let mut original = theme(&[("cpd-color-gray-100", "rgba(1, 2, 3, 0.5)")]);
        original.background = Some(ThemeBackground::File(PathBuf::from("/tmp/bg.png")));
        original.glass = true;
        let text = to_json(&original).unwrap();
        assert_eq!(from_json(&text).unwrap(), original);

        original.background = Some(ThemeBackground::Gradient {
            from: "#000000".to_owned(),
            to: "#ffffff".to_owned(),
        });
        assert_eq!(from_json(&to_json(&original).unwrap()).unwrap(), original);
    }

    #[cfg(unix)]
    #[test]
    fn to_json_refuses_a_file_path_that_is_not_utf8() {
        use std::os::unix::ffi::OsStrExt;
        let mut original = theme(&[("cpd-color-gray-100", "#000")]);
        let path = std::ffi::OsStr::from_bytes(b"/tmp/\xff.png");
        original.background = Some(ThemeBackground::File(PathBuf::from(path)));
        assert!(matches!(to_json(&original), Err(ThemeError::Write(_))));
    }

    #[test]
    fn from_json_refuses_gradient_with_unreadable_colour() {
        let text = r##"{"id":"x","name":"x","overrides":[{"token":"cpd-color-gray-100","value":"#000"}],"background":{"Gradient":{"from":"rgb(1, 2, 3)","to":"blue"}}}"##;
        assert!(matches!(
            from_json(text),
            Err(ThemeError::Gradient(colour)) if colour == "blue"
        ));
    }

    #[test]
    fn apply_explicit_semantic_token_survives_later_primitive() {
        // text-primary and icon-primary both resolve to gray-1400 in light.
        let semantic = theme(&[("cpd-color-text-primary", "#ff0000")]);
        let primitive = theme(&[("cpd-color-gray-1400", "#0000ff")]);
        let out = apply(&Tokens::light(), &[&semantic, &primitive]);
        assert_eq!(out.colors.text_primary, parse_color("#ff0000").unwrap());
        assert_eq!(out.colors.icon_primary, parse_color("#0000ff").unwrap());
        assert_eq!(out.colors.gray_1400, parse_color("#0000ff").unwrap());
    }

    /// A theme with a file background, to check the path of an import.
    fn with_file(path: PathBuf) -> CustomTheme {
        let mut file = theme(&[("cpd-color-gray-100", "#000")]);
        file.background = Some(ThemeBackground::File(path));
        file
    }

    /// A fresh data folder under the system temp dir, with an empty `themes` folder in it.
    fn data_folder(name: &str) -> PathBuf {
        let data =
            std::env::temp_dir().join(format!("lattice-theme-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&data);
        fs::create_dir_all(data.join("themes")).unwrap();
        data
    }

    #[test]
    fn check_file_background_accepts_only_the_themes_folder() {
        let data = data_folder("containment");
        fs::create_dir_all(data.join("other")).unwrap();
        fs::create_dir_all(data.join("themes-evil")).unwrap();
        for file in [
            data.join("themes").join("bg.png"),
            data.join("other").join("bg.png"),
            data.join("themes-evil").join("bg.png"),
        ] {
            fs::write(file, b"x").unwrap();
        }
        let check = |path: PathBuf| check_file_background(&data, &with_file(path));
        assert!(check(data.join("themes").join("bg.png")).is_ok());
        for outside in [
            data.join("other").join("bg.png"),
            data.join("themes-evil").join("bg.png"),
            data.join("themes").join("..").join("bg.png"),
            PathBuf::from("themes/bg.png"),
        ] {
            assert!(
                matches!(check(outside.clone()), Err(ThemeError::BackgroundOutside)),
                "{}",
                outside.display()
            );
        }
        let gradient = theme(&[("cpd-color-gray-100", "#000")]);
        assert!(check_file_background(&data, &gradient).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn check_file_background_refuses_symlinks_and_unresolvable_paths() {
        use std::os::unix::fs::symlink;
        let data = data_folder("symlinks");
        let themes = data.join("themes");
        let outside_dir = data.join("outside");
        fs::create_dir_all(&outside_dir).unwrap();
        fs::write(outside_dir.join("bg.png"), b"x").unwrap();
        fs::write(data.join("outside.png"), b"x").unwrap();
        fs::write(themes.join("real.png"), b"x").unwrap();
        symlink(data.join("missing.png"), themes.join("dangling.png")).unwrap();
        symlink(data.join("missing-dir"), themes.join("dangling-dir")).unwrap();
        symlink(data.join("outside.png"), themes.join("link.png")).unwrap();
        symlink(&outside_dir, themes.join("link-dir")).unwrap();
        symlink(themes.join("real.png"), themes.join("inside-link.png")).unwrap();
        for bad in [
            themes.join("dangling.png"),
            themes.join("dangling-dir").join("bg.png"),
            themes.join("link.png"),
            themes.join("link-dir").join("bg.png"),
            themes.join("inside-link.png"),
        ] {
            assert!(
                matches!(
                    check_file_background(&data, &with_file(bad.clone())),
                    Err(ThemeError::BackgroundOutside)
                ),
                "{}",
                bad.display()
            );
        }
        assert!(check_file_background(&data, &with_file(themes.join("real.png"))).is_ok());
    }

    #[test]
    fn import_json_refuses_file_background_outside_themes() {
        let data = data_folder("import");
        fs::write(data.join("elsewhere.png"), b"x").unwrap();
        let outside = with_file(data.join("elsewhere.png"));
        assert!(matches!(
            import_json(&to_json(&outside).unwrap(), &data),
            Err(ThemeError::BackgroundOutside)
        ));
        fs::write(data.join("themes").join("bg.png"), b"x").unwrap();
        let inside = with_file(data.join("themes").join("bg.png"));
        assert_eq!(
            import_json(&to_json(&inside).unwrap(), &data).unwrap(),
            inside
        );
    }

    #[test]
    fn from_json_and_import_json_refuse_text_over_one_mib() {
        let big = " ".repeat(MAX_THEME_BYTES + 1);
        let data = data_folder("size");
        assert!(matches!(from_json(&big), Err(ThemeError::TooLarge)));
        assert!(matches!(
            import_json(&big, &data),
            Err(ThemeError::TooLarge)
        ));
    }

    #[test]
    fn bundled_themes_are_three_with_stable_ids() {
        let ids: Vec<String> = bundled().into_iter().map(|t| t.id).collect();
        assert_eq!(
            ids,
            [
                "bundled:oled",
                "bundled:tokyo-night",
                "bundled:vibrant-glass"
            ]
        );
    }

    #[test]
    fn bundled_overrides_are_all_known_tokens() {
        for theme in bundled() {
            assert!(unknown_tokens(&theme).is_empty(), "{}", theme.id);
            assert!(!theme.overrides.is_empty(), "{}", theme.id);
        }
    }

    #[test]
    fn bundled_themes_parse_and_their_values_are_colours() {
        let themes = bundled();
        assert_eq!(themes.len(), 3);
        for theme in themes {
            assert!(unknown_tokens(&theme).is_empty(), "{}", theme.id);
            for part in &theme.overrides {
                assert!(
                    parse_color(&part.value).is_some(),
                    "{}: {} = {:?}",
                    theme.id,
                    part.token,
                    part.value
                );
            }
            if let Some(ThemeBackground::Gradient { from, to }) = &theme.background {
                assert!(parse_color(from).is_some() && parse_color(to).is_some());
            }
        }
    }

    #[test]
    fn bundled_vibrant_glass_is_glass_with_gradient() {
        let themes = bundled();
        let glass = themes
            .iter()
            .find(|t| t.id == "bundled:vibrant-glass")
            .unwrap();
        assert!(glass.glass);
        assert!(matches!(
            glass.background,
            Some(ThemeBackground::Gradient { .. })
        ));
        let oled = themes.iter().find(|t| t.id == "bundled:oled").unwrap();
        assert!(!oled.glass);
        assert_eq!(oled.background, None);
    }
}
