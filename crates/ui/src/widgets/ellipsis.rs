//! One line of text that ends with an ellipsis (`…`) when it does not fit. iced 0.14 has no
//! ellipsis: its clipped text is cut mid-word at the edge.
//!
//! The width is the text's own width, capped at the space the parent gives: with
//! [`Length::Fill`] (the default) the widget takes all of it, with [`Length::Shrink`] it takes
//! only what the shown text needs, so a badge or a lock placed after it stays next to it.
//!
//! The string shown is cached in the widget tree, keyed by the text, the available width, the
//! size and the font, so a frame that changes none of them measures nothing again. The text
//! operations see the full text, so the UI dump and the scripts find a name however it is cut.

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::text::{self, Paragraph as _, Renderer as _, Shaping, Wrapping};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Widget, mouse};
use iced::alignment::Vertical;
use iced::widget::text::Span;
use iced::{Color, Element, Font, Length, Pixels, Rectangle, Size, Theme};

use super::rich_text::emoji;

type Renderer = iced::Renderer;
type Paragraph = <Renderer as text::Renderer>::Paragraph;

/// The mark that ends a cut text.
const MARK: &str = "…";

/// Single-line text that ends with an ellipsis when it does not fit its width.
pub struct Ellipsis {
    content: String,
    size: Option<f32>,
    font: Option<Font>,
    color: Option<Color>,
    width: Length,
    emoji: bool,
}

/// Builds an [`Ellipsis`] of `content`, filling the width it is given. Line breaks in `content`
/// show as spaces: the text is one line, whatever the source holds (see [`one_line`]).
pub fn ellipsis(content: impl Into<String>) -> Ellipsis {
    Ellipsis {
        content: one_line(&content.into()),
        size: None,
        font: None,
        color: None,
        width: Length::Fill,
        emoji: false,
    }
}

impl Ellipsis {
    /// Size of the text, in logical pixels.
    pub fn size(mut self, size: f32) -> Self {
        self.size = Some(size);
        self
    }

    /// Font of the text.
    pub fn font(mut self, font: Font) -> Self {
        self.font = Some(font);
        self
    }

    /// Colour of the text. Without one the text takes the style's colour.
    pub fn color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }

    /// Draws the emoji of the text in the emoji font (D23), as the rich text widget does. For user
    /// content: a text with no emoji is drawn as plain text, as it is without this call.
    pub fn emoji(mut self) -> Self {
        self.emoji = emoji::has_emoji(&self.content);
        self
    }

    /// Width of the widget: [`Length::Fill`] (the default) or [`Length::Shrink`] for the width of
    /// the shown text, at most the space given.
    pub fn width(mut self, width: Length) -> Self {
        self.width = width;
        self
    }
}

/// `text` with each line break (`\r\n`, `\r` or `\n`) replaced by a space. A text with no line
/// break is returned as it is.
pub fn one_line(text: &str) -> String {
    if !text.contains(['\n', '\r']) {
        return text.to_owned();
    }
    text.replace("\r\n", " ").replace(['\n', '\r'], " ")
}

/// The part of `text` that fits in `max_width`, measured by `measure`. A text that fits is
/// returned as it is. A longer one is cut at the last character (never inside one) that leaves
/// room for the mark, trailing spaces before the mark removed; when even the mark does not fit,
/// the result is empty.
pub fn truncate(text: &str, max_width: f32, measure: impl Fn(&str) -> f32) -> String {
    if measure(text) <= max_width {
        return text.to_owned();
    }
    if measure(MARK) > max_width {
        return String::new();
    }
    // `starts[n]` is the byte offset of the character `n`: the first `n` characters are
    // `text[..starts[n]]`.
    let starts: Vec<usize> = text.char_indices().map(|(offset, _)| offset).collect();
    let cut = |n: usize| format!("{}{MARK}", text[..starts[n]].trim_end());
    // `cut(lo)` fits and `cut(hi)` does not (`cut(len)` is the whole text and the mark).
    let (mut lo, mut hi) = (0, starts.len());
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if measure(&cut(mid)) <= max_width {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    cut(lo)
}

/// Layout of `content` as one line, unbounded in width. With `emoji`, the emoji of `content` are
/// drawn in the emoji font: the text is then one span per run, the text runs in `font`.
fn paragraph(content: &str, size: f32, font: Font, emoji: bool) -> Paragraph {
    let bounds = Size::new(f32::INFINITY, f32::INFINITY);
    let size = Pixels(size);
    if !emoji {
        return Paragraph::with_text(text::Text {
            content,
            bounds,
            size,
            line_height: text::LineHeight::default(),
            font,
            align_x: text::Alignment::Default,
            align_y: Vertical::Top,
            shaping: Shaping::Advanced,
            wrapping: Wrapping::None,
        });
    }
    let spans: Vec<Span<'_>> = emoji::runs(content, None)
        .into_iter()
        .map(|(run, run_font)| Span::new(run).font_maybe(run_font))
        .collect();
    Paragraph::with_spans(text::Text {
        content: spans.as_slice(),
        bounds,
        size,
        line_height: text::LineHeight::default(),
        font,
        align_x: text::Alignment::Default,
        align_y: Vertical::Top,
        shaping: Shaping::Advanced,
        wrapping: Wrapping::None,
    })
}

/// Width of `content` as one line, in logical pixels.
fn measure(content: &str, size: f32, font: Font, emoji: bool) -> f32 {
    paragraph(content, size, font, emoji).min_bounds().width
}

/// What the tree keeps between frames: the key the shown text was made for, and its paragraph.
#[derive(Default)]
struct State {
    key: Option<Key>,
    paragraph: Paragraph,
}

/// The inputs of the shown text.
struct Key {
    text: String,
    width: f32,
    size: f32,
    font: Font,
    emoji: bool,
}

impl Key {
    fn matches(&self, text: &str, width: f32, size: f32, font: Font, emoji: bool) -> bool {
        self.text == text
            && self.width == width
            && self.size == size
            && self.font == font
            && self.emoji == emoji
    }
}

impl<'a, M: 'a> From<Ellipsis> for Element<'a, M> {
    fn from(widget: Ellipsis) -> Self {
        Element::new(widget)
    }
}

impl<M> Widget<M, Theme, Renderer> for Ellipsis {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(self.width, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let size = self.size.unwrap_or_else(|| renderer.default_size().0);
        let font = self.font.unwrap_or_else(crate::theme::fonts::text_font);
        let available = limits.max().width;
        let state = tree.state.downcast_mut::<State>();
        let emoji = self.emoji;
        let cached = state
            .key
            .as_ref()
            .is_some_and(|key| key.matches(&self.content, available, size, font, emoji));
        if !cached {
            let shown = truncate(&self.content, available, |line| {
                measure(line, size, font, emoji)
            });
            state.paragraph = paragraph(&shown, size, font, emoji);
            state.key = Some(Key {
                text: self.content.clone(),
                width: available,
                size,
                font,
                emoji,
            });
        }
        let bounds = state.paragraph.min_bounds();
        layout::sized(limits, self.width, Length::Shrink, |_| bounds)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<State>();
        let colour = self.color.unwrap_or(style.text_color);
        renderer.fill_paragraph(
            &state.paragraph,
            layout.bounds().position(),
            colour,
            *viewport,
        );
    }

    fn operate(
        &mut self,
        _tree: &mut Tree,
        layout: Layout<'_>,
        _renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        operation.text(None, layout.bounds(), &self.content);
    }
}

#[cfg(test)]
mod tests {
    use super::{one_line, truncate};

    /// Ten pixels per character.
    fn by_chars(text: &str) -> f32 {
        text.chars().count() as f32 * 10.0
    }

    #[test]
    fn text_that_fits_is_unchanged() {
        assert_eq!(truncate("Team", 100.0, by_chars), "Team");
        assert_eq!(truncate("Team", 40.0, by_chars), "Team");
    }

    #[test]
    fn a_200_character_name_fits_its_width_on_one_line() {
        // The QA name (200 characters) in a 300-pixel slot: one line, cut with the mark, no wider
        // than the slot.
        let name = "n".repeat(200);
        let shown = truncate(&one_line(&name), 300.0, by_chars);
        assert!(shown.ends_with('…'));
        assert!(!shown.contains('\n'));
        assert!(by_chars(&shown) <= 300.0);
        assert_eq!(shown.chars().count(), 30);
    }

    #[test]
    fn long_text_ends_with_the_mark_and_fits() {
        let shown = truncate("abcdefghij", 55.0, by_chars);
        assert_eq!(shown, "abcd…");
        assert!(shown.ends_with('…'));
        assert!(by_chars(&shown) <= 55.0);
    }

    #[test]
    fn trailing_spaces_before_the_mark_are_dropped() {
        // "ab " would leave a space before the mark: it is cut to "ab…" instead of "ab …".
        assert_eq!(truncate("ab cdef", 30.0, by_chars), "ab…");
        assert_eq!(truncate("ab cdef", 50.0, by_chars), "ab c…");
    }

    #[test]
    fn line_breaks_become_spaces() {
        assert_eq!(
            one_line("cp-9 line one\nline two"),
            "cp-9 line one line two"
        );
        assert_eq!(one_line("a\r\nb\rc"), "a b c");
        assert_eq!(one_line("no break"), "no break");
    }

    #[test]
    fn a_multi_line_text_is_cut_on_one_line() {
        let shown = truncate(&one_line("aaa\nbbbbbbbbbb"), 60.0, by_chars);
        assert!(!shown.contains('\n'));
        assert_eq!(shown, "aaa b…");
    }

    #[test]
    fn empty_text_stays_empty() {
        assert_eq!(truncate("", 0.0, by_chars), "");
        assert_eq!(truncate("", 100.0, by_chars), "");
    }

    #[test]
    fn nothing_fits_when_not_even_the_mark_does() {
        assert_eq!(truncate("abc", 5.0, by_chars), "");
    }

    #[test]
    fn multi_byte_characters_are_never_split() {
        // "é" is two bytes, the emoji four: a cut must land between characters.
        let text = "héllo wörld 🎉🎉🎉";
        let shown = truncate(text, 60.0, by_chars);
        assert_eq!(shown, "héllo…");
        assert!(by_chars(&shown) <= 60.0);

        let emoji = "🎉🎉🎉🎉";
        assert_eq!(truncate(emoji, 25.0, by_chars), "🎉…");
        // Room for the mark only: "é…" is one character too wide.
        assert_eq!(truncate("éé", 15.0, by_chars), "…");
    }
}
