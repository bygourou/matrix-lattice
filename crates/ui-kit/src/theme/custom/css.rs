//! Best-effort reading of a theme written as CSS, such as the elements-modding themes. Only
//! the `--cpd-*` colour declarations are kept; the rest of the stylesheet is ignored.

use std::collections::HashMap;

use super::{CustomTheme, MAX_THEME_BYTES, ThemeError, TokenOverride, ensure_usable, parse_color};

/// The longest theme name read from a header, in characters. A longer one is cut.
const MAX_NAME_CHARS: usize = 256;
/// The longest author or description read from a header, in characters. A longer one is cut.
const MAX_TEXT_CHARS: usize = 1024;
/// How many `var()` lookups a value may chain through.
const MAX_HOPS: usize = 4;
/// How deeply `var()` calls may nest, in fallbacks or in the values they look up. A deeper
/// declaration is skipped.
const MAX_NESTING: usize = 8;
/// The longest resolved value. A longer one (after `var()` substitution) is skipped.
const MAX_VALUE_LEN: usize = 256;
/// The work a whole stylesheet may cost in `var()` resolution, in bytes scanned (plus a fixed
/// cost per lookup). Past it the remaining declarations are skipped, so that a hostile file
/// cannot make the reading slow.
const MAX_WORK: usize = 4 << 20;

/// Reads `text` as a theme with the id `id`.
///
/// Header comments give the metadata (`@name`, `@author`, `@description`; the name falls back
/// to "Imported theme"). Every `--name: value;` declaration is collected whatever its
/// selector, `var()` references are resolved against them, and the `--cpd-*` declarations
/// whose value comes out as a colour become the overrides, in their first-seen order (the
/// last declaration of a name wins). A trailing `!important` is dropped. Comments and the
/// contents of strings are not syntax. A reference that cannot be resolved (unknown without a
/// fallback, a cycle, more than four lookups, more than eight nested calls, or a value longer
/// than 256 characters) skips its declaration. Everything else (images, other variables,
/// non-colour values) is ignored. The theme has no background: a CSS theme never sets one. A
/// text larger than [`MAX_THEME_BYTES`] is refused with [`ThemeError::TooLarge`]. The header
/// name is cut to 256 characters, and the author and description to 1024.
pub fn from_css(text: &str, id: String) -> Result<CustomTheme, ThemeError> {
    if text.len() > MAX_THEME_BYTES {
        return Err(ThemeError::TooLarge);
    }
    let (comments, code) = scan(text);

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
            let (slot, limit) = match key {
                "name" => (&mut name, MAX_NAME_CHARS),
                "author" => (&mut author, MAX_TEXT_CHARS),
                "description" => (&mut description, MAX_TEXT_CHARS),
                _ => continue,
            };
            slot.get_or_insert_with(|| value.chars().take(limit).collect());
        }
    }

    let mut values: HashMap<String, String> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    for (declared_name, value) in declarations(&code) {
        let value = strip_important(value).to_owned();
        if values.insert(declared_name.to_owned(), value).is_none() {
            order.push(declared_name.to_owned());
        }
    }

    let mut resolver = Resolver {
        values: &values,
        stack: Vec::new(),
        work: 0,
    };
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
        resolver.stack = vec![declared_name.clone()];
        let Some(resolved) = resolver.substitute(declared, 0, 0) else {
            continue;
        };
        let value = strip_important(&resolved);
        if parse_color(value).is_some() {
            overrides.push(TokenOverride {
                token: token.to_owned(),
                value: value.to_owned(),
            });
        }
    }
    if resolver.work > MAX_WORK {
        tracing::warn!(theme = %id, "theme work budget spent, the remaining declarations were skipped");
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
        recipe: None,
    };
    ensure_usable(&theme)?;
    Ok(theme)
}

/// The comment bodies of `text`, and the code of `text`: `text` with every comment, and the
/// contents of every string (quotes kept), blanked to spaces. A `;`, `{`, `}`, `--` or `/*` that
/// sits in a comment or a string is therefore never read as syntax. A string ends at its closing
/// quote (a backslash escapes the next character) or at the end of its line.
fn scan(text: &str) -> (Vec<&str>, String) {
    let bytes = text.as_bytes();
    let mut comments = Vec::new();
    let mut code = String::with_capacity(text.len());
    // Where the text not yet copied to `code` starts.
    let mut plain = 0;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            quote @ (b'"' | b'\'') => {
                let mut end = i + 1;
                while end < bytes.len() && bytes[end] != quote && bytes[end] != b'\n' {
                    end += if bytes[end] == b'\\' { 2 } else { 1 };
                }
                let end = end.min(bytes.len());
                let closed = bytes.get(end) == Some(&quote);
                code.push_str(&text[plain..=i]);
                code.push_str(&" ".repeat(end - i - 1));
                if closed {
                    code.push(char::from(quote));
                }
                plain = if closed { end + 1 } else { end };
                i = plain;
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                code.push_str(&text[plain..i]);
                code.push(' ');
                let body = i + 2;
                let (body_end, next) = match text[body..].find("*/") {
                    Some(offset) => (body + offset, body + offset + 2),
                    None => (bytes.len(), bytes.len()),
                };
                comments.push(&text[body..body_end]);
                plain = next;
                i = next;
            }
            _ => i += 1,
        }
    }
    code.push_str(&text[plain..]);
    (comments, code)
}

/// The `--name: value` declarations of `code` (comments and strings already blanked), in source
/// order. A declaration name starts after whitespace, `{`, `;` or `}`, so `var(--x)` is not one.
/// The value of a declaration is not searched again for declarations.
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
        let name_end = start + name_len;
        let Some(after_colon) = code[name_end..].trim_start().strip_prefix(':') else {
            continue;
        };
        let end = after_colon.find([';', '}']).unwrap_or(after_colon.len());
        found.push((&code[start..name_end], after_colon[..end].trim()));
        pos = code.len() - after_colon.len() + end;
    }
    found
}

/// `value` without a trailing `!important` (any case, spaces allowed around the `!`), and
/// trimmed.
fn strip_important(value: &str) -> &str {
    let value = value.trim();
    match value.rfind('!') {
        Some(bang) if value[bang + 1..].trim().eq_ignore_ascii_case("important") => {
            value[..bang].trim_end()
        }
        _ => value,
    }
}

/// Resolves `var()` references against the declared values.
struct Resolver<'a> {
    values: &'a HashMap<String, String>,
    /// The names being resolved, to spot a cycle.
    stack: Vec<String>,
    /// The work done so far, in bytes scanned plus a fixed cost per call, against [`MAX_WORK`].
    work: usize,
}

impl Resolver<'_> {
    /// `text` with every `var(--name)` and `var(--name, fallback)` replaced by its value, or
    /// `None` when a reference cannot be resolved, when the calls nest deeper than
    /// [`MAX_NESTING`], when the result would be longer than [`MAX_VALUE_LEN`], or when the
    /// work budget is spent. `hops` counts the declared values looked up so far, and `depth` the
    /// `var()` calls that enclose `text`.
    fn substitute(&mut self, text: &str, hops: usize, depth: usize) -> Option<String> {
        self.work += text.len() + 16;
        if self.work > MAX_WORK {
            return None;
        }
        let mut out = String::new();
        let mut rest = text;
        while let Some(start) = find_var_call(rest) {
            push_capped(&mut out, &rest[..start])?;
            if depth >= MAX_NESTING {
                return None;
            }
            let inner_start = start + "var(".len();
            let close = closing_paren(&rest[inner_start..])?;
            let inner = &rest[inner_start..inner_start + close];
            rest = &rest[inner_start + close + 1..];
            let (name, fallback) = match inner.split_once(',') {
                Some((name, fallback)) => (name.trim(), Some(fallback.trim())),
                None => (inner.trim(), None),
            };
            push_capped(&mut out, &self.lookup(name, fallback, hops, depth + 1)?)?;
        }
        push_capped(&mut out, rest)?;
        Some(out)
    }

    /// The value of the variable `name`, or its `fallback` when it is not declared. `depth` is
    /// the nesting of the `var()` call itself.
    fn lookup(
        &mut self,
        name: &str,
        fallback: Option<&str>,
        hops: usize,
        depth: usize,
    ) -> Option<String> {
        if self.stack.iter().any(|seen| seen == name) {
            return None;
        }
        let values = self.values;
        match values.get(name) {
            Some(declared) => {
                if hops >= MAX_HOPS {
                    return None;
                }
                self.stack.push(name.to_owned());
                let resolved = self.substitute(declared, hops + 1, depth);
                self.stack.pop();
                resolved
            }
            None => self.substitute(fallback?, hops, depth),
        }
    }
}

/// Appends `text` to `out`, or returns `None` when the result would be longer than
/// [`MAX_VALUE_LEN`]. The check comes before the copy, so a long text is never copied.
fn push_capped(out: &mut String, text: &str) -> Option<()> {
    if out.len() + text.len() > MAX_VALUE_LEN {
        return None;
    }
    out.push_str(text);
    Some(())
}

/// The byte index of the first `var(` call in `text`, in any case. A `var(` that follows an
/// identifier character (ASCII letter or digit, `-`, `_`, or a non-ASCII byte) is part of a
/// longer name (`somevar(`), so it is not a call.
fn find_var_call(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    bytes
        .windows(4)
        .enumerate()
        .find(|&(start, window)| {
            window.eq_ignore_ascii_case(b"var(")
                && (start == 0 || !is_identifier_byte(bytes[start - 1]))
        })
        .map(|(start, _)| start)
}

/// Whether `byte` can be part of a CSS identifier (ASCII letters, digits, `-` and `_`, or any
/// byte of a non-ASCII character).
fn is_identifier_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_') || byte >= 0x80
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

    /// A stylesheet with one declaration `value` and one valid colour after it.
    fn css_with(value: &str) -> String {
        format!(":root {{ --cpd-color-gray-100: {value}; --cpd-color-gray-200: #fff; }}")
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

    #[test]
    fn from_css_semicolon_and_comment_in_string_are_not_syntax() {
        let css = r#"a::before { content: "a;b /* x */"; --cpd-color-gray-100: #000; }"#;
        assert_eq!(pairs(&read(css).unwrap()), [("cpd-color-gray-100", "#000")]);
    }

    #[test]
    fn from_css_strings_and_comments_hide_declarations() {
        let css = r#":root { --cpd-color-gray-200: #fff; }
            a { content: '}'; --cpd-color-gray-300: #111; }
            b::after { content: "--cpd-color-gray-400: #222"; }
            c { content: "\"; --cpd-color-gray-500: #333"; --cpd-color-gray-100: #000; }
            d { /* don't */ --cpd-color-gray-600: #444; }"#;
        assert_eq!(
            pairs(&read(css).unwrap()),
            [
                ("cpd-color-gray-200", "#fff"),
                ("cpd-color-gray-300", "#111"),
                ("cpd-color-gray-100", "#000"),
                ("cpd-color-gray-600", "#444"),
            ]
        );
    }

    #[test]
    fn from_css_strips_important() {
        let css = ":root {
            --cpd-color-gray-100: #000 !important;
            --a: #fff ! IMPORTANT;
            --cpd-color-gray-200: var(--a);
            --cpd-color-gray-300: var(--missing, #123 !important);
        }";
        assert_eq!(
            pairs(&read(css).unwrap()),
            [
                ("cpd-color-gray-100", "#000"),
                ("cpd-color-gray-200", "#fff"),
                ("cpd-color-gray-300", "#123"),
            ]
        );
    }

    #[test]
    fn from_css_nesting_up_to_eight_calls_resolves_nine_do_not() {
        let nested = |levels: usize| {
            let mut value = "#ffffff".to_owned();
            for _ in 0..levels {
                value = format!("var(--missing, {value})");
            }
            value
        };
        assert_eq!(
            pairs(&read(&css_with(&nested(8))).unwrap()),
            [
                ("cpd-color-gray-100", "#ffffff"),
                ("cpd-color-gray-200", "#fff"),
            ]
        );
        assert_eq!(
            pairs(&read(&css_with(&nested(9))).unwrap()),
            [("cpd-color-gray-200", "#fff")]
        );
    }

    #[test]
    fn from_css_ten_thousand_unclosed_var_calls_are_skipped() {
        let css = css_with(&"var(".repeat(10_000));
        assert_eq!(
            pairs(&read(&css).unwrap()),
            [("cpd-color-gray-200", "#fff")]
        );
    }

    #[test]
    fn from_css_ten_thousand_nested_var_calls_are_skipped() {
        let value = format!("{}#fff{}", "var(--m, ".repeat(10_000), ")".repeat(10_000));
        assert_eq!(
            pairs(&read(&css_with(&value)).unwrap()),
            [("cpd-color-gray-200", "#fff")]
        );
    }

    #[test]
    fn from_css_unbalanced_parens_are_skipped() {
        for value in [
            "var(--a, #fff))",
            "var(--a",
            "#fff)",
            "var(--a, var(--b, #fff)",
            "rgb(1, 2, 3",
        ] {
            assert_eq!(
                pairs(&read(&css_with(value)).unwrap()),
                [("cpd-color-gray-200", "#fff")],
                "{value}"
            );
        }
    }

    #[test]
    fn from_css_megabyte_text_is_too_large() {
        let big = format!("#{}", "0".repeat(1 << 20));
        let css = format!(":root {{ --cpd-color-gray-100: {big}; }}");
        assert!(matches!(read(&css), Err(ThemeError::TooLarge)));
    }

    #[test]
    fn from_css_long_value_is_skipped() {
        // About 300 KB per value: the text is under the 1 MiB cap, and each value is over 256
        // characters once substituted.
        let big = format!("#{}", "0".repeat(300 << 10));
        let css = format!(
            ":root {{ --a: {big}; --cpd-color-gray-100: var(--a); --cpd-color-gray-200: {big}; --cpd-color-gray-300: #000; }}"
        );
        assert_eq!(
            pairs(&read(&css).unwrap()),
            [("cpd-color-gray-300", "#000")]
        );
    }

    #[test]
    fn from_css_string_ending_in_backslash_at_end_of_input_is_skipped() {
        let good = css_with("#000");
        let css = format!("{good}\n:root {{ --cpd-color-gray-300: \"abc\\");
        assert_eq!(
            pairs(&read(&css).unwrap()),
            [
                ("cpd-color-gray-100", "#000"),
                ("cpd-color-gray-200", "#fff")
            ]
        );
    }

    #[test]
    fn from_css_backslash_before_multibyte_char_is_skipped() {
        let good = css_with("#000");
        let css = format!("{good}\n:root {{ --cpd-color-gray-300: \"\\é\"; }}");
        assert_eq!(
            pairs(&read(&css).unwrap()),
            [
                ("cpd-color-gray-100", "#000"),
                ("cpd-color-gray-200", "#fff")
            ]
        );
    }

    #[test]
    fn from_css_var_call_is_case_insensitive_and_not_part_of_a_name() {
        let css = ":root {
            --x: #000;
            --cpd-color-gray-100: VAR(--x);
            --cpd-color-gray-200: somevar(--x);
        }";
        assert_eq!(pairs(&read(css).unwrap()), [("cpd-color-gray-100", "#000")]);
    }

    #[test]
    fn find_var_call_matches_whole_word_in_any_case() {
        assert_eq!(find_var_call("VAR(--x)"), Some(0));
        assert_eq!(find_var_call("a Var(--x)"), Some(2));
        assert_eq!(find_var_call("somevar(--x)"), None);
        assert_eq!(find_var_call("x-var(--x)"), None);
        assert_eq!(find_var_call("_var(--x)"), None);
        assert_eq!(find_var_call("é var(--x)"), Some(3));
        assert_eq!(find_var_call("éevar(--x)"), None);
        assert_eq!(find_var_call("va"), None);
        assert_eq!(find_var_call(""), None);
    }

    #[test]
    fn from_css_header_metadata_is_cut_on_char_boundaries() {
        let name = "é".repeat(300);
        let author = "ü".repeat(1500);
        let description = "ö".repeat(1500);
        let css = format!(
            "/**\n * @name {name}\n * @author {author}\n * @description {description}\n */\n{}",
            css_with("#000")
        );
        let theme = read(&css).unwrap();
        assert_eq!(theme.name.chars().count(), 256);
        assert_eq!(theme.author.chars().count(), 1024);
        assert_eq!(theme.description.chars().count(), 1024);
        assert!(theme.name.chars().all(|c| c == 'é'));
        assert!(theme.author.chars().all(|c| c == 'ü'));
        assert!(theme.description.chars().all(|c| c == 'ö'));
    }

    #[test]
    fn from_css_repeated_lookups_of_a_long_value_are_capped() {
        let long = "1".repeat(200);
        let css = format!(
            ":root {{ --x: {long}; --cpd-color-gray-100: {}; --cpd-color-gray-200: #fff; }}",
            "var(--x) ".repeat(10_000)
        );
        assert_eq!(
            pairs(&read(&css).unwrap()),
            [("cpd-color-gray-200", "#fff")]
        );
    }

    #[test]
    fn from_css_total_work_is_bounded() {
        // `--mid` is 8 000 bytes (1 000 calls of 8 bytes), so each `--cpd-color-bomb-N` costs about
        // 8 016 units to look `--mid` up, plus 1 000 lookups of `--z` at 16 units each: about
        // 24 000 per declaration. The 4 MiB budget runs out after about 175 declarations, and the
        // rest are skipped. `--cpd-color-gray-900` comes after them, so it must be absent.
        let mut css = String::from(":root { --cpd-color-gray-100: #000; --z: ; --mid: ");
        css.push_str(&"var(--z)".repeat(1000));
        css.push_str("; ");
        for index in 0..1000 {
            css.push_str(&format!("--cpd-color-bomb-{index}: var(--mid); "));
        }
        css.push_str("--cpd-color-gray-900: #fff; }");
        assert_eq!(
            pairs(&read(&css).unwrap()),
            [("cpd-color-gray-100", "#000")]
        );
    }
}
