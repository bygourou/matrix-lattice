//! The composer's text editor (W5.6c): a fork of iced's `text_editor` widget, with three changes.
//!
//! 1. Decorations. [`Mark`]s are painted under ranges of the text in the same draw pass as the
//!    text, so they follow the editor's internal scroll. A chip ([`MarkShape::Chip`]) is painted
//!    before the text, so the text stays on top of it; the other marks are painted after it.
//!    Their rectangles come from the live cosmic-text buffer that the text is drawn from (the
//!    concrete editor exposes it), limited to the visible lines. Nothing is moved and no shadow
//!    editor is kept, so the caret, the selection and the scroll are never disturbed by a
//!    measurement.
//! 2. Clicks. A left press on a mark, released without a drag, publishes a [`MarkClick`] with the
//!    rectangle of the clicked segment in window coordinates. The stock click (caret, selection,
//!    focus) still runs.
//! 3. IME. [`KeyPress::preedit`] says whether an IME preedit is open, so the key binding can leave
//!    Enter to the IME (the stock editor keeps the preedit private).
//!
//! Everything else is the stock widget: its actions, bindings, scrolling, IME events, focus,
//! cursor blink and styling. The stock code is copied, not linked, because its state and content
//! are private. Only public iced APIs are used. The fork is for the composer only.
//!
//! Forked from iced_widget 0.14.2 `text_editor.rs`, MIT License, Copyright 2019 Héctor Ramón and
//! the iced contributors (https://github.com/iced-rs/iced).
//!
//! Limits: the marks are computed from the layout of the visible lines, so a range is drawn only
//! where its lines are laid out. Line starts assume one byte per line break, which holds because
//! the composer keeps only `\n` (see `normalise_paste`).
//!
//! Not verified: real IME behaviour (fcitx5, IBus, macOS input sources), the placement of the IME
//! candidate window next to a mark, and a click on a mark during an open preedit. The tooltip of
//! a decoration is not drawn here (see `decorations.rs`).

use std::cell::RefCell;
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::advanced::clipboard::{self, Clipboard};
use iced::advanced::graphics::text::Editor as Engine;
use iced::advanced::graphics::text::cosmic_text;
use iced::advanced::input_method;
use iced::advanced::layout::{self, Layout};
use iced::advanced::mouse;
use iced::advanced::renderer::{self, Quad, Renderer as _};
use iced::advanced::text::Renderer as _;
use iced::advanced::text::editor::{Editor as _, LineEnding};
use iced::advanced::text::highlighter::{self, Highlighter, PlainText};
use iced::advanced::text::{self, LineHeight, Text, Wrapping};
use iced::advanced::widget::{self, Widget, operation};
use iced::advanced::{Shell, text as core_text};
use iced::font::{Style as FontStyle, Weight};
use iced::widget::text_editor::{Binding, Catalog, Cursor, Edit, Status, Style, StyleFn};
use iced::{
    Border, Color, Event, Font, Length, Padding, Pixels, Point, Rectangle, Size, Theme, Vector,
    keyboard, window,
};

use super::rich::{self, StyleKind};

pub use iced::widget::text_editor::Action;

/// The thickness of an underline or of a squiggle stroke, in px.
const UNDERLINE_THICKNESS: f32 = 1.5;

/// The length of one squiggle segment, in px.
const SQUIGGLE_STEP: f32 = 3.0;

/// The most quads one squiggle segment is drawn with (see `paint_mark`).
const SQUIGGLE_MAX_SEGMENTS: f32 = 64.0;

/// How far the odd squiggle segments sit below the even ones, in px.
const SQUIGGLE_HEIGHT: f32 = 2.0;

/// A decoration to paint under a range of the text.
#[derive(Debug, Clone, PartialEq)]
pub struct Mark {
    /// The source that owns the decoration; with `id`, it identifies the decoration in clicks.
    pub source: &'static str,
    /// The id of the decoration within its source.
    pub id: u64,
    /// The byte range of the text it covers. The caller keeps it on character boundaries.
    pub range: Range<usize>,
    /// The colour of the stroke. A chip is filled with its own colour and ignores this one.
    pub color: Color,
    /// How the mark is painted.
    pub shape: MarkShape,
}

/// How a [`Mark`] is painted.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MarkShape {
    /// A straight underline, in the colour of the mark.
    Underline,
    /// A zigzag underline, in the colour of the mark.
    Squiggle,
    /// A straight line through the middle of the text, in the colour of the mark.
    Strike,
    /// A filled background behind the text, with corners of `radius`. It is drawn under the
    /// text.
    Chip { fill: Color, radius: f32 },
}

/// The colours of the style ranges, from the tokens (see `view.rs`). The default colours are
/// for an editor without style ranges.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct StyleColors {
    /// The colour of a link.
    pub link: Color,
    /// The colour of a quote and of a list marker.
    pub muted: Color,
    /// The colour of underlines and strikes.
    pub text: Color,
}

/// The source of the marks that paint style ranges. Those marks are never clicked.
const STYLE_SOURCE: &str = "rich";

/// A left click on a [`Mark`] that did not drag.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MarkClick {
    /// The source of the clicked mark.
    pub source: &'static str,
    /// The id of the clicked mark.
    pub id: u64,
    /// The rectangle of the clicked segment, in window coordinates.
    pub anchor: Rectangle,
}

/// The text of the editor and its caret. Its API is the subset of the stock `Content` that the
/// composer uses.
pub struct Content(RefCell<Internal>);

struct Internal {
    editor: Engine,
    /// Whether the last draw with style ranges left formats on the lines. The lines are reset
    /// once, by a draw with no style ranges, so that none is drawn when there are none.
    styled: bool,
}

impl Content {
    /// Creates an empty [`Content`].
    pub fn new() -> Self {
        Self::with_text("")
    }

    /// Creates a [`Content`] with the given text.
    pub fn with_text(text: &str) -> Self {
        Self(RefCell::new(Internal {
            editor: Engine::with_text(text),
            styled: false,
        }))
    }

    /// Performs an [`Action`] on the [`Content`].
    pub fn perform(&mut self, action: Action) {
        self.0.get_mut().editor.perform(action);
    }

    /// Moves the caret to `cursor`.
    pub fn move_to(&mut self, cursor: Cursor) {
        self.0.get_mut().editor.move_to(cursor);
    }

    /// The caret position.
    pub fn cursor(&self) -> Cursor {
        self.0.borrow().editor.cursor()
    }

    /// The selected text, if any.
    pub fn selection(&self) -> Option<String> {
        self.0.borrow().editor.copy()
    }

    /// Whether the [`Content`] is empty.
    pub fn is_empty(&self) -> bool {
        self.0.borrow().editor.is_empty()
    }

    /// The text of the [`Content`], with `\n` between lines.
    pub fn text(&self) -> String {
        let internal = self.0.borrow();
        let count = internal.editor.line_count();
        let mut contents = String::new();

        for index in 0..count {
            let Some(line) = internal.editor.line(index) else {
                break;
            };
            contents.push_str(&line.text);

            if index + 1 < count {
                contents.push_str(if line.ending == LineEnding::None {
                    LineEnding::default().as_str()
                } else {
                    line.ending.as_str()
                });
            }
        }

        contents
    }
}

impl Default for Content {
    fn default() -> Self {
        Self::new()
    }
}

/// A key press, as the key binding of the composer sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyPress {
    /// The key pressed without modifiers applied.
    pub key: keyboard::Key,
    /// The key pressed with modifiers applied.
    pub modified_key: keyboard::Key,
    /// The physical key pressed.
    pub physical_key: keyboard::key::Physical,
    /// The modifiers held.
    pub modifiers: keyboard::Modifiers,
    /// The text the key produced.
    pub text: Option<String>,
    /// The status of the editor.
    pub status: Status,
    /// Whether an IME composition holds text: the IME is composing and may use the key. An open
    /// IME with an empty preedit does not count.
    pub preedit: bool,
}

impl KeyPress {
    /// The same press as the stock editor's, for its default binding.
    pub(super) fn into_stock(self) -> iced::widget::text_editor::KeyPress {
        iced::widget::text_editor::KeyPress {
            key: self.key,
            modified_key: self.modified_key,
            physical_key: self.physical_key,
            modifiers: self.modifiers,
            text: self.text.map(Into::into),
            status: self.status,
        }
    }
}

/// The key binding of the composer: maps a press to a binding, or `None` to leave it to the
/// editor.
type KeyBinding<'a, Message> = Box<dyn Fn(KeyPress) -> Option<Binding<Message>> + 'a>;

/// The text editor widget of the composer.
pub struct TextEditor<'a, Message> {
    id: Option<widget::Id>,
    content: &'a Content,
    placeholder: Option<text::Fragment<'a>>,
    font: Option<Font>,
    text_size: Option<Pixels>,
    line_height: LineHeight,
    width: Length,
    height: Length,
    min_height: f32,
    max_height: f32,
    padding: Padding,
    wrapping: Wrapping,
    class: StyleFn<'a, Theme>,
    key_binding: Option<KeyBinding<'a, Message>>,
    on_edit: Option<Box<dyn Fn(Action) -> Message + 'a>>,
    marks: Vec<Mark>,
    styles: Vec<rich::Style>,
    style_colors: StyleColors,
    on_mark_click: Option<Box<dyn Fn(MarkClick) -> Message + 'a>>,
    last_status: Option<Status>,
}

/// Creates a [`TextEditor`] over `content`.
pub fn text_editor<'a, Message>(content: &'a Content) -> TextEditor<'a, Message> {
    TextEditor::new(content)
}

impl<'a, Message> TextEditor<'a, Message> {
    /// Creates a [`TextEditor`] over `content`.
    pub fn new(content: &'a Content) -> Self {
        Self {
            id: None,
            content,
            placeholder: None,
            font: None,
            text_size: None,
            line_height: LineHeight::default(),
            width: Length::Fill,
            height: Length::Shrink,
            min_height: 0.0,
            max_height: f32::INFINITY,
            padding: Padding::new(5.0),
            wrapping: Wrapping::default(),
            class: <Theme as Catalog>::default(),
            key_binding: None,
            on_edit: None,
            marks: Vec::new(),
            styles: Vec::new(),
            style_colors: StyleColors::default(),
            on_mark_click: None,
            last_status: None,
        }
    }

    /// Sets the [`widget::Id`] of the editor.
    pub fn id(mut self, id: impl Into<widget::Id>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Sets the placeholder, shown while the editor is empty.
    pub fn placeholder(mut self, placeholder: impl text::IntoFragment<'a>) -> Self {
        self.placeholder = Some(placeholder.into_fragment());
        self
    }

    /// Sets the width of the editor.
    pub fn width(mut self, width: impl Into<Pixels>) -> Self {
        self.width = Length::from(width.into());
        self
    }

    /// Sets the height of the editor.
    pub fn height(mut self, height: impl Into<Length>) -> Self {
        self.height = height.into();
        self
    }

    /// Sets the minimum height of the editor.
    pub fn min_height(mut self, min_height: impl Into<Pixels>) -> Self {
        self.min_height = min_height.into().0;
        self
    }

    /// Sets the maximum height of the editor.
    pub fn max_height(mut self, max_height: impl Into<Pixels>) -> Self {
        self.max_height = max_height.into().0;
        self
    }

    /// Sets the message for each action. Without it, the editor is disabled.
    pub fn on_action(mut self, on_edit: impl Fn(Action) -> Message + 'a) -> Self {
        self.on_edit = Some(Box::new(on_edit));
        self
    }

    /// Sets the font.
    pub fn font(mut self, font: impl Into<Font>) -> Self {
        self.font = Some(font.into());
        self
    }

    /// Sets the text size.
    pub fn size(mut self, size: impl Into<Pixels>) -> Self {
        self.text_size = Some(size.into());
        self
    }

    /// Sets the line height.
    pub fn line_height(mut self, line_height: impl Into<LineHeight>) -> Self {
        self.line_height = line_height.into();
        self
    }

    /// Sets the padding.
    pub fn padding(mut self, padding: impl Into<Padding>) -> Self {
        self.padding = padding.into();
        self
    }

    /// Sets the wrapping strategy.
    pub fn wrapping(mut self, wrapping: Wrapping) -> Self {
        self.wrapping = wrapping;
        self
    }

    /// Sets the closure that turns key presses into bindings.
    pub fn key_binding(
        mut self,
        key_binding: impl Fn(KeyPress) -> Option<Binding<Message>> + 'a,
    ) -> Self {
        self.key_binding = Some(Box::new(key_binding));
        self
    }

    /// Sets the style of the editor.
    pub fn style(mut self, style: impl Fn(&Theme, Status) -> Style + 'a) -> Self {
        self.class = Box::new(style);
        self
    }

    /// Sets the decorations to paint, replacing the previous ones.
    pub fn marks(mut self, marks: Vec<Mark>) -> Self {
        self.marks = marks;
        self
    }

    /// Sets the style ranges of the text, replacing the previous ones. Bold, italic, code, link,
    /// quote and list marker change the font or the colour of their text; strike and underline
    /// are painted as marks. Overlapping kinds apply together. The ranges are byte ranges of the
    /// text, as [`rich::Style`] has them.
    pub fn styles(mut self, styles: Vec<rich::Style>) -> Self {
        self.styles = styles;
        self
    }

    /// Sets the colours the style ranges are painted with (see [`StyleColors`]).
    pub fn style_colors(mut self, colors: StyleColors) -> Self {
        self.style_colors = colors;
        self
    }

    /// Sets the message for a click on a mark.
    pub fn on_mark_click(mut self, on_click: impl Fn(MarkClick) -> Message + 'a) -> Self {
        self.on_mark_click = Some(Box::new(on_click));
        self
    }

    /// The window rectangle of the text, and the translation from the text's own coordinates
    /// to the window's.
    fn origin(&self, bounds: Rectangle) -> Point {
        bounds.position() + Vector::new(self.padding.left, self.padding.top)
    }

    /// The mark under `cursor`, if any, with the rectangle of its segment.
    fn mark_under(&self, layout: Layout<'_>, cursor: mouse::Cursor) -> Option<PressedMark> {
        if self.marks.is_empty() {
            return None;
        }
        let bounds = layout.bounds();
        let inside = cursor.position_in(bounds)?;
        let relative = inside - Vector::new(self.padding.left, self.padding.top);
        let internal = self.content.0.borrow();
        let origin = self.origin(bounds);

        mark_segments(internal.editor.buffer(), &self.marks)
            .into_iter()
            .find(|(_, rect)| rect.contains(relative))
            .map(|(index, rect)| {
                let mark = &self.marks[index];
                PressedMark {
                    source: mark.source,
                    id: mark.id,
                    anchor: rect + (origin - Point::ORIGIN),
                }
            })
    }

    fn input_method<'b>(
        &self,
        state: &'b State,
        renderer: &iced::Renderer,
        layout: Layout<'_>,
    ) -> input_method::InputMethod<&'b str> {
        let Some(Focus {
            is_window_focused: true,
            ..
        }) = &state.focus
        else {
            return input_method::InputMethod::Disabled;
        };

        let bounds = layout.bounds();
        let internal = self.content.0.borrow_mut();

        let text_bounds = bounds.shrink(self.padding);
        let translation = text_bounds.position() - Point::ORIGIN;

        let cursor = match internal.editor.selection() {
            iced::advanced::text::editor::Selection::Caret(position) => position,
            iced::advanced::text::editor::Selection::Range(ranges) => {
                ranges.first().cloned().unwrap_or_default().position()
            }
        };

        let line_height = self.line_height.to_absolute(
            self.text_size
                .unwrap_or_else(|| core_text::Renderer::default_size(renderer)),
        );

        let position = cursor + translation;

        input_method::InputMethod::Enabled {
            cursor: Rectangle::new(position, Size::new(1.0, f32::from(line_height))),
            purpose: input_method::Purpose::Normal,
            preedit: state.preedit.as_ref().map(input_method::Preedit::as_ref),
        }
    }
}

/// The rectangles of the marks on the visible lines, relative to the top left of the text. Each
/// entry is the index of its mark and the rectangle of one of its segments.
fn mark_segments(buffer: &cosmic_text::Buffer, marks: &[Mark]) -> Vec<(usize, Rectangle)> {
    // Line starts in the document: the composer keeps one `\n` per line break.
    let mut starts = Vec::with_capacity(buffer.lines.len());
    let mut at = 0;
    for line in &buffer.lines {
        starts.push(at);
        at += line.text().len() + 1;
    }

    let mut segments = Vec::new();
    for run in buffer.layout_runs() {
        let Some(line) = buffer.lines.get(run.line_i) else {
            continue;
        };
        let start = starts[run.line_i];
        let end = start + line.text().len();

        for (index, mark) in marks.iter().enumerate() {
            let from = mark.range.start.max(start);
            let to = mark.range.end.min(end);
            if from >= to {
                continue;
            }
            let (lo, hi) = (from - start, to - start);

            let mut span: Option<(f32, f32)> = None;
            for glyph in run.glyphs {
                if glyph.start < hi && glyph.end > lo {
                    let (left, right) = (glyph.x, glyph.x + glyph.w);
                    span = Some(match span {
                        None => (left, right),
                        Some((a, b)) => (a.min(left), b.max(right)),
                    });
                }
            }
            if let Some((left, right)) = span.filter(|(a, b)| b > a) {
                segments.push((
                    index,
                    Rectangle::new(
                        Point::new(left, run.line_top),
                        Size::new(right - left, run.line_height),
                    ),
                ));
            }
        }
    }
    segments
}

/// A filled rectangle that paints part of a mark: its bounds, the radius of its corners and its
/// colour.
#[derive(Debug, Clone, Copy, PartialEq)]
struct MarkQuad {
    bounds: Rectangle,
    radius: f32,
    color: Color,
}

/// The quads that paint one segment of `mark` at `rect`, in the order they are drawn. A chip is
/// the segment itself; an underline and a squiggle sit along its bottom edge.
fn mark_quads(mark: &Mark, rect: Rectangle) -> Vec<MarkQuad> {
    let bottom = rect.y + rect.height - UNDERLINE_THICKNESS;

    match mark.shape {
        MarkShape::Chip { fill, radius } => vec![MarkQuad {
            bounds: rect,
            radius,
            color: fill,
        }],
        MarkShape::Underline => vec![MarkQuad {
            bounds: Rectangle::new(
                Point::new(rect.x, bottom),
                Size::new(rect.width, UNDERLINE_THICKNESS),
            ),
            radius: 0.0,
            color: mark.color,
        }],
        MarkShape::Strike => vec![MarkQuad {
            bounds: Rectangle::new(
                Point::new(rect.x, rect.y + (rect.height - UNDERLINE_THICKNESS) / 2.0),
                Size::new(rect.width, UNDERLINE_THICKNESS),
            ),
            radius: 0.0,
            color: mark.color,
        }],
        MarkShape::Squiggle => {
            // At most SQUIGGLE_MAX_SEGMENTS quads per segment: a very long segment gets a coarser
            // zigzag rather than one quad per SQUIGGLE_STEP. Each segment is one visible line of
            // one mark.
            let end = rect.x + rect.width;
            let step = (rect.width / SQUIGGLE_MAX_SEGMENTS).max(SQUIGGLE_STEP);
            let mut quads = Vec::new();
            let mut x = rect.x;
            let mut odd = false;
            while x < end {
                let width = step.min(end - x);
                let y = if odd {
                    bottom - SQUIGGLE_HEIGHT
                } else {
                    bottom
                };
                quads.push(MarkQuad {
                    bounds: Rectangle::new(Point::new(x, y), Size::new(width, UNDERLINE_THICKNESS)),
                    radius: 0.0,
                    color: mark.color,
                });
                x += step;
                odd = !odd;
            }
            quads
        }
    }
}

/// Paints one segment of a mark (see [`mark_quads`]).
fn paint_mark(renderer: &mut iced::Renderer, mark: &Mark, rect: Rectangle) {
    for quad in mark_quads(mark, rect) {
        renderer.fill_quad(
            Quad {
                bounds: quad.bounds,
                border: Border {
                    radius: quad.radius.into(),
                    ..Border::default()
                },
                ..Quad::default()
            },
            quad.color,
        );
    }
}

/// The emphasis of a span of text: the style kinds that cover it, merged. Strike and underline
/// are marks, so they are not in it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Emphasis {
    bold: bool,
    italic: bool,
    code: bool,
    link: bool,
    muted: bool,
}

impl Emphasis {
    /// The emphasis that `kind` adds to its text.
    fn of(kind: StyleKind) -> Self {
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

    /// The emphasis of two kinds that both cover the same text.
    fn merge(self, other: Self) -> Self {
        Self {
            bold: self.bold || other.bold,
            italic: self.italic || other.italic,
            code: self.code || other.code,
            link: self.link || other.link,
            muted: self.muted || other.muted,
        }
    }

    /// The format of this emphasis over the editor's font `base`. A link colour wins over the
    /// muted one. Code uses the system monospace family, as the rich text widget does.
    fn format(self, base: Font, colors: &StyleColors) -> highlighter::Format<Font> {
        let font = (self.bold || self.italic || self.code).then_some(Font {
            family: if self.code {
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
fn line_spans(styles: &[rich::Style], line: &str, start: usize) -> Vec<(Range<usize>, Emphasis)> {
    let end = start + line.len();
    let ranges: Vec<(Range<usize>, Emphasis)> = styles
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
fn floor_boundary(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// Whether the lines may still hold formats after a draw: with style ranges they do, and without
/// them until the draw reached the last of the `lines` (`reached` lines were highlighted).
fn stays_styled(styles_empty: bool, reached: usize, lines: usize) -> bool {
    !styles_empty || reached < lines
}

/// Highlights the style ranges line by line, for the editor's draw. A highlighter is made for
/// each draw and starts at the first line, so it counts the lines and the bytes before them.
struct StyleHighlighter {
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
fn style_marks(styles: &[rich::Style], colors: &StyleColors) -> Vec<Mark> {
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

/// The state of a [`TextEditor`].
struct State {
    focus: Option<Focus>,
    preedit: Option<input_method::Preedit>,
    last_click: Option<mouse::Click>,
    drag_click: Option<mouse::click::Kind>,
    partial_scroll: f32,
    /// The mark pressed, until the button is released or the pointer drags.
    pressed_mark: Option<PressedMark>,
}

#[derive(Debug, Clone)]
struct PressedMark {
    source: &'static str,
    id: u64,
    anchor: Rectangle,
}

#[derive(Debug, Clone)]
struct Focus {
    updated_at: Instant,
    now: Instant,
    is_window_focused: bool,
}

impl Focus {
    const CURSOR_BLINK_INTERVAL_MILLIS: u128 = 500;

    fn now() -> Self {
        let now = Instant::now();

        Self {
            updated_at: now,
            now,
            is_window_focused: true,
        }
    }

    fn is_cursor_visible(&self) -> bool {
        self.is_window_focused
            && ((self.now - self.updated_at).as_millis() / Self::CURSOR_BLINK_INTERVAL_MILLIS)
                .is_multiple_of(2)
    }
}

impl operation::Focusable for State {
    fn is_focused(&self) -> bool {
        self.focus.is_some()
    }

    fn focus(&mut self) {
        self.focus = Some(Focus::now());
    }

    fn unfocus(&mut self) {
        self.focus = None;
    }
}

impl<Message> Widget<Message, Theme, iced::Renderer> for TextEditor<'_, Message> {
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<State>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(State {
            focus: None,
            preedit: None,
            last_click: None,
            drag_click: None,
            partial_scroll: 0.0,
            pressed_mark: None,
        })
    }

    fn size(&self) -> Size<Length> {
        Size {
            width: self.width,
            height: self.height,
        }
    }

    fn layout(
        &mut self,
        _tree: &mut widget::Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let mut internal = self.content.0.borrow_mut();

        let limits = limits
            .width(self.width)
            .height(self.height)
            .min_height(self.min_height)
            .max_height(self.max_height);

        internal.editor.update(
            limits.shrink(self.padding).max(),
            self.font
                .unwrap_or_else(|| core_text::Renderer::default_font(renderer)),
            self.text_size
                .unwrap_or_else(|| core_text::Renderer::default_size(renderer)),
            self.line_height,
            self.wrapping,
            &mut PlainText,
        );

        match self.height {
            Length::Fill | Length::FillPortion(_) | Length::Fixed(_) => {
                layout::Node::new(limits.max())
            }
            Length::Shrink => {
                let min_bounds = internal.editor.min_bounds();

                layout::Node::new(
                    limits
                        .height(min_bounds.height)
                        .max()
                        .expand(Size::new(0.0, self.padding.y())),
                )
            }
        }
    }

    fn update(
        &mut self,
        tree: &mut widget::Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let Some(on_edit) = self.on_edit.as_ref() else {
            return;
        };

        let state = tree.state.downcast_mut::<State>();
        let is_redraw = matches!(event, Event::Window(window::Event::RedrawRequested(_now)),);

        match event {
            Event::Window(window::Event::Unfocused) => {
                if let Some(focus) = &mut state.focus {
                    focus.is_window_focused = false;
                }
            }
            Event::Window(window::Event::Focused) => {
                if let Some(focus) = &mut state.focus {
                    focus.is_window_focused = true;
                    focus.updated_at = Instant::now();

                    shell.request_redraw();
                }
            }
            Event::Window(window::Event::RedrawRequested(now)) => {
                if let Some(focus) = &mut state.focus
                    && focus.is_window_focused
                {
                    focus.now = *now;

                    let millis_until_redraw = Focus::CURSOR_BLINK_INTERVAL_MILLIS
                        - (focus.now - focus.updated_at).as_millis()
                            % Focus::CURSOR_BLINK_INTERVAL_MILLIS;

                    shell.request_redraw_at(
                        focus.now + Duration::from_millis(millis_until_redraw as u64),
                    );
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                state.pressed_mark = self.mark_under(layout, cursor);
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if let (Some(pressed), Some(on_click)) =
                    (state.pressed_mark.take(), self.on_mark_click.as_ref())
                {
                    shell.publish(on_click(MarkClick {
                        source: pressed.source,
                        id: pressed.id,
                        anchor: pressed.anchor,
                    }));
                }
            }
            _ => {}
        }

        if let Some(update) = Update::from_event(
            event,
            state,
            layout.bounds(),
            self.padding,
            cursor,
            self.key_binding.as_deref(),
        ) {
            match update {
                Update::Click(click) => {
                    let action = match click.kind() {
                        mouse::click::Kind::Single => Action::Click(click.position()),
                        mouse::click::Kind::Double => Action::SelectWord,
                        mouse::click::Kind::Triple => Action::SelectLine,
                    };

                    state.focus = Some(Focus::now());
                    state.last_click = Some(click);
                    state.drag_click = Some(click.kind());

                    shell.publish(on_edit(action));
                    shell.capture_event();
                }
                Update::Drag(position) => {
                    state.pressed_mark = None;
                    shell.publish(on_edit(Action::Drag(position)));
                }
                Update::Release => {
                    state.drag_click = None;
                }
                Update::Scroll(lines) => {
                    let bounds = self.content.0.borrow().editor.bounds();

                    if bounds.height >= i32::MAX as f32 {
                        return;
                    }

                    let lines = lines + state.partial_scroll;
                    state.partial_scroll = lines.fract();

                    shell.publish(on_edit(Action::Scroll {
                        lines: lines as i32,
                    }));
                    shell.capture_event();
                }
                Update::InputMethod(update) => match update {
                    Ime::Toggle(is_open) => {
                        state.preedit = is_open.then(input_method::Preedit::new);

                        shell.request_redraw();
                    }
                    Ime::Preedit { content, selection } => {
                        state.preedit = Some(input_method::Preedit {
                            content,
                            selection,
                            text_size: self.text_size,
                        });

                        shell.request_redraw();
                    }
                    Ime::Commit(text) => {
                        // The composition is over once committed: Enter is the editor's again,
                        // even if the IME sends no closing event.
                        state.preedit = None;
                        shell.publish(on_edit(Action::Edit(Edit::Paste(Arc::new(text)))));
                    }
                },
                Update::Binding(binding) => {
                    if !matches!(binding, Binding::Unfocus) {
                        shell.capture_event();
                    }

                    apply_binding(binding, self.content, state, on_edit, clipboard, shell);

                    if let Some(focus) = &mut state.focus {
                        focus.updated_at = Instant::now();
                    }
                }
            }
        }

        let status = {
            let is_disabled = self.on_edit.is_none();
            let is_hovered = cursor.is_over(layout.bounds());

            if is_disabled {
                Status::Disabled
            } else if state.focus.is_some() {
                Status::Focused { is_hovered }
            } else if is_hovered {
                Status::Hovered
            } else {
                Status::Active
            }
        };

        if is_redraw {
            self.last_status = Some(status);

            shell.request_input_method(&self.input_method(state, renderer, layout));
        } else if self
            .last_status
            .is_some_and(|last_status| status != last_status)
        {
            shell.request_redraw();
        }
    }

    fn draw(
        &self,
        tree: &widget::Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        _defaults: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();

        let mut internal = self.content.0.borrow_mut();
        let state = tree.state.downcast_ref::<State>();

        let font = self
            .font
            .unwrap_or_else(|| core_text::Renderer::default_font(renderer));

        // Without style ranges, nothing is highlighted, unless the formats of an earlier draw are
        // still on the lines: then the draws reset them. The editor only highlights the lines up
        // to the last visible one, so the reset is kept up until a draw has reached the last line.
        if !self.styles.is_empty() || internal.styled {
            let lines = internal.editor.line_count();
            let mut highlighter = StyleHighlighter::new(&self.styles);
            let colors = self.style_colors;
            internal
                .editor
                .highlight(font, &mut highlighter, |emphasis: &Emphasis| {
                    emphasis.format(font, &colors)
                });
            internal.styled =
                stays_styled(self.styles.is_empty(), highlighter.current_line(), lines);
        }

        let style = Catalog::style(
            theme,
            &self.class,
            self.last_status.unwrap_or(Status::Active),
        );

        renderer.fill_quad(
            Quad {
                bounds,
                border: style.border,
                ..Quad::default()
            },
            style.background,
        );

        let text_bounds = bounds.shrink(self.padding);

        if internal.editor.is_empty() {
            if let Some(placeholder) = self.placeholder.clone() {
                renderer.fill_text(
                    Text {
                        content: placeholder.into_owned(),
                        bounds: text_bounds.size(),
                        size: self
                            .text_size
                            .unwrap_or_else(|| core_text::Renderer::default_size(renderer)),
                        line_height: self.line_height,
                        font,
                        align_x: text::Alignment::Default,
                        align_y: iced::alignment::Vertical::Top,
                        shaping: text::Shaping::Advanced,
                        wrapping: self.wrapping,
                    },
                    text_bounds.position(),
                    style.placeholder,
                    text_bounds,
                );
            }
        } else {
            let translation = text_bounds.position() - Point::ORIGIN;
            // The style marks follow the decorations, so their indexes are past `self.marks`.
            // They are painted here and never clicked: `mark_under` reads `self.marks` only.
            let styled = style_marks(&self.styles, &self.style_colors);
            let joined: Vec<Mark>;
            let marks: &[Mark] = if styled.is_empty() {
                &self.marks
            } else {
                joined = self.marks.iter().cloned().chain(styled).collect();
                &joined
            };
            let segments = if marks.is_empty() {
                Vec::new()
            } else {
                mark_segments(internal.editor.buffer(), marks)
            };
            let is_chip = |index: usize| matches!(marks[index].shape, MarkShape::Chip { .. });

            // Chips go under the text, in the same draw pass and without a layer: a layer is
            // composited above the primitives drawn before it, which would hide the text. Each
            // chip is clipped to the text bounds by hand instead.
            for (index, rect) in segments.iter().filter(|(index, _)| is_chip(*index)) {
                if let Some(clipped) = (*rect + translation).intersection(&text_bounds) {
                    paint_mark(renderer, &marks[*index], clipped);
                }
            }

            renderer.fill_editor(
                &internal.editor,
                text_bounds.position(),
                style.value,
                text_bounds,
            );

            renderer.with_layer(text_bounds, |renderer| {
                for (index, rect) in segments.iter().filter(|(index, _)| !is_chip(*index)) {
                    paint_mark(renderer, &marks[*index], *rect + translation);
                }
            });
        }

        let translation = text_bounds.position() - Point::ORIGIN;

        if let Some(focus) = state.focus.as_ref() {
            match internal.editor.selection() {
                iced::advanced::text::editor::Selection::Caret(position)
                    if focus.is_cursor_visible() =>
                {
                    let cursor = Rectangle::new(
                        position + translation,
                        Size::new(
                            1.0,
                            f32::from(
                                self.line_height
                                    .to_absolute(self.text_size.unwrap_or_else(|| {
                                        core_text::Renderer::default_size(renderer)
                                    })),
                            ),
                        ),
                    );

                    if let Some(clipped_cursor) = text_bounds.intersection(&cursor) {
                        renderer.fill_quad(
                            Quad {
                                bounds: clipped_cursor,
                                ..Quad::default()
                            },
                            style.value,
                        );
                    }
                }
                iced::advanced::text::editor::Selection::Range(ranges) => {
                    for range in ranges
                        .into_iter()
                        .filter_map(|range| text_bounds.intersection(&(range + translation)))
                    {
                        renderer.fill_quad(
                            Quad {
                                bounds: range,
                                ..Quad::default()
                            },
                            style.selection,
                        );
                    }
                }
                iced::advanced::text::editor::Selection::Caret(_) => {}
            }
        }
    }

    fn mouse_interaction(
        &self,
        _tree: &widget::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let is_disabled = self.on_edit.is_none();

        if cursor.is_over(layout.bounds()) {
            if is_disabled {
                mouse::Interaction::NotAllowed
            } else {
                mouse::Interaction::Text
            }
        } else {
            mouse::Interaction::default()
        }
    }

    fn operate(
        &mut self,
        tree: &mut widget::Tree,
        layout: Layout<'_>,
        _renderer: &iced::Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        let state = tree.state.downcast_mut::<State>();

        operation.focusable(self.id.as_ref(), layout.bounds(), state);
    }
}

impl<'a, Message> From<TextEditor<'a, Message>> for iced::Element<'a, Message>
where
    Message: 'a,
{
    fn from(text_editor: TextEditor<'a, Message>) -> Self {
        Self::new(text_editor)
    }
}

/// Runs `binding` on the editor, as the stock widget does.
fn apply_binding<Message>(
    binding: Binding<Message>,
    content: &Content,
    state: &mut State,
    on_edit: &dyn Fn(Action) -> Message,
    clipboard: &mut dyn Clipboard,
    shell: &mut Shell<'_, Message>,
) {
    let mut publish = |action| shell.publish(on_edit(action));

    match binding {
        Binding::Unfocus => {
            state.focus = None;
            state.drag_click = None;
        }
        Binding::Copy => {
            if let Some(selection) = content.selection() {
                clipboard.write(clipboard::Kind::Standard, selection);
            }
        }
        Binding::Cut => {
            if let Some(selection) = content.selection() {
                clipboard.write(clipboard::Kind::Standard, selection);

                publish(Action::Edit(Edit::Delete));
            }
        }
        Binding::Paste => {
            if let Some(contents) = clipboard.read(clipboard::Kind::Standard) {
                publish(Action::Edit(Edit::Paste(Arc::new(contents))));
            }
        }
        Binding::Move(motion) => publish(Action::Move(motion)),
        Binding::Select(motion) => publish(Action::Select(motion)),
        Binding::SelectWord => publish(Action::SelectWord),
        Binding::SelectLine => publish(Action::SelectLine),
        Binding::SelectAll => publish(Action::SelectAll),
        Binding::Insert(c) => publish(Action::Edit(Edit::Insert(c))),
        Binding::Enter => publish(Action::Edit(Edit::Enter)),
        Binding::Backspace => publish(Action::Edit(Edit::Backspace)),
        Binding::Delete => publish(Action::Edit(Edit::Delete)),
        Binding::Sequence(sequence) => {
            for binding in sequence {
                apply_binding(binding, content, state, on_edit, clipboard, shell);
            }
        }
        Binding::Custom(message) => shell.publish(message),
    }
}

/// Whether an IME composition holds text. An IME that is switched on with nothing typed yet has
/// an empty preedit, and that must not take Enter from the editor.
fn preedit_is_open(preedit: Option<&input_method::Preedit>) -> bool {
    preedit.is_some_and(|preedit| !preedit.content.is_empty())
}

enum Update<Message> {
    Click(mouse::Click),
    Drag(Point),
    Release,
    Scroll(f32),
    InputMethod(Ime),
    Binding(Binding<Message>),
}

enum Ime {
    Toggle(bool),
    Preedit {
        content: String,
        selection: Option<Range<usize>>,
    },
    Commit(String),
}

impl<Message> Update<Message> {
    fn from_event(
        event: &Event,
        state: &State,
        bounds: Rectangle,
        padding: Padding,
        cursor: mouse::Cursor,
        key_binding: Option<&dyn Fn(KeyPress) -> Option<Binding<Message>>>,
    ) -> Option<Self> {
        let binding = |binding| Some(Update::Binding(binding));

        match event {
            Event::Mouse(event) => match event {
                mouse::Event::ButtonPressed(mouse::Button::Left) => {
                    if let Some(cursor_position) = cursor.position_in(bounds) {
                        let cursor_position =
                            cursor_position - Vector::new(padding.left, padding.top);

                        let click = mouse::Click::new(
                            cursor_position,
                            mouse::Button::Left,
                            state.last_click,
                        );

                        Some(Update::Click(click))
                    } else if state.focus.is_some() {
                        binding(Binding::Unfocus)
                    } else {
                        None
                    }
                }
                mouse::Event::ButtonReleased(mouse::Button::Left) => Some(Update::Release),
                mouse::Event::CursorMoved { .. } => match state.drag_click {
                    Some(mouse::click::Kind::Single) => {
                        let cursor_position =
                            cursor.position_in(bounds)? - Vector::new(padding.left, padding.top);

                        Some(Update::Drag(cursor_position))
                    }
                    _ => None,
                },
                mouse::Event::WheelScrolled { delta } if cursor.is_over(bounds) => {
                    Some(Update::Scroll(match delta {
                        mouse::ScrollDelta::Lines { y, .. } => {
                            if y.abs() > 0.0 {
                                y.signum() * -(y.abs() * 4.0).max(1.0)
                            } else {
                                0.0
                            }
                        }
                        mouse::ScrollDelta::Pixels { y, .. } => -y / 4.0,
                    }))
                }
                _ => None,
            },
            Event::InputMethod(event) => match event {
                input_method::Event::Opened | input_method::Event::Closed => Some(
                    Update::InputMethod(Ime::Toggle(matches!(event, input_method::Event::Opened))),
                ),
                input_method::Event::Preedit(content, selection) if state.focus.is_some() => {
                    Some(Update::InputMethod(Ime::Preedit {
                        content: content.clone(),
                        selection: selection.clone(),
                    }))
                }
                input_method::Event::Commit(content) if state.focus.is_some() => {
                    Some(Update::InputMethod(Ime::Commit(content.clone())))
                }
                _ => None,
            },
            Event::Keyboard(keyboard::Event::KeyPressed {
                key,
                modified_key,
                physical_key,
                modifiers,
                text,
                ..
            }) => {
                let status = if state.focus.is_some() {
                    Status::Focused {
                        is_hovered: cursor.is_over(bounds),
                    }
                } else {
                    Status::Active
                };

                let key_press = KeyPress {
                    key: key.clone(),
                    modified_key: modified_key.clone(),
                    physical_key: *physical_key,
                    modifiers: *modifiers,
                    text: text.as_ref().map(|text| text.to_string()),
                    status,
                    preedit: preedit_is_open(state.preedit.as_ref()),
                };

                if let Some(key_binding) = key_binding {
                    key_binding(key_press)
                } else {
                    Binding::from_key_press(key_press.into_stock())
                }
                .map(Self::Binding)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_open_ime_with_an_empty_preedit_is_not_a_composition() {
        assert!(!preedit_is_open(None));
        assert!(!preedit_is_open(Some(&input_method::Preedit::new())));
    }

    #[test]
    fn a_preedit_with_text_is_a_composition() {
        let preedit = input_method::Preedit {
            content: "a".to_owned(),
            selection: None,
            text_size: None,
        };
        assert!(preedit_is_open(Some(&preedit)));
    }

    fn mark(shape: MarkShape) -> Mark {
        Mark {
            source: "pills",
            id: 1,
            range: 0..5,
            color: Color::BLACK,
            shape,
        }
    }

    #[test]
    fn a_chip_is_one_rounded_quad_over_its_segment() {
        let fill = Color::WHITE;
        let rect = Rectangle::new(Point::new(10.0, 20.0), Size::new(40.0, 18.0));
        let quads = mark_quads(&mark(MarkShape::Chip { fill, radius: 4.0 }), rect);
        assert_eq!(
            quads,
            vec![MarkQuad {
                bounds: rect,
                radius: 4.0,
                color: fill,
            }]
        );
    }

    #[test]
    fn an_underline_sits_on_the_bottom_edge_of_its_segment() {
        let rect = Rectangle::new(Point::new(10.0, 20.0), Size::new(40.0, 18.0));
        let quads = mark_quads(&mark(MarkShape::Underline), rect);
        assert_eq!(
            quads,
            vec![MarkQuad {
                bounds: Rectangle::new(
                    Point::new(10.0, 36.5),
                    Size::new(40.0, UNDERLINE_THICKNESS),
                ),
                radius: 0.0,
                color: Color::BLACK,
            }]
        );
    }

    #[test]
    fn a_strike_is_a_line_through_the_middle_of_its_segment() {
        let rect = Rectangle::new(Point::new(10.0, 20.0), Size::new(40.0, 18.0));
        let quads = mark_quads(&mark(MarkShape::Strike), rect);
        assert_eq!(
            quads,
            vec![MarkQuad {
                bounds: Rectangle::new(
                    Point::new(10.0, 28.25),
                    Size::new(40.0, UNDERLINE_THICKNESS),
                ),
                radius: 0.0,
                color: Color::BLACK,
            }]
        );
    }

    #[test]
    fn cleared_styles_reset_every_line_before_the_draws_stop() {
        // Styles on: the lines keep their formats.
        assert!(stays_styled(false, 0, 40));
        // Styles cleared: the draw showed the first 20 lines of 40, so the rest keeps its formats.
        assert!(stays_styled(true, 20, 40));
        // Styles cleared and the last line reached: nothing is left to reset.
        assert!(!stays_styled(true, 40, 40));
    }

    fn style(start: usize, end: usize, kind: StyleKind) -> rich::Style {
        rich::Style { start, end, kind }
    }

    fn emphasis(of: &[StyleKind]) -> Emphasis {
        of.iter().fold(Emphasis::default(), |sum, kind| {
            sum.merge(Emphasis::of(*kind))
        })
    }

    #[test]
    fn no_style_or_no_text_gives_no_spans() {
        assert!(line_spans(&[], "abc", 0).is_empty());
        assert!(line_spans(&[style(0, 3, StyleKind::Bold)], "", 0).is_empty());
        assert!(line_spans(&[style(0, 2, StyleKind::Strike)], "ab", 0).is_empty());
        assert!(line_spans(&[style(0, 2, StyleKind::Underline)], "ab", 0).is_empty());
    }

    #[test]
    fn bold_covers_its_bytes_of_the_line() {
        let bold = emphasis(&[StyleKind::Bold]);
        assert_eq!(
            line_spans(&[style(3, 5, StyleKind::Bold)], "ab cd", 0),
            vec![(3..5, bold)]
        );
    }

    #[test]
    fn overlapping_bold_and_italic_merge_where_both_cover() {
        let styles = [style(0, 6, StyleKind::Bold), style(2, 4, StyleKind::Italic)];
        assert_eq!(
            line_spans(&styles, "abcdef", 0),
            vec![
                (0..2, emphasis(&[StyleKind::Bold])),
                (2..4, emphasis(&[StyleKind::Bold, StyleKind::Italic])),
                (4..6, emphasis(&[StyleKind::Bold])),
            ]
        );
    }

    #[test]
    fn multibyte_ranges_are_byte_offsets_of_the_line() {
        // The line starts at byte 10 of the text; "本語" is bytes 6..9 of the line.
        let styles = [style(16, 19, StyleKind::Bold)];
        assert_eq!(
            line_spans(&styles, "日本語", 10),
            vec![(6..9, emphasis(&[StyleKind::Bold]))]
        );
    }

    #[test]
    fn a_range_that_starts_inside_a_character_moves_down_to_its_start() {
        // Bytes 1..4 of "日本" begin inside 日 and end inside 本: they become 0..3.
        assert_eq!(
            line_spans(&[style(1, 4, StyleKind::Bold)], "日本", 0),
            vec![(0..3, emphasis(&[StyleKind::Bold]))]
        );
    }

    #[test]
    fn a_range_across_two_lines_is_cut_for_each_line() {
        // The text is "ab\ncd"; bold on bytes 1..4 covers "b\nc".
        let styles = [style(1, 4, StyleKind::Bold)];
        let bold = emphasis(&[StyleKind::Bold]);
        assert_eq!(line_spans(&styles, "ab", 0), vec![(1..2, bold)]);
        assert_eq!(line_spans(&styles, "cd", 3), vec![(0..1, bold)]);
    }

    #[test]
    fn the_highlighter_gives_each_line_its_own_spans() {
        let settings = vec![style(1, 4, StyleKind::Bold)];
        let mut highlighter = StyleHighlighter::new(&settings);
        let first: Vec<_> = highlighter.highlight_line("ab").collect();
        let second: Vec<_> = highlighter.highlight_line("cd").collect();
        let bold = emphasis(&[StyleKind::Bold]);
        assert_eq!(first, vec![(1..2, bold)]);
        assert_eq!(second, vec![(0..1, bold)]);
        assert_eq!(highlighter.current_line(), 2);
    }

    #[test]
    fn a_link_colour_wins_over_the_muted_one_and_plain_text_has_no_format() {
        let colors = StyleColors {
            link: Color::BLACK,
            muted: Color::WHITE,
            text: Color::BLACK,
        };
        let base = Font::default();
        let link = emphasis(&[StyleKind::Link, StyleKind::Quote]).format(base, &colors);
        assert_eq!(
            link,
            highlighter::Format {
                color: Some(Color::BLACK),
                font: None,
            }
        );
        let quote = emphasis(&[StyleKind::ListMarker]).format(base, &colors);
        assert_eq!(quote.color, Some(Color::WHITE));
        assert_eq!(
            Emphasis::default().format(base, &colors),
            highlighter::Format::default()
        );
    }

    #[test]
    fn bold_and_italic_change_the_font_and_code_is_monospace() {
        let colors = StyleColors::default();
        let base = Font::default();
        let both = emphasis(&[StyleKind::Bold, StyleKind::Italic]).format(base, &colors);
        assert_eq!(
            both.font,
            Some(Font {
                weight: Weight::Bold,
                style: FontStyle::Italic,
                ..base
            })
        );
        let code = emphasis(&[StyleKind::Code]).format(base, &colors);
        assert_eq!(
            code.font,
            Some(Font {
                family: Font::MONOSPACE.family,
                ..base
            })
        );
    }

    #[test]
    fn underline_and_strike_are_marks_in_the_text_colour() {
        let colors = StyleColors {
            link: Color::BLACK,
            muted: Color::BLACK,
            text: Color::WHITE,
        };
        let styles = [
            style(0, 2, StyleKind::Bold),
            style(1, 3, StyleKind::Underline),
            style(4, 5, StyleKind::Strike),
        ];
        assert_eq!(
            style_marks(&styles, &colors),
            vec![
                Mark {
                    source: STYLE_SOURCE,
                    id: 1,
                    range: 1..3,
                    color: Color::WHITE,
                    shape: MarkShape::Underline,
                },
                Mark {
                    source: STYLE_SOURCE,
                    id: 2,
                    range: 4..5,
                    color: Color::WHITE,
                    shape: MarkShape::Strike,
                },
            ]
        );
    }
}
