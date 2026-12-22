use super::super::emoji;
use super::*;

/// The rows of `flow` that the selection covers, each with its cuts: the bytes where a row's
/// spans are split. Sorted, and empty for a row that is not covered.
pub(super) fn row_cuts(flow: &Flow, selection: Option<Selection>) -> Vec<Vec<usize>> {
    flow.lines
        .iter()
        .enumerate()
        .map(|(index, line)| {
            let mut cuts = Vec::new();
            if let Some(sel) = selection
                && let Some(range) = sel.covered(index, line)
            {
                cuts.push(range.start);
                cuts.push(range.end);
            }
            cuts.sort_unstable();
            cuts.dedup();
            cuts
        })
        .collect()
}

/// Scrolls the code block under the pointer sideways, on a horizontal wheel or a Shift wheel.
/// `pad` is the padding of a code block on each side. Returns whether the block moved: when it
/// does not (no block under the pointer, or a vertical wheel without Shift), the wheel goes on to
/// the timeline.
pub(super) fn scroll_code(
    state: &mut State,
    pad: f32,
    bounds: Rectangle,
    cursor: mouse::Cursor,
    delta: mouse::ScrollDelta,
) -> bool {
    let Some(point) = cursor.position_in(bounds) else {
        return false;
    };
    let Some((id, width, content)) = state
        .geometry
        .boxes
        .iter()
        .find(|bx| bx.rect.contains(point))
        .map(|bx| (bx.id, bx.rect.width, bx.content))
    else {
        return false;
    };
    let (dx, dy) = match delta {
        mouse::ScrollDelta::Lines { x, y } => (x * LINE_STEP, y * LINE_STEP),
        mouse::ScrollDelta::Pixels { x, y } => (x, y),
    };
    let step = if dx != 0.0 {
        dx
    } else if state.modifiers.shift() {
        dy
    } else {
        return false;
    };
    let inner = (width - 2.0 * pad).max(0.0);
    let current = clamp_scroll(
        state.code_scroll.get(&id).copied().unwrap_or(0.0),
        content,
        inner,
    );
    let next = clamp_scroll(current - step, content, inner);
    if next == current {
        return false;
    }
    state.code_scroll.insert(id, next);
    true
}

/// The spans of a row, split at `cuts` and at the emoji of its text, with one piece per span. The
/// spans borrow the text of the row, the pieces say where each span is in the row and what it does.
/// An emoji is drawn in the emoji font, whatever the font of its run (see [`emoji::ranges`]).
pub(super) fn spans_of<'r>(
    t: &Tokens,
    row: &'r Row,
    cuts: &[usize],
    size: f32,
    images: &BTreeMap<String, Handle>,
) -> (Vec<Span<'r, Target>>, Vec<Piece>) {
    let mut spans: Vec<Span<'r, Target>> = Vec::new();
    let mut pieces = Vec::new();
    let mut start = 0usize;
    for run in &row.runs {
        let end = start + run.text.len();
        let attr = attr_of(t, row, run);
        // The image of a custom emoji: its run is one placeholder, never split by a cut.
        let image = match &run.role {
            Role::Emoji {
                mxc, image: true, ..
            } => images.get(mxc).cloned(),
            _ => None,
        };
        // A toggle is drawn with its label, and a pill avatar with a badge over its placeholder:
        // each is one span, never split by a cut.
        let label = match &run.role {
            Role::Toggle { expanded, .. } => Some(toggle_label(*expanded)),
            _ => None,
        };
        let mut badge = match &run.role {
            Role::PillAvatar { id, name, .. } => Some(badge_of(t, id, name)),
            _ => None,
        };
        let whole = label.is_some() || badge.is_some();
        // The emoji of a text run are cut out of it, so each one is its own span.
        let emoji_runs = if whole {
            Vec::new()
        } else {
            emoji::ranges(&run.text)
        };
        let mut from = start;
        let mut inside: Vec<usize> = cuts
            .iter()
            .copied()
            .chain(
                emoji_runs
                    .iter()
                    .flat_map(|range| [start + range.start, start + range.end]),
            )
            .filter(|cut| !whole && *cut > start && *cut < end)
            .collect();
        inside.sort_unstable();
        inside.dedup();
        for to in inside.into_iter().chain(std::iter::once(end)) {
            let fragment = match &label {
                Some(label) => Some(Span::new(label.clone())),
                None => run.text.get(from - start..to - start).map(Span::new),
            };
            let is_emoji = emoji_runs
                .iter()
                .any(|range| start + range.start <= from && to <= start + range.end);
            let font = if is_emoji { fonts::EMOJI } else { attr.font };
            if to > from
                && let Some(text) = fragment
            {
                let mut span = text
                    .size(size)
                    .font(font)
                    .color(glyph_color(&run.role, attr.color))
                    .strikethrough(attr.strike)
                    .underline(attr.underline);
                if let Some(background) = attr.background {
                    span = span.background(background);
                }
                if let Some(target) = &attr.target {
                    span = span.link(target.clone());
                }
                spans.push(span);
                pieces.push(Piece {
                    range: from..to,
                    target: attr.target.clone(),
                    background: attr.background,
                    underline: attr.underline,
                    strike: attr.strike,
                    color: attr.color,
                    size,
                    line_height: line_height(size),
                    image: image.clone(),
                    badge: badge.take(),
                });
            }
            from = to;
        }
        start = end;
    }
    (spans, pieces)
}

/// The colour of the glyphs of a run. A hidden spoiler draws no glyphs at all: its background is
/// the block that hides it, and the glyphs are transparent, so neither the text nor its shapes
/// show, even under a selection (the highlight is drawn below the glyphs).
pub(super) fn glyph_color(role: &Role, color: Color) -> Color {
    match role {
        Role::Hidden(_) => Color::TRANSPARENT,
        _ => color,
    }
}

/// How a run is drawn and what a click on it does. A line of code is drawn with its syntax
/// colours and no link.
pub(super) fn attr_of(t: &Tokens, row: &Row, run: &Run) -> Attr {
    if row.code.is_some() && !matches!(run.role, Role::Toggle { .. }) {
        return Attr {
            font: Font::MONOSPACE,
            color: token_color(t, run.token),
            background: None,
            underline: false,
            strike: false,
            target: None,
        };
    }
    let bold = matches!(row.size, TextSize::Heading(_));
    let plain_font = font_of(t, &run.style, bold);
    let code_background = run.style.code.then_some(t.colors.bg_subtle_secondary);
    let strike = run.style.strike;
    match &run.role {
        Role::Text => Attr {
            font: plain_font,
            color: rgb_or(run.style.fg, t.colors.text_primary),
            background: code_background.or_else(|| run.style.bg.map(rgb)),
            underline: run.style.underline,
            strike,
            target: None,
        },
        Role::Link(href) => Attr {
            font: plain_font,
            color: t.colors.text_link_external,
            background: code_background,
            underline: true,
            strike,
            target: Some(Target::Href(href.clone())),
        },
        Role::Pill(href) | Role::PillAvatar { href, .. } => Attr {
            font: font_of(t, &Style::default(), true),
            color: t.colors.text_primary,
            background: Some(t.colors.bg_accent_subtle),
            underline: false,
            strike: false,
            // A room mention has no link to open.
            target: (!href.is_empty()).then(|| Target::Href(href.clone())),
        },
        Role::Toggle { id, .. } => Attr {
            font: font_of(t, &Style::default(), false),
            color: t.colors.text_link_external,
            background: None,
            underline: true,
            strike: false,
            target: Some(Target::CodeToggle(*id)),
        },
        Role::Hidden(id) => Attr {
            font: plain_font,
            color: t.colors.text_primary,
            background: Some(t.colors.text_primary),
            underline: false,
            strike,
            target: Some(Target::Spoiler(*id)),
        },
        Role::Emoji { .. } => Attr {
            font: plain_font,
            color: t.colors.text_secondary,
            background: None,
            underline: false,
            strike: false,
            target: None,
        },
    }
}

/// The label of a code block's toggle: "Collapse" while the block is expanded, else "Expand".
pub(super) fn toggle_label(expanded: bool) -> String {
    if expanded {
        t!("w6-tile-collapse")
    } else {
        t!("w6-tile-expand")
    }
}

/// The avatar of a pill of the matrix id `id` and the label `name`: its initials, on the
/// decorative colour the id picks, as the member avatars are drawn.
pub(super) fn badge_of(t: &Tokens, id: &str, name: &str) -> Badge {
    let initials = avatar::initials(id, Some(name));
    let (background, foreground) = avatar::decorative_pair(t, avatar::colour_index(id));
    let paragraph = <Paragraph as text::Paragraph>::with_text(text::Text {
        content: &initials,
        bounds: Size::new(f32::INFINITY, f32::INFINITY),
        size: Pixels(t.font.size_body_xs),
        line_height: LineHeight::default(),
        font: font_of(
            t,
            &Style {
                bold: true,
                ..Style::default()
            },
            false,
        ),
        align_x: text::Alignment::Default,
        align_y: iced::alignment::Vertical::Top,
        shaping: Shaping::Advanced,
        wrapping: Wrapping::None,
    });
    Badge {
        background,
        foreground,
        paragraph,
    }
}

/// The x offsets of the containers of a row, with `item_indent` per list item.
pub(super) fn indent(frames: &[Frame], t: &Tokens, item_indent: f32) -> Indent {
    let mut x = 0.0f32;
    let mut quotes = Vec::new();
    let mut markers = Vec::new();
    for frame in frames {
        match frame {
            Frame::Quote(_) => {
                quotes.push(x);
                x += QUOTE_BAR + t.space.x3;
            }
            Frame::Item { shown, .. } => {
                if *shown {
                    markers.push(x);
                }
                x += item_indent;
            }
        }
    }
    Indent {
        quotes,
        markers,
        text: x,
    }
}

/// The paragraph of a list marker, at the body size.
pub(super) fn marker_paragraph(t: &Tokens, marker: &str) -> Paragraph {
    <Paragraph as text::Paragraph>::with_text(text::Text {
        content: marker,
        bounds: Size::new(f32::INFINITY, f32::INFINITY),
        size: Pixels(t.font.size_body_md),
        line_height: LineHeight::default(),
        font: font_of(t, &Style::default(), false),
        align_x: text::Alignment::Default,
        align_y: iced::alignment::Vertical::Top,
        shaping: Shaping::Advanced,
        wrapping: Wrapping::None,
    })
}

/// The paragraph of a code line's number, at the code size in the code font.
pub(super) fn number_paragraph(t: &Tokens, number: &str) -> Paragraph {
    <Paragraph as text::Paragraph>::with_text(text::Text {
        content: number,
        bounds: Size::new(f32::INFINITY, f32::INFINITY),
        size: Pixels(t.font.size_body_sm),
        line_height: LineHeight::default(),
        font: font_of(
            t,
            &Style {
                code: true,
                ..Style::default()
            },
            false,
        ),
        align_x: text::Alignment::Default,
        align_y: iced::alignment::Vertical::Top,
        shaping: Shaping::Advanced,
        wrapping: Wrapping::None,
    })
}

/// The width of the gutter of the code blocks: the widest line number of the flow, in digits, and
/// the gap after it. Zero when no line is numbered.
pub(super) fn gutter_of(t: &Tokens, flow: &Flow) -> f32 {
    let widest = flow
        .rows
        .iter()
        .filter_map(|row| row.code.and_then(|code| code.number))
        .max();
    let Some(widest) = widest else {
        return 0.0;
    };
    let digits = "0".repeat(widest.to_string().len());
    number_paragraph(t, &digits).min_width() + t.space.x2
}

/// The offset of a code block, kept inside its scrollable range.
pub(super) fn clamp_scroll(offset: f32, content: f32, inner: f32) -> f32 {
    offset.clamp(0.0, (content - inner).max(0.0))
}

/// The line height of a text of `size`, as the widget lays it out.
pub(super) fn line_height(size: f32) -> f32 {
    LineHeight::default().to_absolute(Pixels(size)).0
}

/// A rectangle of the paragraph at `at`, moved to where the paragraph is drawn.
pub(super) fn shifted(at: Point, region: Rectangle) -> Rectangle {
    Rectangle::new(at + Vector::new(region.x, region.y), region.size())
}

/// The square a custom emoji is drawn in: the side of the span (its width, with the line height
/// of the text as the other side at most), centred in the span.
pub(super) fn emoji_box(span: Rectangle) -> Rectangle {
    let side = span.width.min(span.height);
    Rectangle::new(
        Point::new(
            span.x + (span.width - side) / 2.0,
            span.y + (span.height - side) / 2.0,
        ),
        Size::new(side, side),
    )
}

/// A rectangle relative to the widget, in window coordinates.
pub(super) fn absolute(origin: Point, rect: Rectangle) -> Rectangle {
    Rectangle::new(origin + Vector::new(rect.x, rect.y), rect.size())
}

/// Fills `bounds` with `color`, with corners of `radius`.
pub(super) fn fill(renderer: &mut Renderer, bounds: Rectangle, color: Color, radius: f32) {
    renderer.fill_quad(
        Quad {
            bounds,
            border: Border {
                radius: radius.into(),
                ..Border::default()
            },
            ..Quad::default()
        },
        color,
    );
}

/// The text size of a row.
pub(super) fn size_of(t: &Tokens, size: TextSize) -> f32 {
    match size {
        TextSize::Body => t.font.size_body_md,
        TextSize::Big => big_emoji_size(t),
        TextSize::Code => t.font.size_body_sm,
        TextSize::Heading(level) => heading_size(t, level),
    }
}

/// The text size of a heading of `level`, `1..=6`.
pub(super) fn heading_size(t: &Tokens, level: u8) -> f32 {
    match level {
        1 => t.font.size_heading_xl,
        2 => t.font.size_heading_lg,
        3 => t.font.size_heading_md,
        _ => t.font.size_heading_sm,
    }
}

/// The size of an emoji-only message: [`BIG_EMOJI_SCALE`] times the body size, at most
/// [`BIG_EMOJI_MAX`].
pub(super) fn big_emoji_size(t: &Tokens) -> f32 {
    (t.font.size_body_md * BIG_EMOJI_SCALE).min(BIG_EMOJI_MAX)
}

/// A colour of the message as red, green and blue, drawn as an iced colour.
fn rgb(colour: [u8; 3]) -> Color {
    crate::theme::message_colour(colour)
}

/// The colour of a formatted text run: its own colour if it has one, else `default`.
fn rgb_or(own: Option<[u8; 3]>, default: Color) -> Color {
    own.map_or(default, rgb)
}

/// The colour of a code token. Plain code is the primary text colour. A keyword has its own
/// colour, apart from a string's, in both themes.
pub(super) fn token_color(t: &Tokens, token: super::super::model::Token) -> Color {
    use super::super::model::Token;
    match token {
        Token::Plain => t.colors.text_primary,
        Token::Comment => t.colors.text_secondary,
        Token::Keyword => t.colors.text_decorative_3,
        Token::String => t.colors.text_success_primary,
        Token::Number => t.colors.text_warning_primary,
        Token::Function => t.colors.text_decorative_2,
        Token::Type => t.colors.text_info_primary,
    }
}

/// The font of a run: Inter at the weight of its style, italic when italic. Code runs use
/// `Font::MONOSPACE`, the system monospace: the tokens have no monospace family yet (W10.13).
pub(super) fn font_of(t: &Tokens, style: &Style, bold: bool) -> Font {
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
            style: iced::font::Style::Italic,
            ..base
        }
    } else {
        base
    }
}
