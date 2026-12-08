//! Recognises emoji-only text (5.5b), for the big render of a message that is only emoji.
//!
//! Conservative on purpose: a character counts as an emoji only when it is one by default, or
//! with U+FE0F after it. A sequence (ZWJ, skin tone, flag, keycap, tag) counts as one emoji.
//! Anything in doubt is not an emoji, so the message is drawn as ordinary text.

use std::iter::Peekable;
use std::ops::Range;
use std::str::CharIndices;

use iced::advanced::text::Wrapping;
use iced::widget::text::Span;
use iced::{Color, Element, Font, Length, Pixels, alignment};

use crate::theme::fonts;
use crate::widgets::accessible;

/// Variation selector 16: asks for the emoji look of a symbol.
const VS16: char = '\u{FE0F}';

/// Zero width joiner: glues the parts of a sequence.
const ZWJ: char = '\u{200D}';

/// Combining enclosing keycap, the end of a keycap sequence.
const KEYCAP: char = '\u{20E3}';

/// Characters drawn as emoji by default (Emoji_Presentation).
const PRESENTATION: &[(u32, u32)] = &[
    (0x231A, 0x231B),
    (0x23E9, 0x23EC),
    (0x23F0, 0x23F0),
    (0x23F3, 0x23F3),
    (0x25FD, 0x25FE),
    (0x2614, 0x2615),
    (0x2648, 0x2653),
    (0x267F, 0x267F),
    (0x2693, 0x2693),
    (0x26A1, 0x26A1),
    (0x26AA, 0x26AB),
    (0x26BD, 0x26BE),
    (0x26C4, 0x26C5),
    (0x26CE, 0x26CE),
    (0x26D4, 0x26D4),
    (0x26EA, 0x26EA),
    (0x26F2, 0x26F3),
    (0x26F5, 0x26F5),
    (0x26FA, 0x26FA),
    (0x26FD, 0x26FD),
    (0x2705, 0x2705),
    (0x270A, 0x270B),
    (0x2728, 0x2728),
    (0x274C, 0x274C),
    (0x274E, 0x274E),
    (0x2753, 0x2755),
    (0x2757, 0x2757),
    (0x2795, 0x2797),
    (0x27B0, 0x27B0),
    (0x27BF, 0x27BF),
    (0x2B1B, 0x2B1C),
    (0x2B50, 0x2B50),
    (0x2B55, 0x2B55),
    (0x1F004, 0x1F004),
    (0x1F0CF, 0x1F0CF),
    (0x1F18E, 0x1F18E),
    (0x1F191, 0x1F19A),
    (0x1F201, 0x1F201),
    (0x1F21A, 0x1F21A),
    (0x1F22F, 0x1F22F),
    (0x1F232, 0x1F236),
    (0x1F238, 0x1F23A),
    (0x1F250, 0x1F251),
    (0x1F300, 0x1F320),
    (0x1F32D, 0x1F335),
    (0x1F337, 0x1F37C),
    (0x1F37E, 0x1F393),
    (0x1F3A0, 0x1F3CA),
    (0x1F3CF, 0x1F3D3),
    (0x1F3E0, 0x1F3F0),
    (0x1F3F4, 0x1F3F4),
    (0x1F3F8, 0x1F43E),
    (0x1F440, 0x1F440),
    (0x1F442, 0x1F4FC),
    (0x1F4FF, 0x1F53D),
    (0x1F54B, 0x1F54E),
    (0x1F550, 0x1F567),
    (0x1F57A, 0x1F57A),
    (0x1F595, 0x1F596),
    (0x1F5A4, 0x1F5A4),
    (0x1F5FB, 0x1F64F),
    (0x1F680, 0x1F6C5),
    (0x1F6CC, 0x1F6CC),
    (0x1F6D0, 0x1F6D2),
    (0x1F6D5, 0x1F6D7),
    (0x1F6DC, 0x1F6DF),
    (0x1F6EB, 0x1F6EC),
    (0x1F6F4, 0x1F6FC),
    (0x1F7E0, 0x1F7EB),
    (0x1F7F0, 0x1F7F0),
    (0x1F90C, 0x1F93A),
    (0x1F93C, 0x1F945),
    (0x1F947, 0x1F9FF),
    (0x1FA70, 0x1FAFF),
];

/// Characters that are emoji only with U+FE0F (Emoji without Emoji_Presentation). An explicit
/// list of such characters, not a range: a range would take symbols that are not emoji (U+2713
/// CHECK MARK, U+2605 BLACK STAR) and let them pass with a VS16. The list covers the common
/// ones; a symbol missing from it is simply not an emoji here.
const TEXT_DEFAULT: &[(u32, u32)] = &[
    (0x00A9, 0x00A9),
    (0x00AE, 0x00AE),
    (0x203C, 0x203C),
    (0x2049, 0x2049),
    (0x2122, 0x2122),
    (0x2139, 0x2139),
    (0x2194, 0x2199),
    (0x21A9, 0x21AA),
    (0x2328, 0x2328),
    (0x23CF, 0x23CF),
    (0x23ED, 0x23EF),
    (0x23F1, 0x23F2),
    (0x23F8, 0x23FA),
    (0x24C2, 0x24C2),
    (0x25AA, 0x25AB),
    (0x25B6, 0x25B6),
    (0x25C0, 0x25C0),
    (0x25FB, 0x25FC),
    (0x2600, 0x2601),
    (0x260E, 0x260E),
    (0x2611, 0x2611),
    (0x2618, 0x2618),
    (0x261D, 0x261D),
    (0x2620, 0x2620),
    (0x2622, 0x2623),
    (0x2626, 0x2626),
    (0x262A, 0x262A),
    (0x262E, 0x262F),
    (0x2638, 0x263A),
    (0x2640, 0x2640),
    (0x2642, 0x2642),
    (0x265F, 0x2660),
    (0x2663, 0x2663),
    (0x2665, 0x2666),
    (0x2668, 0x2668),
    (0x267B, 0x267B),
    (0x267E, 0x267E),
    (0x2692, 0x2697),
    (0x2699, 0x2699),
    (0x269B, 0x269C),
    (0x26A0, 0x26A0),
    (0x26A7, 0x26A7),
    (0x26B0, 0x26B1),
    (0x26C8, 0x26C8),
    (0x26CF, 0x26CF),
    (0x26D1, 0x26D1),
    (0x26D3, 0x26D3),
    (0x26E9, 0x26E9),
    (0x26F0, 0x26F1),
    (0x26F4, 0x26F4),
    (0x26F7, 0x26F9),
    (0x2702, 0x2702),
    (0x2708, 0x2709),
    (0x270C, 0x270D),
    (0x270F, 0x270F),
    (0x2712, 0x2712),
    (0x2714, 0x2714),
    (0x2716, 0x2716),
    (0x271D, 0x271D),
    (0x2721, 0x2721),
    (0x2733, 0x2734),
    (0x2744, 0x2744),
    (0x2747, 0x2747),
    (0x2763, 0x2764),
    (0x27A1, 0x27A1),
    (0x2934, 0x2935),
    (0x2B05, 0x2B07),
    (0x3030, 0x3030),
    (0x303D, 0x303D),
    (0x3297, 0x3297),
    (0x3299, 0x3299),
    (0x1F170, 0x1F171),
    (0x1F17E, 0x1F17F),
    (0x1F202, 0x1F202),
    (0x1F237, 0x1F237),
    (0x1F321, 0x1F32C),
    (0x1F336, 0x1F336),
    (0x1F37D, 0x1F37D),
    (0x1F394, 0x1F39F),
    (0x1F3CB, 0x1F3CE),
    (0x1F3D4, 0x1F3DF),
    (0x1F3F1, 0x1F3F3),
    (0x1F3F5, 0x1F3F7),
    (0x1F43F, 0x1F43F),
    (0x1F441, 0x1F441),
    (0x1F4FD, 0x1F4FE),
    (0x1F53E, 0x1F54A),
    (0x1F54F, 0x1F54F),
    (0x1F568, 0x1F579),
    (0x1F57B, 0x1F594),
    (0x1F597, 0x1F5A3),
    (0x1F5A5, 0x1F5A5),
    (0x1F5A8, 0x1F5A8),
    (0x1F5B1, 0x1F5B2),
    (0x1F5BC, 0x1F5BC),
    (0x1F5C2, 0x1F5C4),
    (0x1F5D1, 0x1F5D3),
    (0x1F5DC, 0x1F5DE),
    (0x1F5E1, 0x1F5E1),
    (0x1F5E3, 0x1F5E3),
    (0x1F5E8, 0x1F5E8),
    (0x1F5EF, 0x1F5EF),
    (0x1F5F3, 0x1F5F3),
    (0x1F5FA, 0x1F5FA),
    (0x1F6CB, 0x1F6CB),
    (0x1F6CD, 0x1F6CF),
    (0x1F6E0, 0x1F6E5),
    (0x1F6E9, 0x1F6E9),
    (0x1F6F0, 0x1F6F0),
    (0x1F6F3, 0x1F6F3),
];

/// The number of emoji in `text`, when `text` is nothing but emoji and ASCII whitespace.
/// `None` when any other character is there, or a lone regional indicator, or a digit
/// without its keycap. An empty text has no emoji and is `Some(0)`.
pub fn count(text: &str) -> Option<usize> {
    let mut units = 0;
    let mut at = 0;
    while let Some(ch) = text[at..].chars().next() {
        if ch.is_ascii_whitespace() {
            at += ch.len_utf8();
            continue;
        }
        at = sequence_end(text, at)?;
        units += 1;
    }
    Some(units)
}

/// The byte ranges of the emoji in `text`, in order: each sequence (skin tone, ZWJ family,
/// flag, keycap, tag, symbol with U+FE0F) is one range, and the text between them is not in
/// any. A caller draws the emoji ranges apart from the rest of its text. The same doubt rule as
/// [`count`] applies: a sequence that does not parse is not an emoji, and nor is its first part.
pub fn ranges(text: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(ch) = text[at..].chars().next() {
        match sequence_end(text, at) {
            Some(end) => {
                found.push(at..end);
                at = end;
            }
            None => at += ch.len_utf8(),
        }
    }
    found
}

/// The runs of `content` in order, each with the font it is drawn in: an emoji in the emoji font
/// (`fonts::EMOJI`), the text between the emoji in `text_font`. `None` leaves a run's font to the
/// widget it is drawn in. A run is never empty.
pub(crate) fn runs(content: &str, text_font: Option<Font>) -> Vec<(&str, Option<Font>)> {
    let mut out = Vec::new();
    let mut at = 0;
    for range in ranges(content) {
        if at < range.start {
            out.push((&content[at..range.start], text_font));
        }
        out.push((&content[range.clone()], Some(fonts::EMOJI)));
        at = range.end;
    }
    if at < content.len() {
        out.push((&content[at..], text_font));
    }
    out
}

/// Whether `text` has an emoji that [`text`] and `ellipsis(..).emoji()` draw in the emoji font. A
/// text without one is drawn as plain text.
pub fn has_emoji(text: &str) -> bool {
    !ranges(text).is_empty()
}

/// Text with its emoji drawn in the emoji font. A text with no emoji is a plain `text`. A text
/// with emoji is a rich text, one span per run of text and one per emoji, and it reports its whole
/// string to the text operations, as a plain `text` does, so the UI dump and the drive see it.
/// The text runs use the text family unless `.font` is set. It takes the size, colour, width,
/// vertical alignment and wrapping of a `text`.
pub fn text(content: &str) -> Text {
    Text {
        content: content.to_owned(),
        size: None,
        font: fonts::text_font(),
        color: None,
        width: None,
        align_y: None,
        wrapping: None,
    }
}

/// The builder of [`text`]. Build it into an element with `.into()`.
pub struct Text {
    content: String,
    size: Option<Pixels>,
    font: Font,
    color: Option<Color>,
    width: Option<Length>,
    align_y: Option<alignment::Vertical>,
    wrapping: Option<Wrapping>,
}

impl Text {
    /// Size of the text, in logical pixels.
    pub fn size(mut self, size: impl Into<Pixels>) -> Self {
        self.size = Some(size.into());
        self
    }

    /// Font of the text runs (the emoji keep the emoji font).
    pub fn font(mut self, font: impl Into<Font>) -> Self {
        self.font = font.into();
        self
    }

    /// Colour of the text.
    pub fn color(mut self, color: impl Into<Color>) -> Self {
        self.color = Some(color.into());
        self
    }

    /// Width of the widget.
    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = Some(width.into());
        self
    }

    /// Vertical alignment of the text in its line box.
    pub fn align_y(mut self, align: impl Into<alignment::Vertical>) -> Self {
        self.align_y = Some(align.into());
        self
    }

    /// Wrapping of the text.
    pub fn wrapping(mut self, wrapping: Wrapping) -> Self {
        self.wrapping = Some(wrapping);
        self
    }
}

#[cfg(test)]
impl Text {
    /// The runs of the text with the font each is drawn in, as the element of `From<Text>` splits
    /// them (an emoji in the emoji font, the rest in the widget's font).
    pub(crate) fn drawn_runs(&self) -> Vec<(String, Option<Font>)> {
        runs(&self.content, None)
            .into_iter()
            .map(|(run, font)| (run.to_owned(), font))
            .collect()
    }
}

impl<'a, M: 'a> From<Text> for Element<'a, M> {
    fn from(text: Text) -> Self {
        let Text {
            content,
            size,
            font,
            color,
            width,
            align_y,
            wrapping,
        } = text;
        if !has_emoji(&content) {
            let mut plain = iced::widget::text(content).font(font);
            if let Some(size) = size {
                plain = plain.size(size);
            }
            if let Some(color) = color {
                plain = plain.color(color);
            }
            if let Some(width) = width {
                plain = plain.width(width);
            }
            if let Some(align_y) = align_y {
                plain = plain.align_y(align_y);
            }
            if let Some(wrapping) = wrapping {
                plain = plain.wrapping(wrapping);
            }
            return plain.into();
        }
        let spans: Vec<Span<'static>> = runs(&content, None)
            .into_iter()
            .map(|(run, run_font)| Span::new(run.to_owned()).font_maybe(run_font))
            .collect();
        let mut rich = iced::widget::rich_text(spans).font(font);
        if let Some(size) = size {
            rich = rich.size(size);
        }
        if let Some(color) = color {
            rich = rich.color(color);
        }
        if let Some(width) = width {
            rich = rich.width(width);
        }
        if let Some(align_y) = align_y {
            rich = rich.align_y(align_y);
        }
        if let Some(wrapping) = wrapping {
            rich = rich.wrapping(wrapping);
        }
        accessible::reporting_text(rich, content)
    }
}

/// The byte offset just past the emoji sequence that starts at byte `at` of `text`, or `None`
/// when no emoji starts there.
fn sequence_end(text: &str, at: usize) -> Option<usize> {
    let rest = text.get(at..)?;
    let mut chars = rest.char_indices().peekable();
    let (_, ch) = chars.next()?;
    if is_regional(ch) {
        // A flag is a pair of indicators. A lone one is not an emoji.
        let (_, next) = chars.next()?;
        if !is_regional(next) {
            return None;
        }
    } else if ch.is_ascii_digit() || ch == '#' || ch == '*' {
        if peek_char(&mut chars) == Some(VS16) {
            chars.next();
        }
        if chars.next()?.1 != KEYCAP {
            return None;
        }
    } else if is_presentation(ch) {
        skip_sequence(&mut chars)?;
    } else if is_text_default(ch) {
        if peek_char(&mut chars) != Some(VS16) {
            return None;
        }
        skip_sequence(&mut chars)?;
    } else {
        return None;
    }
    Some(at + chars.peek().map_or(rest.len(), |&(offset, _)| offset))
}

fn peek_char(chars: &mut Peekable<CharIndices<'_>>) -> Option<char> {
    chars.peek().map(|&(_, ch)| ch)
}

/// Consumes the rest of an emoji sequence: variation selectors, skin tones, tags, and any
/// ZWJ followed by another emoji. `None` when a ZWJ is not followed by an emoji.
fn skip_sequence(chars: &mut Peekable<CharIndices<'_>>) -> Option<()> {
    loop {
        match peek_char(chars) {
            Some(VS16 | '\u{1F3FB}'..='\u{1F3FF}' | '\u{E0020}'..='\u{E007F}') => {
                chars.next();
            }
            Some(ZWJ) => {
                chars.next();
                let (_, next) = chars.next()?;
                if !is_pictographic(next) {
                    return None;
                }
            }
            _ => return Some(()),
        }
    }
}

fn is_regional(ch: char) -> bool {
    ('\u{1F1E6}'..='\u{1F1FF}').contains(&ch)
}

fn is_presentation(ch: char) -> bool {
    in_ranges(ch, PRESENTATION)
}

fn is_text_default(ch: char) -> bool {
    in_ranges(ch, TEXT_DEFAULT)
}

fn is_pictographic(ch: char) -> bool {
    is_presentation(ch) || is_text_default(ch)
}

fn in_ranges(ch: char, ranges: &[(u32, u32)]) -> bool {
    let code = u32::from(ch);
    ranges
        .iter()
        .any(|&(low, high)| (low..=high).contains(&code))
}

#[cfg(test)]
mod tests {
    use iced::Font;

    use super::{count, has_emoji, ranges, runs};
    use crate::theme::fonts::EMOJI;

    #[test]
    fn single_and_repeated_emoji_are_counted() {
        assert_eq!(count("🦀"), Some(1));
        assert_eq!(count("🦀 🎉 🦀"), Some(3));
        assert_eq!(count(" 🦀\n"), Some(1));
        assert_eq!(count(""), Some(0));
    }

    #[test]
    fn sequences_count_once() {
        // Skin tone, ZWJ family, flag, keycap, and a symbol with its VS16.
        assert_eq!(count("👍🏽"), Some(1));
        assert_eq!(count("👨\u{200D}👩\u{200D}👧"), Some(1));
        assert_eq!(count("🇫🇷"), Some(1));
        assert_eq!(count("1\u{FE0F}\u{20E3}"), Some(1));
        assert_eq!(count("❤️"), Some(1));
        assert_eq!(
            count("🏴\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}"),
            Some(1)
        );
    }

    #[test]
    fn text_and_doubtful_symbols_are_not_emoji() {
        assert_eq!(count("hi"), None);
        assert_eq!(count("🦀 hi"), None);
        assert_eq!(count("🇫"), None);
        assert_eq!(count("1"), None);
        assert_eq!(count("12\u{FE0F}\u{20E3}"), None);
        assert_eq!(count("\u{200D}"), None);
        assert_eq!(count("\u{00A0}"), None);
    }

    #[test]
    fn symbols_with_vs16_are_emoji_only_when_listed() {
        // Listed emoji with their VS16 are emoji.
        assert_eq!(count("☀\u{FE0F}"), Some(1));
        assert_eq!(count("✔\u{FE0F}"), Some(1));
        // CHECK MARK and BLACK STAR are not emoji, even with a VS16.
        assert_eq!(count("\u{2713}\u{FE0F}"), None);
        assert_eq!(count("\u{2605}\u{FE0F}"), None);
        // Without a VS16 a text-default symbol is text.
        assert_eq!(count("☀"), None);
    }

    /// The one range `range`, as the list [`ranges`] returns for a single emoji.
    fn one(range: std::ops::Range<usize>) -> Vec<std::ops::Range<usize>> {
        vec![range]
    }

    #[test]
    fn ranges_take_each_tricky_sequence_whole() {
        for text in [
            "👍🏽",
            "👨\u{200D}👩\u{200D}👧",
            "🇫🇷",
            "1\u{FE0F}\u{20E3}",
            "❤️",
            "🏴\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}",
            "✔\u{FE0F}",
        ] {
            assert_eq!(ranges(text), one(0..text.len()), "{text:?}");
        }
    }

    #[test]
    fn ranges_find_emoji_among_text_and_skip_the_rest() {
        // "hi " is 3 bytes, the crab 4, " and " 5, the thumb 8.
        assert_eq!(ranges("hi 🦀 and 👍🏽!"), vec![3..7, 12..20]);
        // A keycap after text: "a " is 2 bytes, the keycap 7.
        assert_eq!(ranges("a 1\u{FE0F}\u{20E3} b"), one(2..9));
        // Multi-byte text around an emoji: 日本 is 6 bytes.
        assert_eq!(ranges("日本🦀語"), one(6..10));
        // Two emoji with nothing between them stay two ranges.
        assert_eq!(ranges("🦀🎉"), vec![0..4, 4..8]);
    }

    #[test]
    fn has_emoji_is_false_for_text_without_one() {
        assert!(!has_emoji("Hello, see you there"));
        assert!(!has_emoji(""));
        assert!(has_emoji("Hello \u{1F980}"));
        assert!(has_emoji("\u{1F44D}\u{1F3FD}"));
    }

    #[test]
    fn ranges_leave_out_what_is_not_emoji() {
        assert!(ranges("").is_empty());
        assert!(ranges("room 1 #general").is_empty());
        assert!(ranges("☀").is_empty());
        assert!(ranges("\u{2713}\u{FE0F}").is_empty());
        // A lone regional indicator, and a ZWJ with nothing emoji after it.
        assert!(ranges("🇫x").is_empty());
        assert!(ranges("👨\u{200D}x").is_empty());
    }

    #[test]
    fn ranges_and_count_agree_on_pure_emoji() {
        let text = "👍🏽 🦀 🇫🇷";
        assert_eq!(count(text), Some(3));
        assert_eq!(ranges(text).len(), 3);
    }

    #[test]
    fn emoji_runs_get_the_emoji_font_and_other_runs_keep_the_given_font() {
        let mono = Font::MONOSPACE;
        assert_eq!(
            runs("hi 🦀 and 👍🏽!", Some(mono)),
            vec![
                ("hi ", Some(mono)),
                ("🦀", Some(EMOJI)),
                (" and ", Some(mono)),
                ("👍🏽", Some(EMOJI)),
                ("!", Some(mono)),
            ]
        );
        // Without a font, the text runs leave the font to the widget they are drawn in.
        assert_eq!(runs("🦀x", None), vec![("🦀", Some(EMOJI)), ("x", None)]);
        // Text with no emoji is one run, and an empty text has none.
        assert_eq!(runs("room 1", Some(mono)), vec![("room 1", Some(mono))]);
        assert!(runs("", None).is_empty());
    }
}
