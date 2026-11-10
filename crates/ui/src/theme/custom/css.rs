//! Best-effort reading of a theme written as CSS, such as the elements-modding themes. Only
//! the `--cpd-*` colour declarations are kept; the rest of the stylesheet is ignored.

use std::collections::HashMap;

use super::{CustomTheme, ThemeError, TokenOverride, ensure_usable, parse_color};

/// How many `var()` lookups a value may chain through.
const MAX_HOPS: usize = 4;

/// Reads `text` as a theme with the id `id`.
///
/// Header comments give the metadata (`@name`, `@author`, `@description`; the name falls back
/// to "Imported theme"). Every `--name: value;` declaration is collected whatever its
/// selector, `var()` references are resolved against them, and the `--cpd-*` declarations
/// whose value comes out as a colour become the overrides, in their first-seen order (the
/// last declaration of a name wins). A reference that cannot be resolved (unknown without a
/// fallback, a cycle, or more than four lookups) skips its declaration. Everything else
/// (images, other variables, non-colour values) is ignored.
pub fn from_css(text: &str, id: String) -> Result<CustomTheme, ThemeError> {
    let (comments, code) = split_comments(text);

    let mut name = None;
    let mut author = None;
    let mut description = None;
    for comment in &comments {
        for line in comment.lines() {
            let line = line.trim().trim_start_matches('*').trim();
            let Some(tag) = line.strip_prefix('@') else {
                continue;
            };
            let (key, value) = tag.split_once(char::is_whitespace).unwrap_or((tag, ""));
            let value = value.trim();
            if value.is_empty() {
                continue;
            }
            let slot = match key {
                "name" => &mut name,
                "author" => &mut author,
                "description" => &mut description,
                _ => continue,
            };
            slot.get_or_insert_with(|| value.to_owned());
        }
    }

    let mut values: HashMap<String, String> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    for (declared_name, value) in declarations(&code) {
        if values
            .insert(declared_name.to_owned(), value.to_owned())
            .is_none()
        {
            order.push(declared_name.to_owned());
        }
    }

    let mut overrides = Vec::new();
    for declared_name in &order {
        let Some(token) = declared_name
            .strip_prefix("--")
            .filter(|token| token.starts_with("cpd-"))
        else {
            continue;
        };
        let Some(declared) = values.get(declared_name) else {
            continue;
        };
        let Some(value) = substitute(declared, &values, 0, &mut vec![declared_name.clone()]) else {
            continue;
        };
        let value = value.trim().to_owned();
        if parse_color(&value).is_some() {
            overrides.push(TokenOverride {
                token: token.to_owned(),
                value,
            });
        }
    }

    let theme = CustomTheme {
        id,
        name: name.unwrap_or_else(|| "Imported theme".to_owned()),
        author: author.unwrap_or_default(),
        description: description.unwrap_or_default(),
        overrides,
        background: None,
        glass: false,
        blurred_background: false,
    };
    ensure_usable(&theme)?;
    Ok(theme)
}

/// The comment bodies of `text`, and `text` with its comments replaced by spaces.
fn split_comments(text: &str) -> (Vec<&str>, String) {
    let mut comments = Vec::new();
    let mut code = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("/*") {
        code.push_str(&rest[..start]);
        code.push(' ');
        let after = &rest[start + 2..];
        match after.find("*/") {
            Some(end) => {
                comments.push(&after[..end]);
                rest = &after[end + 2..];
            }
            None => {
                comments.push(after);
                rest = "";
            }
        }
    }
    code.push_str(rest);
    (comments, code)
}

/// The `--name: value` declarations of `code` (comments already removed), in source order.
/// A declaration name starts after whitespace, `{`, `;` or `}`, so `var(--x)` is not one.
fn declarations(code: &str) -> Vec<(&str, &str)> {
    let mut found = Vec::new();
    let mut pos = 0;
    while let Some(offset) = code[pos..].find("--") {
        let start = pos + offset;
        pos = start + 2;
        let preceded = code[..start].chars().next_back();
        if !preceded.is_none_or(|c| c.is_whitespace() || matches!(c, '{' | ';' | '}')) {
            continue;
        }
        let name_len = code[start..]
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
            .unwrap_or(code.len() - start);
        if name_len <= 2 {
            continue;
        }
        let name = &code[start..start + name_len];
        let Some(after_colon) = code[start + name_len..].trim_start().strip_prefix(':') else {
            continue;
        };
        let end = after_colon.find([';', '}']).unwrap_or(after_colon.len());
        found.push((name, after_colon[..end].trim()));
    }
    found
}

/// `text` with every `var(--name)` and `var(--name, fallback)` replaced by its value, or
/// `None` when a reference cannot be resolved. `hops` counts the lookups already made and
/// `stack` the names being resolved (a name that is seen again is a cycle).
fn substitute(
    text: &str,
    values: &HashMap<String, String>,
    hops: usize,
    stack: &mut Vec<String>,
) -> Option<String> {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("var(") {
        out.push_str(&rest[..start]);
        let inner_start = start + "var(".len();
        let close = closing_paren(&rest[inner_start..])?;
        let inner = &rest[inner_start..inner_start + close];
        rest = &rest[inner_start + close + 1..];
        let (name, fallback) = match inner.split_once(',') {
            Some((name, fallback)) => (name.trim(), Some(fallback.trim())),
            None => (inner.trim(), None),
        };
        out.push_str(&lookup(name, fallback, values, hops, stack)?);
    }
    out.push_str(rest);
    Some(out)
}

/// The value of the variable `name`, or its `fallback` when it is not declared.
fn lookup(
    name: &str,
    fallback: Option<&str>,
    values: &HashMap<String, String>,
    hops: usize,
    stack: &mut Vec<String>,
) -> Option<String> {
    if stack.iter().any(|seen| seen == name) {
        return None;
    }
    match values.get(name) {
        Some(declared) => {
            if hops >= MAX_HOPS {
                return None;
            }
            stack.push(name.to_owned());
            let resolved = substitute(declared, values, hops + 1, stack);
            stack.pop();
            resolved
        }
        None => substitute(fallback?, values, hops, stack),
    }
}

/// The index of the `)` that closes a call whose `(` was just before `text`.
fn closing_paren(text: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (index, c) in text.char_indices() {
        match c {
            '(' => depth += 1,
            ')' if depth == 0 => return Some(index),
            ')' => depth -= 1,
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(css: &str) -> Result<CustomTheme, ThemeError> {
        from_css(css, "imported:test".to_owned())
    }

    /// The overrides of a theme as `(token, value)` pairs.
    fn pairs(theme: &CustomTheme) -> Vec<(&str, &str)> {
        theme
            .overrides
            .iter()
            .map(|part| (part.token.as_str(), part.value.as_str()))
            .collect()
    }

    #[test]
    fn from_css_reads_header_comment() {
        let css = "/**\n * @name OLED\n * @author someone\n * @description Pure black.\n */\n\
                   :root { --cpd-color-gray-100: #000000; }";
        let theme = read(css).unwrap();
        assert_eq!(theme.id, "imported:test");
        assert_eq!(theme.name, "OLED");
        assert_eq!(theme.author, "someone");
        assert_eq!(theme.description, "Pure black.");
        assert_eq!(pairs(&theme), [("cpd-color-gray-100", "#000000")]);
    }

    #[test]
    fn from_css_missing_name_falls_back_to_imported_theme() {
        let theme = read(":root { --cpd-color-gray-100: #000000; }").unwrap();
        assert_eq!(theme.name, "Imported theme");
        assert_eq!(theme.author, "");
        assert!(theme.background.is_none());
        assert!(!theme.glass);
    }

    #[test]
    fn from_css_resolves_var_with_fallback() {
        let css = ":root {
            --brand: #123456;
            --cpd-color-gray-100: var(--brand);
            --cpd-color-gray-200: var(--missing, #654321);
            --cpd-color-gray-300: var(--missing, var(--brand));
        }";
        assert_eq!(
            pairs(&read(css).unwrap()),
            [
                ("cpd-color-gray-100", "#123456"),
                ("cpd-color-gray-200", "#654321"),
                ("cpd-color-gray-300", "#123456"),
            ]
        );
    }

    #[test]
    fn from_css_resolves_rgb_var_and_triplets() {
        let css = ":root {
            --vg-bg: 0, 0, 0;
            --vg-opacity: 0.5;
            --vg-accent: rgb(72, 222, 233);
            --t: 1, 2, 3;
            --cpd-color-bg-canvas-default: rgba(var(--vg-bg), var(--vg-opacity));
            --cpd-color-bg-accent-rest: var(--vg-accent);
            --cpd-color-gray-400: 72, 222, 233;
            --cpd-color-gray-500: rgb(var(--t));
        }";
        assert_eq!(
            pairs(&read(css).unwrap()),
            [
                ("cpd-color-bg-canvas-default", "rgba(0, 0, 0, 0.5)"),
                ("cpd-color-bg-accent-rest", "rgb(72, 222, 233)"),
                ("cpd-color-gray-400", "72, 222, 233"),
                ("cpd-color-gray-500", "rgb(1, 2, 3)"),
            ]
        );
    }

    #[test]
    fn from_css_cycle_is_skipped() {
        let css = ":root {
            --a: var(--b);
            --b: var(--a);
            --cpd-color-gray-100: var(--a);
            --cpd-color-gray-300: var(--cpd-color-gray-300);
            --cpd-color-gray-200: #ffffff;
        }";
        assert_eq!(
            pairs(&read(css).unwrap()),
            [("cpd-color-gray-200", "#ffffff")]
        );
    }

    #[test]
    fn from_css_var_chain_stops_after_four_lookups() {
        let four = ":root {
            --cpd-color-gray-100: var(--f1);
            --f1: var(--f2); --f2: var(--f3); --f3: var(--f4); --f4: #ffffff;
        }";
        assert_eq!(
            pairs(&read(four).unwrap()),
            [("cpd-color-gray-100", "#ffffff")]
        );

        let five = ":root {
            --cpd-color-gray-100: var(--f1);
            --f1: var(--f2); --f2: var(--f3); --f3: var(--f4); --f4: var(--f5);
            --f5: #ffffff;
            --cpd-color-gray-200: #000000;
        }";
        assert_eq!(
            pairs(&read(five).unwrap()),
            [("cpd-color-gray-200", "#000000")]
        );
    }

    #[test]
    fn from_css_ignores_non_token_declarations() {
        let css = ".mx_Foo {
            background: url('https://example.com/a.png') !important;
            --vg-bg-url: url('https://example.com/b.jpg');
            --cpd-font-size-body: 12px;
            --cpd-color-gray-100: #000000;
        }";
        assert_eq!(
            pairs(&read(css).unwrap()),
            [("cpd-color-gray-100", "#000000")]
        );
    }

    #[test]
    fn from_css_last_declaration_of_a_name_wins() {
        let css =
            ":root { --cpd-color-gray-100: #000000; } body { --cpd-color-gray-100: #ffffff; }";
        assert_eq!(
            pairs(&read(css).unwrap()),
            [("cpd-color-gray-100", "#ffffff")]
        );
    }

    #[test]
    fn from_css_commented_out_declaration_is_ignored() {
        let css = ":root { /* --cpd-color-gray-100: #000000; */ --cpd-color-gray-200: #fff; }";
        assert_eq!(pairs(&read(css).unwrap()), [("cpd-color-gray-200", "#fff")]);
    }

    #[test]
    fn from_css_without_known_colour_is_empty() {
        assert!(matches!(
            read(":root { --vg-window-name: \"Vibrant\"; }"),
            Err(ThemeError::Empty)
        ));
        assert!(matches!(
            read(":root { --cpd-color-nope: #000000; }"),
            Err(ThemeError::Empty)
        ));
    }
}
