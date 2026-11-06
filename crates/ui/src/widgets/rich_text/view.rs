//! Draws a [`Doc`] with iced rich text (5.5a, 5.5b). Each paragraph is one `rich_text`, each run
//! a span, each block a column child. Every colour, size and space comes from the tokens.
//!
//! A hidden spoiler is a solid block (its text has the colour of its background), and a click
//! on it asks to reveal it. A pill is a span with a background, and a click on it is a link.
//! A code block with a known language is drawn with its token colours.
//!
//! Known gap (D24, closed by 5.13): iced rich text takes no focus, so a link is pointer-only.
//! It cannot be reached with Tab nor activated from the keyboard; the click is the only way in.

use std::rc::Rc;

use iced::font::Style as FontStyle;
use iced::widget::scrollable::{self, Scrollable};
use iced::widget::text::{Span, Wrapping};
use iced::widget::{column, container, row, text};
use iced::{Border, Color, Element, Font, Length};

use super::model::{Block, Doc, Inline, Segment, Style, Token};
use crate::theme::{self, Tokens, fonts};
use crate::widgets::separator;

/// Width of the bar that marks a block quote, in logical pixels. A fixed rule, not a token
/// (the tokens have no border of this width): it is a hairline, the same weight as the separator.
const QUOTE_BAR: f32 = 2.0;

/// How many times the body size an emoji-only message is drawn at. A factor, not a token: no
/// token gives a display size for emoji.
const BIG_EMOJI_SCALE: f32 = 3.0;

/// Largest size of an emoji-only message, in logical pixels. The cap keeps a big emoji from
/// growing past the size of a heading in a timeline row, whatever the body size is (no token
/// gives it).
const BIG_EMOJI_MAX: f32 = 48.0;

/// Marker of an unordered list item.
const BULLET: &str = "\u{2022}";

/// What a click on the rich text asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// A link or a pill: its href, as written in the body.
    Href(String),
    /// A hidden spoiler, by its id: the user wants to reveal it.
    Spoiler(u32),
}

/// Draws `doc`. `revealed(id)` says whether spoiler `id` is shown. A click on a link, a pill or
/// a hidden spoiler produces `on_click(target)`.
pub fn rich_text<'a, M: 'a>(
    doc: &'a Doc,
    revealed: impl Fn(u32) -> bool + 'a,
    on_click: impl Fn(Target) -> M + 'a,
) -> Element<'a, M> {
    let tokens = theme::active();
    let look = Look {
        tokens: &tokens,
        big: doc.is_emoji_only(),
        revealed: Rc::new(revealed),
        on_click: Rc::new(on_click),
    };
    let blocks = look.blocks(&doc.blocks);
    column(blocks)
        .spacing(tokens.space.x2)
        .width(Length::Fill)
        .into()
}

/// The tokens, the state of the spoilers and the click handler a view is drawn with. `big` is
/// set for an emoji-only body, whose one paragraph is drawn large.
struct Look<'t, 'a, M> {
    tokens: &'t Tokens,
    big: bool,
    revealed: Rc<dyn Fn(u32) -> bool + 'a>,
    on_click: Rc<dyn Fn(Target) -> M + 'a>,
}

impl<'a, M: 'a> Look<'_, 'a, M> {
    fn blocks(&self, blocks: &'a [Block]) -> Vec<Element<'a, M>> {
        blocks.iter().map(|block| self.block(block)).collect()
    }

    fn block(&self, block: &'a Block) -> Element<'a, M> {
        let t = self.tokens;
        match block {
            Block::Paragraph(inlines) => {
                let size = if self.big {
                    big_emoji_size(t)
                } else {
                    t.font.size_body_md
                };
                self.inlines(inlines, size, false)
            }
            Block::Heading { level, inlines } => {
                self.inlines(inlines, heading_size(t, *level), true)
            }
            Block::Quote(blocks) => {
                let bar = t.colors.border_disabled;
                row![
                    container(
                        iced::widget::Space::new()
                            .width(QUOTE_BAR)
                            .height(Length::Fill)
                    )
                    .height(Length::Fill)
                    .style(move |_| container::Style {
                        background: Some(bar.into()),
                        ..container::Style::default()
                    }),
                    column(self.blocks(blocks))
                        .spacing(t.space.x2)
                        .width(Length::Fill),
                ]
                .spacing(t.space.x3)
                .into()
            }
            Block::List {
                ordered,
                start,
                items,
            } => column(items.iter().enumerate().map(|(index, item)| {
                let marker = if *ordered {
                    ordinal_marker(start.unwrap_or(1), index)
                } else {
                    BULLET.to_owned()
                };
                row![
                    text(marker)
                        .size(t.font.size_body_md)
                        .color(t.colors.text_primary),
                    column(self.blocks(item))
                        .spacing(t.space.x1)
                        .width(Length::Fill),
                ]
                .spacing(t.space.x2)
                .into()
            }))
            .spacing(t.space.x1)
            .width(Length::Fill)
            .into(),
            Block::Code {
                text: code,
                highlight,
                ..
            } => {
                let background = t.colors.bg_subtle_secondary;
                let radius = t.radius.sm;
                let body: Element<'a, M> = match highlight {
                    Some(lines) => self.highlighted(lines),
                    None => text(code.as_str())
                        .font(Font::MONOSPACE)
                        .size(t.font.size_body_sm)
                        .color(t.colors.text_primary)
                        .wrapping(Wrapping::None)
                        .into(),
                };
                // Code is never wrapped: long lines scroll sideways, as in Element.
                let scroll = Scrollable::with_direction(
                    body,
                    scrollable::Direction::Horizontal(scrollable::Scrollbar::default()),
                )
                .width(Length::Fill);
                container(scroll)
                    .padding(t.space.x2)
                    .width(Length::Fill)
                    .style(move |_| container::Style {
                        background: Some(background.into()),
                        border: Border {
                            radius: radius.into(),
                            ..Border::default()
                        },
                        ..container::Style::default()
                    })
                    .into()
            }
            Block::Rule => separator::horizontal(),
        }
    }

    /// The runs of a paragraph or heading, drawn as one rich text.
    fn inlines(&self, inlines: &'a [Inline], size: f32, bold: bool) -> Element<'a, M> {
        let spans: Vec<Span<'a, Target>> = inlines
            .iter()
            .map(|inline| self.span(inline, size, bold))
            .collect();
        let on_click = Rc::clone(&self.on_click);
        iced::widget::rich_text(spans)
            .width(Length::Fill)
            .wrapping(Wrapping::WordOrGlyph)
            .on_link_click(move |target: Target| on_click(target))
            .into()
    }

    fn span(&self, inline: &'a Inline, size: f32, bold: bool) -> Span<'a, Target> {
        let t = self.tokens;
        match inline {
            Inline::Text {
                text,
                style,
                link,
                spoiler,
            } => {
                let mut span = Span::new(text.as_str())
                    .size(size)
                    .font(font_of(t, style, bold))
                    .strikethrough(style.strike);
                if let Some(id) = spoiler
                    && !(self.revealed)(*id)
                {
                    // Hidden: the text is drawn in the colour of its own block, and the click
                    // reveals it. A link inside stays unreachable until then.
                    return span
                        .color(t.colors.text_primary)
                        .background(t.colors.text_primary)
                        .link(Target::Spoiler(*id));
                }
                if style.code {
                    span = span.background(t.colors.bg_subtle_secondary);
                }
                if style.underline {
                    span = span.underline(true);
                }
                match link {
                    Some(href) => span
                        .color(t.colors.text_link_external)
                        .underline(true)
                        .link(Target::Href(href.clone())),
                    None => span.color(t.colors.text_primary),
                }
            }
            Inline::Break => Span::new("\n").size(size).color(t.colors.text_primary),
            Inline::Pill { label, href, .. } => Span::new(format!(" {label} "))
                .size(size)
                .font(font_of(t, &Style::default(), true))
                .color(t.colors.text_primary)
                .background(t.colors.bg_accent_subtle)
                .link(Target::Href(href.clone())),
            // A custom emoji is drawn as its `:name:` text, in the secondary colour.
            Inline::Emoji { label, .. } => Span::new(label.as_str())
                .size(size)
                .color(t.colors.text_secondary),
        }
    }

    /// The lines of a highlighted code block, one rich text with a span per token. Lines are
    /// joined by newlines and never wrapped.
    fn highlighted(&self, lines: &'a [Vec<Segment>]) -> Element<'a, M> {
        let t = self.tokens;
        let mut spans: Vec<Span<'a, Target>> = Vec::new();
        for (index, line) in lines.iter().enumerate() {
            if index > 0 {
                spans.push(Span::new("\n").size(t.font.size_body_sm));
            }
            for segment in line {
                spans.push(
                    Span::new(segment.text.as_str())
                        .size(t.font.size_body_sm)
                        .font(Font::MONOSPACE)
                        .color(token_color(t, segment.token)),
                );
            }
        }
        iced::widget::rich_text(spans)
            .wrapping(Wrapping::None)
            .into()
    }
}

/// The text size of a heading of `level`, `1..=6`.
fn heading_size(t: &Tokens, level: u8) -> f32 {
    match level {
        1 => t.font.size_heading_xl,
        2 => t.font.size_heading_lg,
        3 => t.font.size_heading_md,
        _ => t.font.size_heading_sm,
    }
}

/// The size of an emoji-only message: [`BIG_EMOJI_SCALE`] times the body size, at most
/// [`BIG_EMOJI_MAX`].
fn big_emoji_size(t: &Tokens) -> f32 {
    (t.font.size_body_md * BIG_EMOJI_SCALE).min(BIG_EMOJI_MAX)
}

/// The colour of a code token. Plain code is the primary text colour.
fn token_color(t: &Tokens, token: Token) -> Color {
    match token {
        Token::Plain => t.colors.text_primary,
        Token::Comment => t.colors.text_secondary,
        Token::Keyword => t.colors.text_action_accent,
        Token::String => t.colors.text_success_primary,
        Token::Number => t.colors.text_warning_primary,
        Token::Function => t.colors.text_decorative_2,
        Token::Type => t.colors.text_info_primary,
    }
}

/// The marker of the item at `index` of an ordered list starting at `start`. Saturates at the
/// bounds of `i64` instead of overflowing.
fn ordinal_marker(start: i64, index: usize) -> String {
    let offset = i64::try_from(index).unwrap_or(i64::MAX);
    format!("{}.", start.saturating_add(offset))
}

/// The font of a run: Inter at the weight of its style, italic when italic. Code runs use
/// `Font::MONOSPACE`, the system monospace: the tokens have no monospace family yet (W10.13).
fn font_of(t: &Tokens, style: &Style, bold: bool) -> Font {
    if style.code {
        return Font::MONOSPACE;
    }
    let weight = if style.bold || bold {
        t.font.weight_semibold
    } else {
        t.font.weight_regular
    };
    let base = fonts::weight(weight);
    if style.italic {
        Font {
            style: FontStyle::Italic,
            ..base
        }
    } else {
        base
    }
}

#[cfg(test)]
mod tests {
    use super::ordinal_marker;

    #[test]
    fn ordinal_markers_count_from_start_and_saturate() {
        assert_eq!(ordinal_marker(1, 0), "1.");
        assert_eq!(ordinal_marker(3, 1), "4.");
        assert_eq!(ordinal_marker(i64::MAX, 0), format!("{}.", i64::MAX));
        assert_eq!(ordinal_marker(i64::MAX, 1), format!("{}.", i64::MAX));
        assert_eq!(ordinal_marker(i64::MIN, 0), format!("{}.", i64::MIN));
    }
}
