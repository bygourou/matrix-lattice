//! The selection model of a rich text (5.5c), without iced: caret positions in the lines of a
//! [`Doc`](super::Doc), the selection between two of them, the text it copies, and the rules that
//! split text into clusters and words.
//!
//! The view turns each hard line of the document into a [`Line`] (see `flow`) and draws what this
//! module selects. A [`Pos`] is a line index and a byte offset in the line's text, always on a
//! cluster boundary, so a caret never splits an emoji or a letter with its accent.
//!
//! Bidi limit: a selection is a range of bytes in the logical order of the text, and so is the
//! copy. The highlight is drawn from the visual bounds of the paragraph, so a range across mixed
//! left-to-right and right-to-left text can light up a set of runs that is not one contiguous
//! stretch on screen. The copy stays right. Pinned by `the_copy_of_mixed_direction_text_is_logical`.

use std::ops::Range;

/// A caret position: a line of the document and a byte offset in the text of that line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pos {
    pub line: usize,
    pub byte: usize,
}

/// A hard line of the document, as selection sees it: a paragraph line, the first line of a list
/// item, a code line, or a rule (which has no text).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Line {
    /// The marker copied before the text (`• `, `3. `). It is drawn outside the text.
    pub prefix: String,
    /// The text, as drawn. Hidden spoilers are in it, so that their width is the real one.
    pub text: String,
    /// Byte ranges of `text` that copy as other text, in order and without overlap: a hidden
    /// spoiler copies as its placeholder, a pill as its label.
    pub copies: Vec<(Range<usize>, String)>,
    /// Index of the top-level block the line belongs to. A triple click selects the block.
    pub block: usize,
    /// Whether an empty line still counts when copied (the lines of a code block do).
    pub keep_empty: bool,
}

/// A selection: the caret where it started (`anchor`) and where it is now (`focus`), in either
/// order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    pub anchor: Pos,
    pub focus: Pos,
}

impl Selection {
    /// Whether nothing is selected.
    pub fn is_empty(&self) -> bool {
        self.anchor == self.focus
    }

    /// The start and the end of the selection, in document order.
    pub fn range(&self) -> (Pos, Pos) {
        if self.anchor <= self.focus {
            (self.anchor, self.focus)
        } else {
            (self.focus, self.anchor)
        }
    }

    /// The bytes of line `index` (whose text is `line.text`) that the selection covers, if any.
    pub fn covered(&self, index: usize, line: &Line) -> Option<Range<usize>> {
        let (start, end) = self.range();
        if index < start.line || index > end.line {
            return None;
        }
        let from = if index == start.line { start.byte } else { 0 };
        let to = if index == end.line {
            end.byte
        } else {
            line.text.len()
        };
        (from < to).then_some(from..to)
    }
}

/// The text the selection copies. Lines are joined by a newline. A line contributes its marker
/// when the selection covers its start, its text with the copies applied (a hidden spoiler is
/// its placeholder, never its text), and a line with no text only when it is a code line that
/// the selection covers whole. A selection that ends at the start of a line does not take that
/// line.
pub fn selected_text(lines: &[Line], selection: Selection) -> String {
    if selection.is_empty() {
        return String::new();
    }
    let Some(last_index) = lines.len().checked_sub(1) else {
        return String::new();
    };
    let (start, end) = selection.range();
    let mut out: Vec<String> = Vec::new();
    let last = end.line.min(last_index);
    for (index, line) in lines.iter().enumerate().take(last + 1).skip(start.line) {
        if index == end.line && end.byte == 0 && index != start.line {
            continue;
        }
        let from = if index == start.line { start.byte } else { 0 };
        let to = if index == end.line {
            end.byte
        } else {
            line.text.len()
        };
        let mut piece = String::new();
        if from == 0 {
            piece.push_str(&line.prefix);
        }
        if from < to {
            copy_span(line, from..to, &mut piece);
        }
        let whole = from == 0 && to == line.text.len();
        if piece.is_empty() && !(line.keep_empty && whole) {
            continue;
        }
        out.push(piece);
    }
    out.join("\n")
}

/// The text `line` shows once copied, without its marker: the copies applied, so a hidden
/// spoiler reads as its placeholder. Used for what the widget reports to ui-dump.
pub fn copy_text(line: &Line) -> String {
    let mut out = String::new();
    copy_span(line, 0..line.text.len(), &mut out);
    out
}

/// Appends the copy of the bytes `range` of the text of `line`.
fn copy_span(line: &Line, range: Range<usize>, out: &mut String) {
    let mut at = range.start;
    for (hidden, copy) in &line.copies {
        if hidden.end <= at || hidden.start >= range.end {
            continue;
        }
        let cut = hidden.start.clamp(at, range.end);
        push_text(out, &line.text, at..cut);
        out.push_str(copy);
        at = hidden.end.clamp(at, range.end);
    }
    push_text(out, &line.text, at..range.end);
}

/// Appends `text[range]`, or nothing when the range is empty or not on char boundaries.
fn push_text(out: &mut String, text: &str, range: Range<usize>) {
    if range.start < range.end
        && let Some(piece) = text.get(range)
    {
        out.push_str(piece);
    }
}

/// The selection of the whole document.
pub fn select_all(lines: &[Line]) -> Selection {
    match lines.len().checked_sub(1) {
        None => Selection {
            anchor: Pos::default(),
            focus: Pos::default(),
        },
        Some(last) => Selection {
            anchor: Pos::default(),
            focus: Pos {
                line: last,
                byte: lines[last].text.len(),
            },
        },
    }
}

/// The selection of the top-level block that line `line` belongs to, from its start to its end.
/// `None` when there is no such line.
pub fn select_block(lines: &[Line], line: usize) -> Option<Selection> {
    let block = lines.get(line)?.block;
    let first = lines.iter().position(|l| l.block == block)?;
    let last = lines.iter().rposition(|l| l.block == block)?;
    Some(Selection {
        anchor: Pos {
            line: first,
            byte: 0,
        },
        focus: Pos {
            line: last,
            byte: lines[last].text.len(),
        },
    })
}

/// Brings `pos` into the document: a line that does not exist becomes the end of the last one,
/// and a byte offset is moved to the nearest cluster boundary within its line.
pub fn clamp(lines: &[Line], pos: Pos) -> Pos {
    let Some(last) = lines.len().checked_sub(1) else {
        return Pos::default();
    };
    let line = pos.line.min(last);
    let text = &lines[line].text;
    let byte = if pos.line > last {
        text.len()
    } else {
        snap(text, pos.byte)
    };
    Pos { line, byte }
}

/// The cluster boundary nearest to `byte` in `text` (a tie goes to the earlier one). Never past
/// the end of `text`.
pub fn snap(text: &str, byte: usize) -> usize {
    let byte = byte.min(text.len());
    for range in clusters(text) {
        if byte <= range.start {
            return range.start;
        }
        if byte < range.end {
            return if byte - range.start <= range.end - byte {
                range.start
            } else {
                range.end
            };
        }
    }
    text.len()
}

/// The clusters of `text`, the user-perceived characters: a base character with its combining
/// marks and variation selectors, an emoji with its skin tone or its ZWJ sequence, a pair of
/// regional indicators (a flag), a keycap, a CR LF pair. An approximation of the grapheme rules
/// (UAX #29) for the scripts a chat message uses; it never splits a cluster the rules join.
pub fn clusters(text: &str) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    let mut prev: Option<char> = None;
    // Regional indicators in the current cluster: a flag is exactly two.
    let mut regional = 0usize;
    for (at, ch) in text.char_indices() {
        let end = at + ch.len_utf8();
        let joins = prev.is_some_and(|p| joins(p, ch, regional));
        match out.last_mut() {
            Some(last) if joins => last.end = end,
            _ => {
                out.push(at..end);
                regional = 0;
            }
        }
        if is_regional(ch) {
            regional += 1;
        }
        prev = Some(ch);
    }
    out
}

/// Whether `cur` continues the cluster whose last character is `prev` and which holds
/// `regional` regional indicators so far.
fn joins(prev: char, cur: char, regional: usize) -> bool {
    if prev == '\r' && cur == '\n' {
        return true;
    }
    if prev.is_control() || cur.is_control() {
        return false;
    }
    if prev == ZWJ || cur == ZWJ || is_extend(cur) {
        return true;
    }
    if is_hangul_join(prev, cur) {
        return true;
    }
    is_regional(prev) && is_regional(cur) && regional == 1
}

const ZWJ: char = '\u{200D}';

/// Characters that attach to the cluster before them: combining marks (Latin, Hebrew, Arabic,
/// Devanagari, Thai), the zero width non-joiner, variation selectors, skin tone modifiers, and the
/// tags of a flag sequence.
fn is_extend(ch: char) -> bool {
    matches!(
        ch as u32,
        0x0300..=0x036F
            | 0x0483..=0x0489
            | 0x0591..=0x05C7
            | 0x064B..=0x065F
            | 0x0900..=0x0903
            | 0x093A..=0x094F
            | 0x0951..=0x0957
            | 0x0962..=0x0963
            | 0x0E31
            | 0x0E34..=0x0E3A
            | 0x0E47..=0x0E4E
            | 0x1AB0..=0x1AFF
            | 0x1DC0..=0x1DFF
            | 0x200C
            | 0x20D0..=0x20FF
            | 0xFE00..=0xFE0F
            | 0xFE20..=0xFE2F
            | 0x1F3FB..=0x1F3FF
            | 0xE0020..=0xE007F
            | 0xE0100..=0xE01EF
    )
}

/// Whether `prev` and `cur` are two Hangul jamo or syllables that one cluster holds (UAX #29 GB6
/// to GB8): a leading jamo with a vowel or a trailing jamo, a vowel with a vowel or a trailing
/// jamo. A precomposed LV syllable takes a vowel or a trailing jamo; an LVT syllable is final.
fn is_hangul_join(prev: char, cur: char) -> bool {
    let syllable = |x: u32| (0xAC00..=0xD7A3).contains(&x);
    let lv = |x: u32| syllable(x) && (x - 0xAC00).is_multiple_of(28);
    let leading = |x: u32| (0x1100..=0x115F).contains(&x);
    let vowel = |x: u32| (0x1160..=0x11A7).contains(&x);
    let trailing = |x: u32| (0x11A8..=0x11FF).contains(&x);
    let (p, c) = (prev as u32, cur as u32);
    (leading(p) && (leading(c) || vowel(c) || syllable(c)))
        || ((vowel(p) || lv(p)) && (vowel(c) || trailing(c)))
        || (trailing(p) && trailing(c))
}

fn is_regional(ch: char) -> bool {
    matches!(ch as u32, 0x1F1E6..=0x1F1FF)
}

/// The class of a word, for a double click.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    Space,
    Word,
    Symbol,
    /// A character that is a word on its own: CJK ideographs, kana, emoji.
    Single,
}

fn class_of(cluster: &str) -> Class {
    let Some(ch) = cluster.chars().next() else {
        return Class::Space;
    };
    if ch.is_whitespace() {
        Class::Space
    } else if is_single(ch) {
        Class::Single
    } else if ch.is_alphanumeric() || ch == '_' {
        Class::Word
    } else {
        Class::Symbol
    }
}

/// CJK ideographs and kana, and the emoji blocks: each is a word of its own, as in Element.
/// Hangul is not here, it is written with spaces.
fn is_single(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3040..=0x30FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0x20000..=0x2FFFF
            | 0x1F000..=0x1FAFF
            | 0x2600..=0x27BF
    )
}

/// The word around `byte` in `text`, as a byte range on cluster boundaries. A run of letters and
/// digits is one word, a run of spaces one run, a run of punctuation one run; a CJK character or
/// an emoji is a word of its own. Empty text gives `0..0`.
pub fn word_at(text: &str, byte: usize) -> Range<usize> {
    let parts = clusters(text);
    let Some(last) = parts.len().checked_sub(1) else {
        return 0..0;
    };
    let index = parts
        .iter()
        .position(|range| range.end > byte)
        .unwrap_or(last);
    let class_at = |range: &Range<usize>| text.get(range.clone()).map_or(Class::Space, class_of);
    let class = class_at(&parts[index]);
    let (mut first, mut end) = (index, index);
    if class != Class::Single {
        while first > 0 && class_at(&parts[first - 1]) == class {
            first -= 1;
        }
        while end < last && class_at(&parts[end + 1]) == class {
            end += 1;
        }
    }
    parts[first].start..parts[end].end
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str) -> Line {
        Line {
            text: text.to_owned(),
            ..Line::default()
        }
    }

    fn at(line: usize, byte: usize) -> Pos {
        Pos { line, byte }
    }

    fn sel(anchor: Pos, focus: Pos) -> Selection {
        Selection { anchor, focus }
    }

    #[test]
    fn a_selection_is_normalised_and_knows_its_empty_state() {
        let forward = sel(at(0, 1), at(2, 3));
        let backward = sel(at(2, 3), at(0, 1));
        assert_eq!(forward.range(), backward.range());
        assert_eq!(forward.range(), (at(0, 1), at(2, 3)));
        assert!(sel(at(1, 1), at(1, 1)).is_empty());
        assert!(!forward.is_empty());
    }

    #[test]
    fn covered_bytes_are_clipped_to_each_line() {
        let lines = [line("alpha"), line("beta"), line("gamma")];
        let s = sel(at(0, 2), at(2, 3));
        assert_eq!(s.covered(0, &lines[0]), Some(2..5));
        assert_eq!(s.covered(1, &lines[1]), Some(0..4));
        assert_eq!(s.covered(2, &lines[2]), Some(0..3));
        assert_eq!(s.covered(3, &lines[2]), None);
        // The end line is not taken when the selection ends at its start.
        assert_eq!(sel(at(0, 0), at(1, 0)).covered(1, &lines[1]), None);
    }

    #[test]
    fn selected_text_joins_lines_with_newlines() {
        let lines = [line("Alice"), line("Hello world"), line("tail")];
        let s = sel(at(0, 0), at(2, 4));
        assert_eq!(selected_text(&lines, s), "Alice\nHello world\ntail");
    }

    #[test]
    fn selected_text_cuts_the_first_and_last_lines() {
        let lines = [line("Alice"), line("Hello world")];
        assert_eq!(selected_text(&lines, sel(at(0, 2), at(1, 5))), "ice\nHello");
        // Backwards too.
        assert_eq!(selected_text(&lines, sel(at(1, 5), at(0, 2))), "ice\nHello");
    }

    #[test]
    fn a_selection_ending_at_a_line_start_leaves_that_line_out() {
        let lines = [line("one"), line("two")];
        assert_eq!(selected_text(&lines, sel(at(0, 0), at(1, 0))), "one");
    }

    #[test]
    fn list_markers_are_copied_when_the_selection_covers_the_start() {
        let mut item = line("first");
        item.prefix = "• ".to_owned();
        let mut ordered = line("second");
        ordered.prefix = "2. ".to_owned();
        let lines = [item, ordered];
        assert_eq!(
            selected_text(&lines, sel(at(0, 0), at(1, 6))),
            "• first\n2. second"
        );
        // A selection that starts inside the text does not take the marker.
        assert_eq!(selected_text(&lines, sel(at(0, 2), at(0, 5))), "rst");
    }

    #[test]
    fn copies_replace_hidden_spoilers_and_pills() {
        // "[spoiler] then" copies as the placeholder, and the pill copies as its label.
        let mut para = line(" Alice and secret ");
        para.copies = vec![(1..6, "label".to_owned())];
        let full = sel(at(0, 0), at(0, para.text.len()));
        assert_eq!(selected_text(&[para.clone()], full), " label and secret ");

        let mut hidden = line("xsecret!");
        hidden.copies = vec![(1..7, "[spoiler]".to_owned())];
        // A selection that starts inside the hidden text still copies the placeholder once.
        let inside = sel(at(0, 3), at(0, 8));
        assert_eq!(selected_text(&[hidden.clone()], inside), "[spoiler]!");
        let text = selected_text(&[hidden], sel(at(0, 0), at(0, 8)));
        assert_eq!(text, "x[spoiler]!");
        assert!(!text.contains("secret"));
    }

    #[test]
    fn a_code_line_is_copied_even_when_empty() {
        let code = |text: &str| Line {
            keep_empty: true,
            ..line(text)
        };
        let lines = [code("fn main() {"), code(""), code("}")];
        assert_eq!(
            selected_text(&lines, select_all(&lines)),
            "fn main() {\n\n}"
        );
        // A paragraph's empty line is left out, as in the plain text.
        let plain = [line("a"), line(""), line("b")];
        assert_eq!(selected_text(&plain, select_all(&plain)), "a\nb");
    }

    #[test]
    fn an_empty_selection_or_document_copies_nothing() {
        let lines = [line("text")];
        assert_eq!(selected_text(&lines, sel(at(0, 2), at(0, 2))), "");
        assert_eq!(selected_text(&[], sel(at(0, 0), at(3, 3))), "");
        assert_eq!(select_all(&[]), sel(at(0, 0), at(0, 0)));
        assert_eq!(select_block(&[], 0), None);
    }

    #[test]
    fn select_all_and_select_block_cover_the_lines() {
        let mut a = line("one");
        a.block = 0;
        let mut b = line("two");
        b.block = 1;
        let mut c = line("three");
        c.block = 1;
        let lines = [a, b, c];
        assert_eq!(select_all(&lines), sel(at(0, 0), at(2, 5)));
        assert_eq!(select_block(&lines, 1), Some(sel(at(1, 0), at(2, 5))));
        assert_eq!(select_block(&lines, 7), None);
    }

    #[test]
    fn clamp_moves_positions_into_the_document() {
        let lines = [line("abc"), line("de")];
        assert_eq!(clamp(&lines, at(5, 9)), at(1, 2));
        assert_eq!(clamp(&lines, at(0, 99)), at(0, 3));
        assert_eq!(clamp(&[], at(3, 3)), at(0, 0));
    }

    #[test]
    fn clusters_keep_joined_characters_together() {
        // Family: man ZWJ woman ZWJ girl is one cluster.
        let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
        assert_eq!(clusters(family), vec![0..family.len()]);
        // Accent: e and its combining acute.
        assert_eq!(clusters("e\u{0301}x"), vec![0..3, 3..4]);
        // Skin tone and variation selector.
        let wave = "\u{1F44B}\u{1F3FD}";
        assert_eq!(clusters(wave), vec![0..wave.len()]);
        let heart = "\u{2764}\u{FE0F}";
        assert_eq!(clusters(heart), vec![0..heart.len()]);
        // CR LF.
        assert_eq!(clusters("\r\na"), vec![0..2, 2..3]);
    }

    #[test]
    fn combining_marks_of_other_scripts_stay_with_their_base() {
        // Devanagari ka with vowel sign i.
        assert_eq!(clusters("\u{0915}\u{093F}"), vec![0..6]);
        // Thai ko kai with the upper vowel mark.
        assert_eq!(clusters("\u{0E01}\u{0E34}"), vec![0..6]);
        // Zero width non-joiner after a letter.
        assert_eq!(clusters("a\u{200C}b"), vec![0..4, 4..5]);
    }

    #[test]
    fn hangul_jamo_join_into_syllables() {
        // Leading, vowel and trailing jamo make one syllable.
        assert_eq!(clusters("\u{1100}\u{1161}\u{11A8}"), vec![0..9]);
        // An LV syllable takes a trailing jamo.
        assert_eq!(clusters("\u{AC00}\u{11A8}"), vec![0..6]);
        // An LVT syllable is final: a vowel after it starts a new cluster.
        assert_eq!(clusters("\u{AC01}\u{1161}"), vec![0..3, 3..6]);
    }

    #[test]
    fn the_copy_of_a_zwj_emoji_is_the_whole_sequence() {
        let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
        let text = format!("a {family} b");
        let lines = [line(&text)];
        assert_eq!(selected_text(&lines, select_all(&lines)), text);
        // A caret in the middle of the sequence is snapped to its start by `clamp`, so the copy
        // takes the whole sequence.
        let inside = sel(clamp(&lines, at(0, 4)), at(0, 2 + family.len()));
        assert_eq!(selected_text(&lines, inside), family);
    }

    #[test]
    fn the_copy_of_mixed_direction_text_is_logical() {
        // Pins the bidi limit documented at the top of this module: the copy follows the logical
        // order of the bytes, whatever the visual order of the runs.
        let text = "abc \u{05E9}\u{05DC}\u{05D5}\u{05DD} def";
        let lines = [line(text)];
        assert_eq!(selected_text(&lines, select_all(&lines)), text);
        // The Hebrew word is bytes 4..12 in logical order.
        assert_eq!(
            selected_text(&[line(text)], sel(at(0, 4), at(0, 12))),
            "\u{05E9}\u{05DC}\u{05D5}\u{05DD}"
        );
    }

    #[test]
    fn regional_indicators_pair_into_flags() {
        let flags = "\u{1F1EB}\u{1F1F7}\u{1F1E9}\u{1F1EA}";
        assert_eq!(clusters(flags), vec![0..8, 8..16]);
        // A lone indicator stays alone.
        assert_eq!(clusters("\u{1F1EB}x"), vec![0..4, 4..5]);
    }

    #[test]
    fn snap_moves_inside_a_cluster_to_its_nearest_edge() {
        let family = "\u{1F468}\u{200D}\u{1F469}";
        let mid = 5;
        assert_eq!(snap(family, mid), 0);
        assert_eq!(snap(family, 11), family.len());
        assert_eq!(snap("abc", 99), 3);
        assert_eq!(snap("", 4), 0);
    }

    #[test]
    fn word_boundaries_follow_the_classes() {
        let text = "Hello, world_1 again";
        assert_eq!(word_at(text, 2), 0..5);
        assert_eq!(word_at(text, 5), 5..6); // the comma
        assert_eq!(word_at(text, 6), 6..7); // the space
        assert_eq!(word_at(text, 8), 7..14);
        assert_eq!(word_at(text, 19), 15..20);
        // Past the end selects the last word.
        assert_eq!(word_at(text, 99), 15..20);
        assert_eq!(word_at("", 0), 0..0);
    }

    #[test]
    fn punctuation_runs_are_one_word() {
        assert_eq!(word_at("wait...", 5), 4..7);
    }

    #[test]
    fn cjk_is_one_character_per_word() {
        let text = "日本語 テスト";
        assert_eq!(word_at(text, 3), 3..6); // 本
        assert_eq!(word_at(text, 0), 0..3);
        // The space is a run of its own, katakana characters are not joined to it.
        assert_eq!(word_at(text, 9), 9..10);
        assert_eq!(word_at(text, 10), 10..13);
    }

    #[test]
    fn an_emoji_is_a_word_of_its_own() {
        let text = "hi \u{1F389}!";
        let party = 3..7;
        assert_eq!(word_at(text, 4), party);
    }

    #[test]
    fn an_emoji_zwj_sequence_is_one_word() {
        let text = "a \u{1F468}\u{200D}\u{1F469} b";
        let family = 2..2 + "\u{1F468}\u{200D}\u{1F469}".len();
        assert_eq!(word_at(text, 3), family);
    }
}
