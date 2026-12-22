use super::*;

use crate::theme::fonts;
use crate::widgets::rich_text::emoji;

/// The emphasis of a span of text: the style kinds that cover it, merged. Strike and underline
/// are marks, so they are not in it. `emoji` is set on the emoji of the text (see [`line_spans`]):
/// they are drawn in the emoji font, as the rich text widget draws them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Emphasis {
    bold: bool,
    italic: bool,
    code: bool,
    link: bool,
    muted: bool,
    emoji: bool,
}

impl Emphasis {
    /// The emphasis that `kind` adds to its text.
    pub(super) fn of(kind: StyleKind) -> Self {
        let mut emphasis = Self::default();
        match kind {
            StyleKind::Bold => emphasis.bold = true,
            StyleKind::Italic => emphasis.italic = true,
            StyleKind::Code => emphasis.code = true,
            StyleKind::Link => emphasis.link = true,
            StyleKind::Quote | StyleKind::ListMarker => emphasis.muted = true,
            StyleKind::Strike | StyleKind::Underline => {}
        }
        emphasis
    }

    /// The emphasis of an emoji.
    pub(super) fn of_emoji() -> Self {
        Self {
            emoji: true,
            ..Self::default()
        }
    }

    /// The emphasis of two kinds that both cover the same text.
    pub(super) fn merge(self, other: Self) -> Self {
        Self {
            bold: self.bold || other.bold,
            italic: self.italic || other.italic,
            code: self.code || other.code,
            link: self.link || other.link,
            muted: self.muted || other.muted,
            emoji: self.emoji || other.emoji,
        }
    }

    /// The format of this emphasis over the editor's font `base`. A link colour wins over the
    /// muted one. Code uses the system monospace family, as the rich text widget does. An emoji
    /// uses the emoji font, and keeps the weight and slant of the other emphasis.
    pub(super) fn format(self, base: Font, colors: &StyleColors) -> highlighter::Format<Font> {
        let font = (self.bold || self.italic || self.code || self.emoji).then_some(Font {
            family: if self.emoji {
                fonts::EMOJI.family
            } else if self.code {
                Font::MONOSPACE.family
            } else {
                base.family
            },
            weight: if self.bold { Weight::Bold } else { base.weight },
            stretch: base.stretch,
            style: if self.italic {
                FontStyle::Italic
            } else {
                base.style
            },
        });
        let color = if self.link {
            Some(colors.link)
        } else if self.muted {
            Some(colors.muted)
        } else {
            None
        };
        highlighter::Format { color, font }
    }
}

/// The pieces of `line` with an emphasis, as byte ranges relative to the line, in order.
/// `line` starts at byte `start` of the text. A style is cut at the ends of the line, and its
/// bounds move down to a character boundary. Pieces without emphasis are left out.
pub(super) fn line_spans(
    styles: &[rich::Style],
    line: &str,
    start: usize,
) -> Vec<(Range<usize>, Emphasis)> {
    let end = start + line.len();
    let mut ranges: Vec<(Range<usize>, Emphasis)> = styles
        .iter()
        .filter_map(|style| {
            let emphasis = Emphasis::of(style.kind);
            let from = style.start.max(start);
            let to = style.end.min(end);
            if emphasis == Emphasis::default() || from >= to {
                return None;
            }
            let from = floor_boundary(line, from - start);
            let to = floor_boundary(line, to - start);
            (from < to).then_some((from..to, emphasis))
        })
        .collect();
    // The emoji of the line: a line holds whole emoji, as the lines are cut at `\n`.
    ranges.extend(
        emoji::ranges(line)
            .into_iter()
            .map(|range| (range, Emphasis::of_emoji())),
    );

    let mut cuts = vec![0, line.len()];
    for (range, _) in &ranges {
        cuts.push(range.start);
        cuts.push(range.end);
    }
    cuts.sort_unstable();
    cuts.dedup();

    cuts.windows(2)
        .filter_map(|pair| {
            let piece = pair[0]..pair[1];
            let emphasis = ranges
                .iter()
                .filter(|(range, _)| range.start <= piece.start && piece.end <= range.end)
                .fold(Emphasis::default(), |sum, (_, kind)| sum.merge(*kind));
            (emphasis != Emphasis::default()).then_some((piece, emphasis))
        })
        .collect()
}

/// The largest character boundary of `text` that is at most `at`.
pub(super) fn floor_boundary(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// Whether the lines may still hold formats after a draw: with style ranges they do, and without
/// them until the draw reached the last of the `lines` (`reached` lines were highlighted).
pub(super) fn stays_styled(styles_empty: bool, reached: usize, lines: usize) -> bool {
    !styles_empty || reached < lines
}

/// Highlights the style ranges line by line, for the editor's draw. A highlighter is made for
/// each draw and starts at the first line, so it counts the lines and the bytes before them.
pub(super) struct StyleHighlighter {
    styles: Vec<rich::Style>,
    line: usize,
    start: usize,
}

impl Highlighter for StyleHighlighter {
    type Settings = Vec<rich::Style>;
    type Highlight = Emphasis;

    type Iterator<'a> = std::vec::IntoIter<(Range<usize>, Emphasis)>;

    fn new(settings: &Self::Settings) -> Self {
        Self {
            styles: settings.clone(),
            line: 0,
            start: 0,
        }
    }

    fn update(&mut self, new_settings: &Self::Settings) {
        self.styles.clone_from(new_settings);
    }

    fn change_line(&mut self, _line: usize) {
        // Every draw starts at the first line, so there is no earlier state to keep.
    }

    fn highlight_line(&mut self, line: &str) -> Self::Iterator<'_> {
        let spans = line_spans(&self.styles, line, self.start);
        // The lines are separated by one `\n`, which the composer keeps (see `normalise_paste`).
        self.start += line.len() + 1;
        self.line += 1;
        spans.into_iter()
    }

    fn current_line(&self) -> usize {
        self.line
    }
}

/// The marks that paint the underline and strike style ranges, in the colours of `colors`.
/// Their ids are the indexes of the ranges, and their source is not clickable.
pub(super) fn style_marks(styles: &[rich::Style], colors: &StyleColors) -> Vec<Mark> {
    styles
        .iter()
        .enumerate()
        .filter_map(|(index, style)| {
            let shape = match style.kind {
                StyleKind::Underline => MarkShape::Underline,
                StyleKind::Strike => MarkShape::Strike,
                _ => return None,
            };
            Some(Mark {
                source: STYLE_SOURCE,
                id: index as u64,
                range: style.start..style.end,
                color: colors.text,
                shape,
            })
        })
        .collect()
}
