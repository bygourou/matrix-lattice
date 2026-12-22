//! Markdown formatting of the composer's selection (the format bar, F14b). The text operations
//! are pure: [`plan`] says which bytes to replace and what to select afterwards, and
//! [`State::apply_format`](super::State::apply_format) applies it as one undoable edit.
//!
//! The markers follow element-web (`editor/operations.ts`): `**` bold, `*` italics, `~~`
//! strikethrough (GFM: the Markdown body renders it as `<del>`, whereas a typed `<del>` is
//! escaped and shows as text), backticks for code (a fenced block when the selection spans
//! lines), `> ` on each quoted line, and `[text](url)` for a link. A selection already wrapped in its markers
//! is unwrapped instead. With no selection the markers are inserted and the caret goes between
//! them.

use std::ops::Range;

/// A format of the format bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormatAction {
    /// `**text**`.
    Bold,
    /// `*text*`.
    Italics,
    /// `~~text~~`.
    Strikethrough,
    /// `` `text` ``, or a fenced block when the selection spans lines.
    Code,
    /// `> ` before each selected line.
    Quote,
    /// `[text](url)`, with `url` selected.
    Link,
}

/// What a format action does to the text: replace the bytes `range` with `with`, then select
/// `select` of the new text. `select` is relative to `with`, and empty when the caret only goes
/// there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    /// The bytes of the text to replace.
    pub range: Range<usize>,
    /// The new text.
    pub with: String,
    /// The bytes of `with` to select afterwards.
    pub select: Range<usize>,
}

/// The edit `action` makes on `text` with `selection` (a byte range, empty for a caret).
pub fn plan(text: &str, selection: Range<usize>, action: FormatAction) -> Edit {
    match action {
        FormatAction::Bold => wrap(text, selection, "**", "**"),
        FormatAction::Italics => wrap(text, selection, "*", "*"),
        FormatAction::Strikethrough => wrap(text, selection, "~~", "~~"),
        FormatAction::Code => code(text, selection),
        FormatAction::Quote => quote(text, selection),
        FormatAction::Link => link(text, selection),
    }
}

/// Wraps the selection in `prefix` and `suffix`, or unwraps it when it already is. An empty
/// selection gets both markers, with the caret between them.
fn wrap(text: &str, selection: Range<usize>, prefix: &str, suffix: &str) -> Edit {
    let inner = &text[selection.clone()];
    if inner.is_empty() {
        let at = prefix.len();
        return Edit {
            range: selection,
            with: format!("{prefix}{suffix}"),
            select: at..at,
        };
    }
    if let Some(kept) = inner
        .strip_prefix(prefix)
        .and_then(|rest| rest.strip_suffix(suffix))
    {
        return Edit {
            range: selection,
            with: kept.to_owned(),
            select: 0..kept.len(),
        };
    }
    let with = format!("{prefix}{inner}{suffix}");
    Edit {
        range: selection,
        select: 0..with.len(),
        with,
    }
}

/// Inline code, or a fenced block for a selection that spans lines. Inline code uses a fence one
/// backtick longer than the longest run in the selection, so the text can hold backticks.
fn code(text: &str, selection: Range<usize>) -> Edit {
    let inner = &text[selection.clone()];
    if inner.contains('\n') {
        if let Some(body) = inner
            .strip_prefix("```")
            .and_then(|rest| rest.strip_suffix("```"))
        {
            let body = body.strip_prefix('\n').unwrap_or(body);
            let body = body.strip_suffix('\n').unwrap_or(body);
            return Edit {
                range: selection,
                with: body.to_owned(),
                select: 0..body.len(),
            };
        }
        let with = format!("```\n{inner}\n```");
        return Edit {
            range: selection,
            select: 0..with.len(),
            with,
        };
    }
    let longest = longest_backtick_run(inner);
    let fence = "`".repeat(longest.max(1));
    let unwrappable = longest > 0
        && inner.len() > 2 * longest
        && inner.starts_with(&fence)
        && inner.ends_with(&fence);
    let fence = if unwrappable {
        fence
    } else {
        "`".repeat(longest + 1)
    };
    wrap(text, selection, &fence, &fence)
}

/// Each line the selection touches gets `> ` in front. A selection that ends right after a line
/// break does not include the line after it. With no selection, the caret's line is quoted.
fn quote(text: &str, selection: Range<usize>) -> Edit {
    let last = if selection.end > selection.start && text[..selection.end].ends_with('\n') {
        selection.end - 1
    } else {
        selection.end
    };
    let start = text[..selection.start].rfind('\n').map_or(0, |at| at + 1);
    let end = text[last..].find('\n').map_or(text.len(), |at| last + at);
    let with = text[start..end]
        .split('\n')
        .map(|line| format!("> {line}"))
        .collect::<Vec<_>>()
        .join("\n");
    Edit {
        range: start..end,
        select: 0..with.len(),
        with,
    }
}

/// `[text](url)`, with `url` selected so that typing replaces it. A selection that is exactly one
/// such link is unlinked instead: its text stays, selected.
fn link(text: &str, selection: Range<usize>) -> Edit {
    const URL: &str = "url";
    let inner = &text[selection.clone()];
    if let Some(label) = unlinked(inner) {
        return Edit {
            range: selection,
            with: label.to_owned(),
            select: 0..label.len(),
        };
    }
    // `[` is one byte, `](` two.
    let url = 1 + inner.len() + 2;
    Edit {
        range: selection,
        with: format!("[{inner}]({URL})"),
        select: url..url + URL.len(),
    }
}

/// The label of `inner` when it is exactly one Markdown link `[label](url)`: the brackets of the
/// label are balanced (a `\` escapes the next character), the `](` after it is the only one at
/// the top level, and the parentheses of the url are balanced up to the closing `)`.
fn unlinked(inner: &str) -> Option<&str> {
    let body = inner.strip_prefix('[')?;
    let mut depth = 1usize;
    let mut chars = body.char_indices();
    let mut close = None;
    while let Some((at, c)) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(at);
                    break;
                }
            }
            _ => {}
        }
    }
    let close = close?;
    let url = body[close..].strip_prefix("](")?.strip_suffix(')')?;
    if url.contains("](") {
        return None;
    }
    // The `(` of the url is open: its closing `)` is the last character, so no `)` may close it
    // earlier.
    let mut parens = 1usize;
    for c in url.chars() {
        match c {
            '(' => parens += 1,
            ')' => {
                parens -= 1;
                if parens == 0 {
                    return None;
                }
            }
            _ => {}
        }
    }
    Some(&body[..close])
}

/// The length of the longest run of backticks in `text`.
fn longest_backtick_run(text: &str) -> usize {
    let mut longest = 0;
    let mut run = 0;
    for c in text.chars() {
        if c == '`' {
            run += 1;
            longest = longest.max(run);
        } else {
            run = 0;
        }
    }
    longest
}

#[cfg(test)]
mod tests {
    use iced::widget::text_editor::Cursor;

    use super::super::{State, position_of};
    use super::*;

    fn apply(text: &str, selection: Range<usize>, action: FormatAction) -> String {
        let edit = plan(text, selection, action);
        let mut out = text.to_owned();
        out.replace_range(edit.range, &edit.with);
        out
    }

    #[test]
    fn bold_wraps_selection() {
        let edit = plan("say hello now", 4..9, FormatAction::Bold);
        assert_eq!(edit.range, 4..9);
        assert_eq!(edit.with, "**hello**");
        assert_eq!(edit.select, 0..9);
        assert_eq!(
            apply("say hello now", 4..9, FormatAction::Bold),
            "say **hello** now"
        );
    }

    #[test]
    fn bold_toggles_off_when_wrapped() {
        assert_eq!(
            apply("say **hello** now", 4..13, FormatAction::Bold),
            "say hello now"
        );
        let edit = plan("**hi**", 0..6, FormatAction::Bold);
        assert_eq!(edit.select, 0..2, "the unwrapped text is selected");
        assert_eq!(apply("*hi*", 0..4, FormatAction::Italics), "hi");
        assert_eq!(apply("~~x~~", 0..5, FormatAction::Strikethrough), "x");
    }

    #[test]
    fn code_multiline_uses_fence() {
        assert_eq!(apply("a\nb", 0..3, FormatAction::Code), "```\na\nb\n```");
        assert_eq!(apply("```\na\nb\n```", 0..11, FormatAction::Code), "a\nb");
        assert_eq!(apply("x", 0..1, FormatAction::Code), "`x`");
        assert_eq!(apply("`x`", 0..3, FormatAction::Code), "x");
        assert_eq!(apply("a`b", 0..3, FormatAction::Code), "``a`b``");
    }

    #[test]
    fn quote_prefixes_each_line() {
        assert_eq!(
            apply("one\ntwo\nthree", 0..10, FormatAction::Quote),
            "> one\n> two\n> three"
        );
        assert_eq!(
            apply("one\ntwo\nthree", 4..5, FormatAction::Quote),
            "one\n> two\nthree"
        );
        // A selection ending right after a line break keeps the next line out.
        assert_eq!(
            apply("one\ntwo\nthree", 0..4, FormatAction::Quote),
            "> one\ntwo\nthree"
        );
    }

    #[test]
    fn link_selects_url() {
        let edit = plan("see docs now", 4..8, FormatAction::Link);
        let text = apply("see docs now", 4..8, FormatAction::Link);
        assert_eq!(text, "see [docs](url) now");
        // `select` is relative to the new text, which starts at the replaced range.
        let selected =
            &text[edit.range.start + edit.select.start..edit.range.start + edit.select.end];
        assert_eq!(selected, "url");
    }

    #[test]
    fn link_on_a_link_unlinks_it() {
        let text = "see [docs](https://x.org/a(b)) now";
        let start = text.find('[').expect("a link");
        let end = text.find(" now").expect("the end");
        let edit = plan(text, start..end, FormatAction::Link);
        assert_eq!(apply(text, start..end, FormatAction::Link), "see docs now");
        assert_eq!(edit.select, 0..4, "the label is selected");
        let mut state = State::new();
        state.set_text(text);
        select(&mut state, start..end);
        state.apply_format(FormatAction::Link);
        assert_eq!(state.text(), "see docs now");
        assert_eq!(state.selection_range(), 4..8);
    }

    #[test]
    fn link_on_text_with_brackets_still_wraps() {
        assert_eq!(
            apply("[note] now", 0..6, FormatAction::Link),
            "[[note]](url) now"
        );
        assert_eq!(
            apply("[a](b) [c](d)", 0..13, FormatAction::Link),
            "[[a](b) [c](d)](url)"
        );
        // Balanced brackets inside the label: still one link.
        assert_eq!(apply("[a [b] c](d)", 0..12, FormatAction::Link), "a [b] c");
        assert_eq!(
            apply("see [a\\](b)", 4..11, FormatAction::Link),
            "see [[a\\](b)](url)"
        );
    }

    #[test]
    fn format_without_selection_puts_caret_between() {
        let edit = plan("ab", 1..1, FormatAction::Bold);
        assert_eq!(edit.with, "****");
        assert_eq!(edit.select, 2..2);
        let edit = plan("ab", 1..1, FormatAction::Code);
        assert_eq!(edit.with, "``");
        assert_eq!(edit.select, 1..1);
        let edit = plan("ab", 1..1, FormatAction::Strikethrough);
        assert_eq!(edit.select.start, "~~".len());
    }

    /// Selects `range` of the composer's text, anchor first, as a mouse drag would.
    fn select(state: &mut State, range: Range<usize>) {
        let text = state.text();
        state.content.move_to(Cursor {
            position: position_of(&text, range.end),
            selection: Some(position_of(&text, range.start)),
        });
    }

    #[test]
    fn format_without_selection_puts_caret_between_in_the_composer() {
        let mut state = State::new();
        state.set_text("ab");
        select(&mut state, 1..1);
        state.apply_format(FormatAction::Bold);
        assert_eq!(state.text(), "a****b");
        assert_eq!(state.caret_byte(), 3);
        assert_eq!(state.selection_range(), 3..3);
    }

    #[test]
    fn format_selects_the_new_text_in_the_composer() {
        let mut state = State::new();
        state.set_text("say hello");
        select(&mut state, 4..9);
        state.apply_format(FormatAction::Italics);
        assert_eq!(state.text(), "say *hello*");
        assert_eq!(state.selection_range(), 4..11);
    }

    #[test]
    fn format_is_one_undo_step() {
        let mut state = State::new();
        state.set_text("say hello");
        select(&mut state, 4..9);
        state.apply_format(FormatAction::Bold);
        state.apply_format(FormatAction::Quote);
        assert_eq!(state.text(), "> say **hello**");
        let _ = state.update(super::super::Message::Undo);
        assert_eq!(state.text(), "say **hello**");
        let _ = state.update(super::super::Message::Undo);
        assert_eq!(state.text(), "say hello");
    }
}
