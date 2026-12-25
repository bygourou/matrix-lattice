//! Splitting a long message into parts under a character limit. Splits prefer a paragraph break,
//! then a sentence break or a line break, then a word break, and only cut inside a word when no
//! boundary fits. Fenced code blocks are kept whole when they fit; a block that is longer than a
//! part is cut at line boundaries and the fence is reopened and closed in every part.

/// The segments of a message: plain text and fenced code blocks.
enum Segment {
    Plain(String),
    Fence {
        open: String,
        inner: String,
        close: String,
        marker: char,
        len: usize,
    },
}

/// Whether `max_chars` fits `text`.
pub fn fits(text: &str, max_chars: usize) -> bool {
    text.chars().count() <= max_chars
}

/// Splits `text` into parts of at most `max_chars` characters (the counter, when shown, counts
/// in the limit). An already-short message comes back as one part without counter.
pub fn split_parts(text: &str, max_chars: usize, show_counter: bool) -> Vec<String> {
    let max_chars = max_chars.max(1);
    if text.is_empty() {
        return Vec::new();
    }
    if fits(text, max_chars) {
        return vec![text.to_owned()];
    }
    let mut limit = max_chars;
    let mut parts = split_text(text, limit);
    if show_counter {
        for _ in 0..8 {
            let count = parts.len().max(1);
            let digits = count.to_string().len();
            let suffix = 4 + 2 * digits;
            let next = max_chars.saturating_sub(suffix).max(1);
            if next == limit {
                break;
            }
            limit = next;
            let fresh = split_text(text, limit);
            let stable = fresh == parts;
            parts = fresh;
            if stable {
                break;
            }
        }
        let total = parts.len();
        for (index, part) in parts.iter_mut().enumerate() {
            let trimmed = part.trim_end_matches('\n');
            let separator = if ends_with_fence(trimmed) { "\n" } else { " " };
            *part = format!("{trimmed}{separator}({}/{})", index + 1, total);
        }
    }
    parts
}

/// The number of parts [`split_parts`] would send.
pub fn part_count(text: &str, max_chars: usize, show_counter: bool) -> usize {
    split_parts(text, max_chars, show_counter).len().max(1)
}

/// Whether `text` ends with a closing code fence line.
fn ends_with_fence(text: &str) -> bool {
    let last = text.rsplit('\n').next().unwrap_or_default();
    let indent = last.len() - last.trim_start_matches(' ').len();
    if indent > 3 {
        return false;
    }
    let rest = &last[indent..];
    let Some(marker) = rest.chars().next() else {
        return false;
    };
    if marker != '`' && marker != '~' {
        return false;
    }
    let run = rest.chars().take_while(|c| *c == marker).count();
    run >= 3 && rest[run..].trim().is_empty()
}

/// Splits without adding the counter.
fn split_text(text: &str, max_chars: usize) -> Vec<String> {
    let max_chars = max_chars.max(1);
    let mut parts = Vec::new();
    let mut current = String::new();
    for segment in parse_segments(text) {
        match segment {
            Segment::Plain(plain) => {
                append_plain(&mut parts, &mut current, &plain, max_chars);
            }
            Segment::Fence {
                open,
                inner,
                close,
                marker,
                len,
            } => {
                let synthetic = format!("{}\n", marker.to_string().repeat(len));
                let close_text = if close.is_empty() {
                    synthetic.as_str()
                } else {
                    close.as_str()
                };
                let block = format!("{open}{inner}{close_text}");
                if block.chars().count() <= max_chars {
                    if !current.is_empty()
                        && current.chars().count() + block.chars().count() > max_chars
                    {
                        flush(&mut parts, &mut current);
                    }
                    current.push_str(&block);
                } else {
                    flush(&mut parts, &mut current);
                    match split_fence(&open, &inner, close_text, max_chars) {
                        Some(pieces) => {
                            if let Some((last, rest)) = pieces.split_last() {
                                parts.extend(rest.iter().cloned());
                                current.push_str(last);
                            }
                        }
                        None => append_plain(&mut parts, &mut current, &block, max_chars),
                    }
                }
            }
        }
    }
    flush(&mut parts, &mut current);
    parts
}

/// Appends plain text to `current`, flushing parts at boundaries until it fits.
fn append_plain(parts: &mut Vec<String>, current: &mut String, mut plain: &str, max_chars: usize) {
    while !plain.is_empty() {
        let used = current.chars().count();
        let available = max_chars.saturating_sub(used);
        if available == 0 {
            flush(parts, current);
            plain = plain.trim_start_matches(char::is_whitespace);
            continue;
        }
        if plain.chars().count() <= available {
            current.push_str(plain);
            break;
        }
        let (cut, boundary) = best_cut(plain, available);
        let cut = cut.max(1).min(plain.len());
        if !plain.is_char_boundary(cut) {
            let mut safe = cut;
            while safe > 0 && !plain.is_char_boundary(safe) {
                safe -= 1;
            }
            current.push_str(&plain[..safe]);
            plain = &plain[safe..];
        } else {
            let piece = &plain[..cut];
            let piece = if boundary {
                piece.trim_end_matches(char::is_whitespace)
            } else {
                piece
            };
            current.push_str(piece);
            plain = &plain[cut..];
            if boundary {
                plain = plain.trim_start_matches(char::is_whitespace);
            }
        }
        if current.is_empty() {
            continue;
        }
        flush(parts, current);
    }
}

/// Pushes the current part, with its trailing whitespace removed, when it is not empty.
fn flush(parts: &mut Vec<String>, current: &mut String) {
    let trimmed = current.trim_end_matches(char::is_whitespace);
    if !trimmed.is_empty() {
        parts.push(trimmed.to_owned());
    }
    current.clear();
}

/// The best byte cut of `text` within `max_chars` characters: after a paragraph break, else
/// after a sentence or line break, else before a word break, else at the character limit.
fn best_cut(text: &str, max_chars: usize) -> (usize, bool) {
    let limit = byte_at_char(text, max_chars);
    let prefix = &text[..limit];
    if let Some(at) = last_paragraph(prefix) {
        return (at, true);
    }
    let mut sentence = None;
    for (index, c) in prefix.char_indices() {
        let after = index + c.len_utf8();
        let next = text.get(after..).and_then(|rest| rest.chars().next());
        if c == '\n' {
            sentence = Some(after);
        } else if matches!(c, '.' | '!' | '?' | '…')
            && next.is_none_or(char::is_whitespace)
            && after > 0
        {
            sentence = Some(index + c.len_utf8());
        }
    }
    if let Some(at) = sentence.filter(|at| *at > 0) {
        return (at, true);
    }
    let word = prefix
        .char_indices()
        .filter(|(index, c)| *index > 0 && c.is_whitespace())
        .map(|(index, _)| index)
        .next_back();
    if let Some(at) = word {
        return (at, true);
    }
    (limit.max(1), false)
}

/// The byte index of the last paragraph break (a blank line) in `prefix`, starting after 0.
fn last_paragraph(prefix: &str) -> Option<usize> {
    let mut search = prefix;
    let mut offset = 0;
    let mut found = None;
    while let Some(at) = search.find("\n\n") {
        let absolute = offset + at;
        if absolute > 0 {
            found = Some(absolute);
        }
        offset += at + 2;
        search = &search[at + 2..];
    }
    found
}

/// The byte offset of the `index`-th character, or the length when there are fewer.
fn byte_at_char(text: &str, index: usize) -> usize {
    text.char_indices()
        .nth(index)
        .map_or(text.len(), |(at, _)| at)
}

/// Splits the segments of `text`.
fn parse_segments(text: &str) -> Vec<Segment> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut segments = Vec::new();
    let mut plain = String::new();
    let mut at = 0;
    while at < lines.len() {
        let line = lines[at];
        let no_newline = line.trim_end_matches(['\n', '\r']);
        let Some((marker, len)) = fence_open(no_newline) else {
            plain.push_str(line);
            at += 1;
            continue;
        };
        let open = line.to_owned();
        at += 1;
        let mut inner = String::new();
        let mut close = String::new();
        while at < lines.len() {
            let next = lines[at];
            let next_no_newline = next.trim_end_matches(['\n', '\r']);
            if fence_close(next_no_newline, marker, len) {
                close = next.to_owned();
                at += 1;
                break;
            }
            inner.push_str(next);
            at += 1;
        }
        if !plain.is_empty() {
            segments.push(Segment::Plain(std::mem::take(&mut plain)));
        }
        segments.push(Segment::Fence {
            open,
            inner,
            close,
            marker,
            len,
        });
    }
    if !plain.is_empty() {
        segments.push(Segment::Plain(plain));
    }
    segments
}

/// A line that opens a fenced code block: up to three spaces, then at least three backticks or
/// tildes. Returns the fence character and its run length.
fn fence_open(line: &str) -> Option<(char, usize)> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return None;
    }
    let rest = &line[indent..];
    let marker = rest.chars().next()?;
    if marker != '`' && marker != '~' {
        return None;
    }
    let len = rest.chars().take_while(|c| *c == marker).count();
    if len < 3 {
        return None;
    }
    if marker == '`' && rest[len..].contains('`') {
        return None;
    }
    Some((marker, len))
}

/// Whether a line closes a fenced block opened with `marker` repeated `len` times.
fn fence_close(line: &str, marker: char, len: usize) -> bool {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return false;
    }
    let rest = &line[indent..];
    let run = rest.chars().take_while(|c| *c == marker).count();
    run >= len && rest[run..].trim().is_empty()
}

/// Splits a fenced block that is longer than a part. Every piece keeps the opening and closing
/// fence lines, and is cut at line boundaries inside the code when possible.
fn split_fence(open: &str, inner: &str, close: &str, max_chars: usize) -> Option<Vec<String>> {
    let overhead = open.chars().count() + close.chars().count();
    let open_extra = usize::from(!open.ends_with('\n') && !inner.is_empty());
    let overhead = overhead.checked_add(open_extra)?.checked_add(2)?;
    if overhead > max_chars {
        return None;
    }
    let available = max_chars.checked_sub(overhead)?.checked_add(1)?;
    if available == 0 {
        return None;
    }
    if inner.chars().count() <= available {
        let one = fenced_part(open, inner, close);
        return (one.chars().count() <= max_chars).then_some(vec![one]);
    }
    let mut pieces = Vec::new();
    let mut rest = inner;
    while !rest.is_empty() {
        if rest.chars().count() <= available {
            let piece = fenced_part(open, rest, close);
            if piece.chars().count() > max_chars {
                return None;
            }
            pieces.push(piece);
            break;
        }
        let limit = byte_at_char(rest, available);
        let prefix = &rest[..limit];
        let cut = prefix.rfind('\n').map_or(limit, |at| at + 1);
        let cut = if cut == 0 { limit } else { cut };
        let (piece_text, tail) = rest.split_at(cut);
        let piece = fenced_part(open, piece_text, close);
        if piece.chars().count() > max_chars {
            return None;
        }
        pieces.push(piece);
        rest = tail;
    }
    Some(pieces)
}

/// One piece of a fenced block: the fence reopened, the text, then the fence closed.
fn fenced_part(open: &str, inner: &str, close: &str) -> String {
    let mut out = String::with_capacity(open.len() + inner.len() + close.len() + 2);
    out.push_str(open);
    if !out.ends_with('\n') && !inner.is_empty() {
        out.push('\n');
    }
    out.push_str(inner);
    if !inner.is_empty() && !inner.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(close);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_text_is_one_part_without_counter() {
        assert_eq!(split_parts("hello", 10, true), vec!["hello"]);
    }

    #[test]
    fn prefers_paragraph_then_sentence_then_word() {
        let text = "First line here. Second sentence here and more words to reach the limit.";
        let parts = split_parts(text, 30, false);
        assert!(
            parts.iter().all(|part| part.chars().count() <= 30),
            "{parts:?}"
        );
        assert_eq!(parts[0], "First line here.");
        assert_eq!(parts[1], "Second sentence here and more");

        let paragraph = "Alpha beta gamma.\n\nDelta epsilon zeta is a long paragraph.";
        let parts = split_parts(paragraph, 30, false);
        assert_eq!(parts[0], "Alpha beta gamma.");
        assert!(parts[1].starts_with("Delta epsilon"), "{parts:?}");

        let words = "alpha beta gamma delta epsilon zeta";
        let parts = split_parts(words, 14, false);
        assert_eq!(parts[0], "alpha beta");
        assert!(
            parts.iter().all(|part| part.chars().count() <= 14),
            "{parts:?}"
        );
    }

    #[test]
    fn counter_is_added_and_counts_in_the_limit() {
        let text = "one two three four five six seven eight nine ten";
        let parts = split_parts(text, 24, true);
        let total = parts.len();
        assert!(total > 1, "{parts:?}");
        for (index, part) in parts.iter().enumerate() {
            assert!(
                part.ends_with(&format!("({}/{total})", index + 1)),
                "{parts:?}"
            );
            assert!(part.chars().count() <= 24, "{parts:?}");
        }
    }

    #[test]
    fn keeps_a_fitting_code_block_whole() {
        let text = "Text before.\n\n```rust\nlet x = 1;\nlet y = 2;\n```\n\nText after.";
        let parts = split_parts(text, 45, false);
        assert!(
            parts
                .iter()
                .any(|part| part.contains("```rust\nlet x = 1;\nlet y = 2;\n```")),
            "{parts:?}"
        );
    }

    #[test]
    fn long_code_block_is_split_and_every_part_reopens_and_closes_the_fence() {
        let code = (0..12)
            .map(|i| format!("let value_{i:02} = {i};"))
            .collect::<Vec<_>>()
            .join("\n");
        let text = format!("```rust\n{code}\n```");
        let parts = split_parts(&text, 40, false);
        assert!(parts.len() > 1, "{parts:?}");
        for part in &parts {
            assert!(part.starts_with("```rust\n"), "{part:?}");
            assert!(part.trim_end().ends_with("```"), "{part:?}");
            assert!(part.chars().count() <= 40, "{part:?}");
        }
    }

    #[test]
    fn counter_after_a_code_fence_goes_on_its_own_line() {
        let code = (0..8)
            .map(|i| format!("let value_{i:02} = {i};"))
            .collect::<Vec<_>>()
            .join("\n");
        let text = format!("```rust\n{code}\n```");
        let parts = split_parts(&text, 48, true);
        assert!(parts.len() > 1, "{parts:?}");
        let total = parts.len();
        for (index, part) in parts.iter().enumerate() {
            assert!(part.chars().count() <= 48, "{part:?}");
            let last = part.lines().last().unwrap_or_default();
            assert_eq!(last, format!("({}/{})", index + 1, total), "{part:?}");
            assert!(part.lines().any(|line| line.trim() == "```"), "{part:?}");
        }
    }

    #[test]
    fn fence_lines_longer_than_the_limit_fall_back_to_plain_splitting() {
        let opening = format!("```{}", "rust".repeat(12));
        let text = format!("{opening}\nlet x = 1;\n```\nmore text here");
        let parts = split_parts(&text, 20, false);
        assert!(parts.len() > 1, "{parts:?}");
        assert!(
            parts.iter().all(|part| part.chars().count() <= 20),
            "{parts:?}"
        );
    }

    #[test]
    fn hard_cuts_a_long_word_on_a_character_boundary() {
        let text = "é".repeat(25);
        let parts = split_parts(&text, 10, false);
        assert_eq!(parts, vec!["é".repeat(10), "é".repeat(10), "é".repeat(5)]);
    }
}
