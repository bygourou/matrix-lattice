//! Draws a [`Doc`] with iced rich text (5.5a). Each paragraph is one `rich_text`, each run a
//! span, each block a column child. Every colour, size and space comes from the tokens.
//!
//! Known gap (D24, closed by 5.13): iced rich text takes no focus, so a link is pointer-only.
//! It cannot be reached with Tab nor activated from the keyboard; the click is the only way in.

use std::rc::Rc;

use iced::font::Style as FontStyle;
use iced::widget::scrollable::{self, Scrollable};
use iced::widget::text::{Span, Wrapping};
use iced::widget::{column, container, row, text};
use iced::{Border, Element, Font, Length};

use super::model::{Block, Doc, Inline, Style};
use crate::theme::{self, Tokens, fonts};
use crate::widgets::separator;

/// Width of the bar that marks a block quote, in logical pixels. A fixed rule, not a token:
/// it is a hairline, the same weight as the separator.
const QUOTE_BAR: f32 = 2.0;

/// Marker of an unordered list item.
const BULLET: &str = "\u{2022}";

/// Draws `doc`. A click on a link produces `on_link(href)`.
pub fn rich_text<'a, M: 'a>(doc: &'a Doc, on_link: impl Fn(String) -> M + 'a) -> Element<'a, M> {
    let tokens = theme::active();
    let look = Look {
        tokens: &tokens,
        on_link: Rc::new(on_link),
    };
    let blocks = look.blocks(&doc.blocks);
    column(blocks)
        .spacing(tokens.space.x2)
        .width(Length::Fill)
        .into()
}

/// The tokens and the link handler a view is drawn with.
struct Look<'t, 'a, M> {
    tokens: &'t Tokens,
    on_link: Rc<dyn Fn(String) -> M + 'a>,
}

impl<'a, M: 'a> Look<'_, 'a, M> {
    fn blocks(&self, blocks: &'a [Block]) -> Vec<Element<'a, M>> {
        blocks.iter().map(|block| self.block(block)).collect()
    }

    fn block(&self, block: &'a Block) -> Element<'a, M> {
        let t = self.tokens;
        match block {
            Block::Paragraph(inlines) => self.inlines(inlines, t.font.size_body_md, false),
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
            Block::Code { text: code, .. } => {
                let background = t.colors.bg_subtle_secondary;
                let radius = t.radius.sm;
                // Code is never wrapped: long lines scroll sideways, as in Element.
                let body = text(code.as_str())
                    .font(Font::MONOSPACE)
                    .size(t.font.size_body_sm)
                    .color(t.colors.text_primary)
                    .wrapping(Wrapping::None);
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
        let spans: Vec<Span<'a, String>> = inlines
            .iter()
            .map(|inline| self.span(inline, size, bold))
            .collect();
        let on_link = Rc::clone(&self.on_link);
        iced::widget::rich_text(spans)
            .width(Length::Fill)
            .wrapping(Wrapping::WordOrGlyph)
            .on_link_click(move |href: String| on_link(href))
            .into()
    }

    fn span(&self, inline: &'a Inline, size: f32, bold: bool) -> Span<'a, String> {
        let t = self.tokens;
        match inline {
            Inline::Text { text, style, link } => {
                let mut span = Span::new(text.as_str())
                    .size(size)
                    .font(font_of(t, style, bold))
                    .strikethrough(style.strike);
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
                        .link(href.clone()),
                    None => span.color(t.colors.text_primary),
                }
            }
            Inline::Break => Span::new("\n").size(size).color(t.colors.text_primary),
        }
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
