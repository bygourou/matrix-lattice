//! Syntax highlighting of code blocks (5.5b), with syntect's bundled grammars.
//!
//! [`highlight`] runs once, when the body is parsed, and gives the segments of each line with
//! the class of their token (a scope, mapped to a [`Token`]). The view only colours them. Long
//! blocks and unknown languages are not highlighted: they are drawn as plain code. A block with
//! no language can be detected from its first line ([`highlight_detected`]).

use std::ops::Range;
use std::sync::LazyLock;

use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxReference, SyntaxSet};

use super::model::{Segment, Token};

/// Most bytes of code highlighted. A longer block is drawn plain.
const MAX_BYTES: usize = 20_000;

/// Most lines of code highlighted. A longer block is drawn plain.
const MAX_LINES: usize = 500;

/// The syntaxes of syntect's defaults, loaded once. The grammars expect a newline at the end
/// of each line, hence the `newlines` set.
static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(SyntaxSet::load_defaults_newlines);

/// The scope prefixes of each token, most specific first within a row. A scope matches when it
/// starts with the prefix, so `string` matches `string.quoted.double.rust`.
static CLASSES: LazyLock<Vec<(Scope, Token)>> = LazyLock::new(|| {
    const TABLE: &[(&str, Token)] = &[
        ("comment", Token::Comment),
        ("string", Token::String),
        ("constant.character", Token::String),
        ("constant.numeric", Token::Number),
        ("constant.language", Token::Keyword),
        ("keyword", Token::Keyword),
        ("storage", Token::Keyword),
        ("entity.name.function", Token::Function),
        ("support.function", Token::Function),
        ("entity.name.type", Token::Type),
        ("entity.name.class", Token::Type),
        ("entity.name.struct", Token::Type),
        ("entity.name.enum", Token::Type),
        ("support.type", Token::Type),
        ("support.class", Token::Type),
    ];
    TABLE
        .iter()
        .filter_map(|&(prefix, token)| Scope::new(prefix).ok().map(|scope| (scope, token)))
        .collect()
});

/// Loads the syntaxes and token classes now, instead of on the first highlight. The first load
/// takes a noticeable time, so a caller that parses bodies off the UI thread can call this at
/// start-up.
pub fn prewarm() {
    LazyLock::force(&SYNTAXES);
    LazyLock::force(&CLASSES);
}

/// The coloured segments of each line of `code`, for the syntax named `language` (a token
/// such as `rust`, or a file extension). `None` when the language is unknown, or the code is
/// too long. A line keeps its segments in order, and joined they give the line back.
pub fn highlight(language: &str, code: &str) -> Option<Vec<Vec<Segment>>> {
    let syntax = SYNTAXES.find_syntax_by_token(language)?;
    highlight_with(syntax, code)
}

/// The coloured segments of `code`, for the syntax its first line names (a shebang such as
/// `#!/bin/bash`, an editor modeline, a `<?php` or `<!DOCTYPE html>` header). `None` when the
/// first line names no syntax, or the code is too long. Only the first line is looked at: code
/// without such a line stays plain.
pub fn highlight_detected(code: &str) -> Option<Vec<Vec<Segment>>> {
    let first_line = code.split('\n').next()?;
    let syntax = SYNTAXES.find_syntax_by_first_line(first_line)?;
    highlight_with(syntax, code)
}

/// The segments of each line of `code` for `syntax`, or `None` when the code is too long.
fn highlight_with(syntax: &SyntaxReference, code: &str) -> Option<Vec<Vec<Segment>>> {
    if code.len() > MAX_BYTES || code.split('\n').count() > MAX_LINES {
        return None;
    }
    let mut state = ParseState::new(syntax);
    let mut stack = ScopeStack::new();
    let mut lines = Vec::new();
    for line in code.split('\n') {
        lines.push(highlight_line(line, &mut state, &mut stack)?);
    }
    Some(lines)
}

/// The segments of one line. The parser state and the scope stack carry over to the next line.
fn highlight_line(
    line: &str,
    state: &mut ParseState,
    stack: &mut ScopeStack,
) -> Option<Vec<Segment>> {
    let with_newline = format!("{line}\n");
    let ops = state.parse_line(&with_newline, &SYNTAXES).ok()?;
    let mut segments: Vec<Segment> = Vec::new();
    let mut start = 0;
    for (index, op) in ops {
        push_segment(
            &mut segments,
            &with_newline,
            line.len(),
            start..index,
            stack,
        );
        // `apply` fails only on a restore with nothing cleared (syntect's `ScopeError`), and then
        // changes nothing: the stack stays as it was. The parser emits a restore only after a
        // clear, so this is not expected; ignoring it keeps the line and its colours.
        let _ = stack.apply(&op);
        start = index;
    }
    push_segment(
        &mut segments,
        &with_newline,
        line.len(),
        start..with_newline.len(),
        stack,
    );
    Some(segments)
}

/// Adds the part of `range` inside the line (before its newline) to `segments`, with the token
/// of the current scope stack. Adjacent parts of one token are merged.
fn push_segment(
    segments: &mut Vec<Segment>,
    text: &str,
    line_len: usize,
    range: Range<usize>,
    stack: &ScopeStack,
) {
    let end = range.end.min(line_len);
    if range.start >= end {
        return;
    }
    let Some(part) = text.get(range.start..end) else {
        return;
    };
    let token = classify(stack.as_slice());
    match segments.last_mut() {
        Some(last) if last.token == token => last.text.push_str(part),
        _ => segments.push(Segment {
            text: part.to_owned(),
            token,
        }),
    }
}

/// The token of a scope stack: the innermost scope that has a class, else plain.
fn classify(scopes: &[Scope]) -> Token {
    scopes
        .iter()
        .rev()
        .find_map(|scope| {
            CLASSES
                .iter()
                .find(|(prefix, _)| prefix.is_prefix_of(*scope))
                .map(|&(_, token)| token)
        })
        .unwrap_or(Token::Plain)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text of a highlighted block, line by line.
    fn joined(lines: &[Vec<Segment>]) -> Vec<String> {
        lines
            .iter()
            .map(|line| line.iter().map(|segment| segment.text.as_str()).collect())
            .collect()
    }

    /// The token of the first segment whose text is `word`, if there is one.
    fn token_of(lines: &[Vec<Segment>], word: &str) -> Option<Token> {
        lines
            .iter()
            .flatten()
            .find(|segment| segment.text == word)
            .map(|segment| segment.token)
    }

    #[test]
    fn rust_keywords_numbers_strings_and_comments_get_their_token() {
        let code = "let x = 42; // hi\nlet s = \"text\";";
        let lines = highlight("rust", code).expect("rust is known");
        assert_eq!(
            joined(&lines),
            vec!["let x = 42; // hi", "let s = \"text\";"]
        );
        assert_eq!(token_of(&lines, "let"), Some(Token::Keyword));
        assert_eq!(token_of(&lines, "42"), Some(Token::Number));
        assert_eq!(token_of(&lines, "\"text\""), Some(Token::String));
        assert!(
            lines[0]
                .iter()
                .any(|segment| segment.token == Token::Comment && segment.text.contains("hi"))
        );
    }

    #[test]
    fn python_is_known_by_its_token() {
        let lines = highlight("python", "def f():\n    return 1").expect("python is known");
        assert_eq!(token_of(&lines, "def"), Some(Token::Keyword));
        assert_eq!(joined(&lines), vec!["def f():", "    return 1"]);
    }

    #[test]
    fn unknown_language_is_not_highlighted() {
        assert!(highlight("unknown", "x").is_none());
        assert!(highlight("", "x").is_none());
    }

    #[test]
    fn long_blocks_are_not_highlighted() {
        let long_line = "a".repeat(MAX_BYTES + 1);
        assert!(highlight("rust", &long_line).is_none());
        let many_lines = "x\n".repeat(MAX_LINES);
        assert!(highlight("rust", &many_lines).is_none());
    }

    #[test]
    fn a_comment_spanning_lines_keeps_its_state() {
        let lines = highlight("rust", "/* one\ntwo */ let a = 1;").expect("rust is known");
        assert_eq!(joined(&lines), vec!["/* one", "two */ let a = 1;"]);
        assert_eq!(lines[1][0].token, Token::Comment);
    }

    #[test]
    fn a_shebang_first_line_names_the_syntax() {
        let lines = highlight_detected("#!/bin/bash\necho \"hi\"").expect("shebang is known");
        assert_eq!(joined(&lines), vec!["#!/bin/bash", "echo \"hi\""]);
        assert_eq!(token_of(&lines, "\"hi\""), Some(Token::String));
    }

    #[test]
    fn code_without_a_recognised_first_line_is_not_detected() {
        assert!(highlight_detected("let x = 1;\nlet y = 2;").is_none());
        assert!(highlight_detected("").is_none());
    }

    #[test]
    fn detection_looks_only_at_the_first_line() {
        assert!(highlight_detected("let x = 1;\n#!/bin/bash").is_none());
    }

    #[test]
    fn plain_words_stay_plain() {
        let lines = highlight("rust", "x").expect("rust is known");
        assert_eq!(token_of(&lines, "x"), Some(Token::Plain));
    }
}
