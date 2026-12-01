//! The widget that draws a [`Flow`] (5.5c): one iced widget for the whole document, so that a
//! selection can run across blocks. Each row is one paragraph, split at the ends of the selection
//! so that the highlight is exact. The paragraphs live in the widget state and are rebuilt only
//! when the document, the width, the tokens or the cut of a row changes.
//!
//! The widget also owns the pointer and the keyboard of the selection: a press, a drag (past
//! [`DRAG_THRESHOLD`] pixels), double and triple clicks, Shift+click, Ctrl+C, Ctrl+A when focused,
//! and the horizontal scroll of the code blocks.

use std::collections::BTreeMap;
use std::sync::Arc;

use iced::advanced::clipboard::{Clipboard, Kind};
use iced::advanced::image::{Image, Renderer as _};
use iced::advanced::layout::{self, Layout};
use iced::advanced::mouse::Click;
use iced::advanced::mouse::click::Kind as ClickKind;
use iced::advanced::renderer::{self, Quad, Renderer as _};
use iced::advanced::text::{self, Hit, Paragraph as _, Renderer as _};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Shell, Widget};
use iced::widget::image::Handle;
use iced::widget::text::{LineHeight, Shaping, Span, Wrapping};
use iced::{
    Border, Color, Event, Font, Length, Pixels, Point, Rectangle, Size, Theme, Vector, keyboard,
    mouse,
};

use super::flow::{Flow, Frame, Gap, Role, Row, Run, TextSize};
use super::model::Style;
use super::select::{
    Pos, Selection, clamp, copy_text, select_all, select_block, selected_text, word_at,
};
use super::view::Target;
use crate::t;
use crate::theme::{Tokens, fonts};
use crate::widgets::avatar;

/// Width of the bar that marks a block quote, in logical pixels. A fixed rule, not a token
/// (the tokens have no border of this width): it is a hairline, the same weight as the separator.
const QUOTE_BAR: f32 = 2.0;

/// Height of a rule, in logical pixels: the hairline the separator draws.
const RULE_HEIGHT: f32 = 1.0;

/// How many times the body size an emoji-only message is drawn at. A factor, not a token: no
/// token gives a display size for emoji.
const BIG_EMOJI_SCALE: f32 = 3.0;

/// Largest size of an emoji-only message, in logical pixels. The cap keeps a big emoji from
/// growing past the size of a heading in a timeline row, whatever the body size is (no token
/// gives it).
const BIG_EMOJI_MAX: f32 = 48.0;

/// How far, in logical pixels, the pointer must move with the button down before a press becomes
/// a drag. Below it, the release is a click.
const DRAG_THRESHOLD: f32 = 4.0;

/// Pixels a wheel line scrolls a code block sideways. A factor, not a token.
const LINE_STEP: f32 = 40.0;

type Renderer = iced::Renderer;

/// A paragraph of the renderer, one per row of text.
type Paragraph = <Renderer as text::Renderer>::Paragraph;

/// The whole document, drawn and driven by the pointer and the keyboard. `key` is the hash of
/// `flow`: a change of it means a new document, and the selection is cleared.
pub struct DocWidget<'a, M> {
    flow: Flow,
    key: u64,
    tokens: Arc<Tokens>,
    /// What a click on a link, a pill or a hidden spoiler sends. `None`: the text is only
    /// selectable, a click does nothing.
    on_click: Option<Box<dyn Fn(Target) -> M + 'a>>,
    /// The loaded custom emoji of the document, by `mxc://` URI: the runs of these are drawn as
    /// images over their placeholder.
    images: BTreeMap<String, Handle>,
}

impl<'a, M> DocWidget<'a, M> {
    pub(super) fn new(
        flow: Flow,
        key: u64,
        tokens: Arc<Tokens>,
        on_click: Option<Box<dyn Fn(Target) -> M + 'a>>,
        images: BTreeMap<String, Handle>,
    ) -> Self {
        Self {
            flow,
            key,
            tokens,
            on_click,
            images,
        }
    }
}

/// What the widget keeps between two builds of the UI.
#[derive(Default)]
struct State {
    /// The paragraphs of the rows, with the cuts they were built with.
    built: Option<Built>,
    /// Where the rows and the code blocks are, relative to the widget.
    geometry: Geometry,
    selection: Option<Selection>,
    press: Option<Press>,
    /// Set by a press inside the widget, cleared by a press outside it. The keyboard shortcuts
    /// (Ctrl+C, Ctrl+A) act only while it is set: with several rich texts on a screen, the
    /// shortcut goes to the one the user pressed last.
    focused: bool,
    last_click: Option<Click>,
    modifiers: keyboard::Modifiers,
    /// Horizontal offset of each code block, by its id.
    code_scroll: BTreeMap<u32, f32>,
}

/// The paragraphs of a flow, built for one width and one set of tokens.
struct Built {
    key: u64,
    width: f32,
    tokens: Arc<Tokens>,
    /// The indent of an item: the widest marker, and the gap after it.
    item_indent: f32,
    /// The gutter of the code blocks for their line numbers: the widest number, and the gap after
    /// it. Zero when no line is numbered.
    gutter: f32,
    /// The markers drawn on each row, in order (empty for most rows).
    markers: Vec<Vec<Marker>>,
    rows: Vec<RowBuild>,
}

/// The marker of a list item: its text, and its paragraph.
struct Marker {
    text: String,
    paragraph: Paragraph,
}

/// The paragraph of one row. `cuts` are the byte offsets where its spans are split, sorted.
#[derive(Default)]
struct RowBuild {
    cuts: Vec<usize>,
    /// `None` for a rule.
    paragraph: Option<Paragraph>,
    /// The line number of a code line, drawn in the gutter.
    number: Option<Paragraph>,
    /// One piece per span of the paragraph, in the same order.
    pieces: Vec<Piece>,
    /// The rectangles of each span, relative to the paragraph, cached when the row is built: a
    /// frame draws the highlights from them without asking the paragraph again.
    regions: Vec<Vec<Rectangle>>,
    height: f32,
    /// The width of the widest line of the row, unwrapped.
    content: f32,
}

/// A span of a row: its bytes in the row, what a click on it does, and how it is drawn.
struct Piece {
    range: std::ops::Range<usize>,
    target: Option<Target>,
    background: Option<Color>,
    underline: bool,
    strike: bool,
    color: Color,
    size: f32,
    line_height: f32,
    /// The image drawn over the span: a custom emoji.
    image: Option<Handle>,
    /// The avatar drawn over the span: a pill's.
    badge: Option<Badge>,
}

/// The avatar of a pill: a circle of `background` over the span of the pill, with its initials
/// (`paragraph`) drawn in `foreground`, centred.
struct Badge {
    background: Color,
    foreground: Color,
    paragraph: Paragraph,
}

/// Where each row and each code block is, relative to the widget. Rebuilt by every layout.
#[derive(Default)]
struct Geometry {
    rows: Vec<RowGeo>,
    boxes: Vec<CodeBox>,
    height: f32,
}

#[derive(Clone, Copy, Default)]
struct RowGeo {
    /// The top of the row, with the gap above it.
    top: f32,
    /// The top of the text.
    y: f32,
    height: f32,
    /// The bottom of the row, with the padding below a code block.
    bottom: f32,
    /// Where the frames end: the x of the content, and of the box of a code block.
    indent: f32,
    /// The x of the text: the indent, plus the padding of a code block.
    text_x: f32,
    /// The horizontal offset of a code block, clamped.
    scroll: f32,
}

/// The box of a code block: its rectangle and the widest line in it.
struct CodeBox {
    id: u32,
    rect: Rectangle,
    content: f32,
}

/// A press that may become a drag or a click.
struct Press {
    origin: Point,
    anchor: Pos,
    target: Option<Target>,
    dragging: bool,
    /// Whether the press was a single click (a double or triple click never clicks a link).
    single: bool,
}

/// What lies under a point of the widget.
#[derive(Default)]
struct Location {
    pos: Pos,
    target: Option<Target>,
    over_text: bool,
}

/// The x offsets of the containers of a row.
struct Indent {
    /// The x of each block quote bar, outermost first.
    quotes: Vec<f32>,
    /// The x of each marker drawn on this row.
    markers: Vec<f32>,
    /// The x where the content of the row starts.
    text: f32,
}

/// How a run is drawn and what a click on it does.
struct Attr {
    font: Font,
    color: Color,
    background: Option<Color>,
    underline: bool,
    strike: bool,
    target: Option<Target>,
}

impl<M> Widget<M, Theme, Renderer> for DocWidget<'_, M> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        _renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let state = tree.state.downcast_mut::<State>();
        let max = limits.max().width;
        let width = if max.is_finite() {
            max.max(0.0)
        } else {
            self.natural_width(state).max(limits.min().width.max(0.0))
        };
        self.prepare(state, width);
        layout::Node::new(Size::new(width, state.geometry.height))
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<State>();
        let Some(built) = state.built.as_ref() else {
            return;
        };
        let t = &*self.tokens;
        let bounds = layout.bounds();
        let origin = bounds.position();
        let selection = state.selection.filter(|s| !s.is_empty());
        let geometry = &state.geometry;

        for (row, geo) in self.flow.rows.iter().zip(&geometry.rows) {
            for x in indent(&row.frames, t, built.item_indent).quotes {
                let bar = Rectangle::new(
                    origin + Vector::new(x, geo.top),
                    Size::new(QUOTE_BAR, geo.bottom - geo.top),
                );
                fill(renderer, bar, t.colors.border_disabled, 0.0);
            }
        }
        for code in &geometry.boxes {
            let rect = absolute(origin, code.rect);
            fill(renderer, rect, t.colors.bg_subtle_secondary, t.radius.sm);
        }

        for (index, ((row, geo), build)) in self
            .flow
            .rows
            .iter()
            .zip(&geometry.rows)
            .zip(&built.rows)
            .enumerate()
        {
            if row.rule {
                let rule = Rectangle::new(
                    origin + Vector::new(geo.indent, geo.y),
                    Size::new((bounds.width - geo.indent).max(0.0), RULE_HEIGHT),
                );
                fill(renderer, rule, t.colors.border_disabled, 0.0);
                continue;
            }
            let Some(paragraph) = build.paragraph.as_ref() else {
                continue;
            };
            let clip = if row.code.is_some() {
                Rectangle::new(
                    origin + Vector::new(geo.indent, geo.top),
                    Size::new((bounds.width - geo.indent).max(0.0), geo.bottom - geo.top),
                )
            } else {
                bounds
            };
            let at = origin + Vector::new(geo.text_x - geo.scroll, geo.y);
            let covered = selection.and_then(|sel| {
                self.flow
                    .lines
                    .get(index)
                    .and_then(|line| sel.covered(index, line))
            });

            // Highlights are clipped to the block: a code line scrolled sideways does not paint
            // past its box.
            for (span, piece) in build.pieces.iter().enumerate() {
                let selected = covered.as_ref().is_some_and(|range| {
                    piece.range.start >= range.start && piece.range.end <= range.end
                });
                if piece.background.is_none() && !selected {
                    continue;
                }
                for region in build.regions.get(span).into_iter().flatten() {
                    let Some(shape) = shifted(at, *region).intersection(&clip) else {
                        continue;
                    };
                    if let Some(color) = piece.background {
                        fill(renderer, shape, color, 0.0);
                    }
                    if selected {
                        fill(renderer, shape, t.colors.bg_accent_selected, 0.0);
                    }
                }
            }

            renderer.fill_paragraph(paragraph, at, t.colors.text_primary, clip);

            // The line number sits in the gutter, right-aligned against the text. It does not
            // scroll with the code.
            if let Some(number) = build.number.as_ref() {
                let x = geo.text_x - t.space.x2 - number.min_width();
                renderer.fill_paragraph(
                    number,
                    origin + Vector::new(x, geo.y),
                    t.colors.text_secondary,
                    clip,
                );
            }

            // A custom emoji is drawn over its placeholder: the square of the span, centred.
            for (span, piece) in build.pieces.iter().enumerate() {
                let Some(handle) = piece.image.as_ref() else {
                    continue;
                };
                for region in build.regions.get(span).into_iter().flatten() {
                    renderer.draw_image(
                        Image::new(handle.clone()),
                        emoji_box(shifted(at, *region)),
                        clip,
                    );
                }
            }

            // A pill avatar is a circle over its placeholder, with the initials centred in it.
            for (span, piece) in build.pieces.iter().enumerate() {
                let Some(badge) = piece.badge.as_ref() else {
                    continue;
                };
                for region in build.regions.get(span).into_iter().flatten() {
                    let circle = emoji_box(shifted(at, *region));
                    fill(renderer, circle, badge.background, circle.width / 2.0);
                    let size = badge.paragraph.min_bounds();
                    let corner = circle.center() - Vector::new(size.width / 2.0, size.height / 2.0);
                    renderer.fill_paragraph(&badge.paragraph, corner, badge.foreground, clip);
                }
            }

            // iced draws glyphs only: the underline and the strike are lines under the span,
            // at the baseline of the text (the middle of its line height).
            for (span, piece) in build.pieces.iter().enumerate() {
                if !piece.underline && !piece.strike {
                    continue;
                }
                for region in build.regions.get(span).into_iter().flatten() {
                    let base = at
                        + Vector::new(
                            region.x,
                            region.y + piece.size + (piece.line_height - piece.size) / 2.0,
                        );
                    if piece.underline {
                        let line = Rectangle::new(
                            Point::new(base.x, base.y - piece.size * 0.08),
                            Size::new(region.width, 1.0),
                        );
                        if let Some(line) = line.intersection(&clip) {
                            fill(renderer, line, piece.color, 0.0);
                        }
                    }
                    if piece.strike {
                        let line = Rectangle::new(
                            Point::new(base.x, base.y - piece.size / 2.0),
                            Size::new(region.width, 1.0),
                        );
                        if let Some(line) = line.intersection(&clip) {
                            fill(renderer, line, piece.color, 0.0);
                        }
                    }
                }
            }

            let ind = indent(&row.frames, t, built.item_indent);
            for (marker, x) in built.markers[index].iter().zip(ind.markers) {
                renderer.fill_paragraph(
                    &marker.paragraph,
                    origin + Vector::new(x, geo.y),
                    t.colors.text_primary,
                    bounds,
                );
            }
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        _renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let state = tree.state.downcast_ref::<State>();
        let Some(built) = state.built.as_ref() else {
            return;
        };
        let bounds = layout.bounds();
        let origin = bounds.position();
        for (index, ((row, geo), line)) in self
            .flow
            .rows
            .iter()
            .zip(&state.geometry.rows)
            .zip(&self.flow.lines)
            .enumerate()
        {
            if row.rule {
                continue;
            }
            let rect = Rectangle::new(
                origin + Vector::new(geo.text_x, geo.y),
                Size::new((bounds.width - geo.text_x).max(0.0), geo.height),
            );
            operation.text(None, rect, &copy_text(line));
            // The markers are text too: ui-dump lists them with the rows.
            let ind = indent(&row.frames, &self.tokens, built.item_indent);
            for (marker, x) in built.markers[index].iter().zip(ind.markers) {
                let at = Rectangle::new(
                    origin + Vector::new(x, geo.y),
                    Size::new(marker.paragraph.min_width(), geo.height),
                );
                operation.text(None, at, &marker.text);
            }
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();
        if let Event::Mouse(mouse::Event::WheelScrolled { delta }) = event
            && scroll_code(state, self.tokens.space.x2, bounds, cursor, *delta)
        {
            shell.invalidate_layout();
            shell.request_redraw();
            shell.capture_event();
            return;
        }
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                state.modifiers = *modifiers;
            }
            Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) => {
                state.modifiers = *modifiers;
                // Ctrl+C and Ctrl+A belong to the widget the user pressed last (`focused`), and
                // only when no widget above has taken the key: a text field takes Ctrl+A itself.
                if state.focused
                    && !shell.is_event_captured()
                    && let keyboard::Key::Character(ch) = key
                    && modifiers.command()
                {
                    let ch = ch.as_str();
                    if ch.eq_ignore_ascii_case("c") {
                        if let Some(sel) = state.selection.filter(|s| !s.is_empty()) {
                            clipboard.write(Kind::Standard, selected_text(&self.flow.lines, sel));
                            shell.capture_event();
                        }
                    } else if ch.eq_ignore_ascii_case("a") {
                        let all = select_all(&self.flow.lines);
                        self.set_selection(state, shell, Some(all));
                        shell.capture_event();
                    }
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                match cursor.position_in(bounds) {
                    Some(point) => self.press(state, point, shell),
                    None => self.dismiss(state, shell),
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if let Some(press) = state.press.take() {
                    // The primary selection (what a middle click pastes on Linux) follows every
                    // release that leaves a selection: a drag, a double or triple click, and a
                    // Shift+click that extends one. A plain click leaves none.
                    if let Some(sel) = state.selection.filter(|s| !s.is_empty()) {
                        clipboard.write(Kind::Primary, selected_text(&self.flow.lines, sel));
                    }
                    if press.single
                        && !press.dragging
                        && let Some(target) = press.target
                        && let Some(on_click) = &self.on_click
                    {
                        shell.publish(on_click(target));
                        shell.capture_event();
                    }
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::CursorLeft) => {
                // The pointer left the window: a press left without its release must not keep
                // extending the selection when the pointer comes back.
                state.press = None;
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let moving = state
                    .press
                    .as_ref()
                    .map(|press| (press.origin, press.anchor, press.dragging));
                if let Some((origin, anchor, dragging)) = moving
                    && let Some(point) = cursor.position()
                {
                    let local = Point::new(point.x - bounds.x, point.y - bounds.y);
                    let dx = local.x - origin.x;
                    let dy = local.y - origin.y;
                    if dragging || dx * dx + dy * dy > DRAG_THRESHOLD * DRAG_THRESHOLD {
                        let focus = self.locate(state, local).pos;
                        if let Some(press) = state.press.as_mut() {
                            press.dragging = true;
                        }
                        self.set_selection(state, shell, Some(Selection { anchor, focus }));
                    }
                }
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        let state = tree.state.downcast_ref::<State>();
        let Some(point) = cursor.position_in(layout.bounds()) else {
            return mouse::Interaction::None;
        };
        let location = self.locate(state, point);
        if location.target.is_some() {
            mouse::Interaction::Pointer
        } else if location.over_text {
            mouse::Interaction::Text
        } else {
            mouse::Interaction::None
        }
    }
}

impl<M> DocWidget<'_, M> {
    /// Brings the paragraphs and the geometry up to date for `width`. The paragraphs of the rows
    /// whose cut did not change are kept.
    fn prepare(&self, state: &mut State, width: f32) {
        let t = &*self.tokens;
        if state
            .built
            .as_ref()
            .is_some_and(|built| built.key != self.key)
        {
            // A new document: the selection and the scroll offsets of its code blocks refer to
            // the old one.
            state.selection = None;
            state.press = None;
            state.code_scroll.clear();
        }
        let cuts = row_cuts(&self.flow, state.selection);
        let reuse = state.built.take().filter(|built| {
            built.key == self.key
                && built.width == width
                && Arc::ptr_eq(&built.tokens, &self.tokens)
        });
        let (item_indent, gutter, markers, mut previous) = match reuse {
            Some(built) => (built.item_indent, built.gutter, built.markers, built.rows),
            None => {
                let markers: Vec<Vec<Marker>> = self
                    .flow
                    .rows
                    .iter()
                    .map(|row| {
                        row.frames
                            .iter()
                            .filter_map(|frame| match frame {
                                Frame::Item {
                                    marker,
                                    shown: true,
                                } => Some(Marker {
                                    text: marker.clone(),
                                    paragraph: marker_paragraph(t, marker),
                                }),
                                _ => None,
                            })
                            .collect()
                    })
                    .collect();
                let widest = markers
                    .iter()
                    .flatten()
                    .map(|marker| marker.paragraph.min_width())
                    .fold(0.0, f32::max);
                let any = markers.iter().any(|row| !row.is_empty());
                let item_indent = if any { widest + t.space.x2 } else { 0.0 };
                (item_indent, gutter_of(t, &self.flow), markers, Vec::new())
            }
        };

        let mut rows = Vec::with_capacity(self.flow.rows.len());
        for (index, row) in self.flow.rows.iter().enumerate() {
            let cut = cuts.get(index).cloned().unwrap_or_default();
            match previous.get_mut(index) {
                Some(prior) if prior.cuts == cut => rows.push(std::mem::take(prior)),
                _ => rows.push(self.build_row(row, cut, item_indent, width)),
            }
        }

        let built = Built {
            key: self.key,
            width,
            tokens: Arc::clone(&self.tokens),
            item_indent,
            gutter,
            markers,
            rows,
        };
        state.geometry = self.place(&built, width, &state.code_scroll);
        state.built = Some(built);
    }

    /// The width the rows take with no bound: the widest row, unwrapped, with its indent. Lays
    /// the rows out unwrapped, so the state holds that layout until the caller prepares the
    /// widget at the width it chose.
    fn natural_width(&self, state: &mut State) -> f32 {
        self.prepare(state, f32::INFINITY);
        match state.built.as_ref() {
            Some(built) => built
                .rows
                .iter()
                .zip(&state.geometry.rows)
                .map(|(row, geo)| geo.text_x + row.content)
                .fold(0.0, f32::max),
            None => 0.0,
        }
    }

    /// The paragraph of one row, split at `cuts`.
    fn build_row(&self, row: &Row, cuts: Vec<usize>, item_indent: f32, width: f32) -> RowBuild {
        let t = &*self.tokens;
        if row.rule {
            return RowBuild {
                height: RULE_HEIGHT,
                ..RowBuild::default()
            };
        }
        let code = row.code.is_some();
        let size = size_of(t, row.size);
        let pad = if code { t.space.x2 } else { 0.0 };
        let text_x = indent(&row.frames, t, item_indent).text + pad;
        let wrap = if code {
            f32::INFINITY
        } else {
            (width - text_x).max(0.0)
        };
        let (spans, pieces) = spans_of(t, row, &cuts, size, &self.images);
        let paragraph = <Paragraph as text::Paragraph>::with_spans(text::Text {
            content: spans.as_slice(),
            bounds: Size::new(wrap, f32::INFINITY),
            size: Pixels(size),
            line_height: LineHeight::default(),
            font: Font::DEFAULT,
            align_x: text::Alignment::Default,
            align_y: iced::alignment::Vertical::Top,
            shaping: Shaping::Advanced,
            wrapping: if code {
                Wrapping::None
            } else {
                Wrapping::WordOrGlyph
            },
        });
        let height = paragraph.min_bounds().height.max(line_height(size));
        let content = paragraph.min_width();
        let regions = (0..pieces.len())
            .map(|span| paragraph.span_bounds(span))
            .collect();
        let number = row
            .code
            .and_then(|code| code.number)
            .map(|number| number_paragraph(t, &number.to_string()));
        RowBuild {
            cuts,
            paragraph: Some(paragraph),
            number,
            pieces,
            regions,
            height,
            content,
        }
    }

    /// Where each row, each code block and each marker is, from the built rows.
    fn place(&self, built: &Built, width: f32, offsets: &BTreeMap<u32, f32>) -> Geometry {
        let t = &*self.tokens;
        let pad = t.space.x2;
        let mut geometry = Geometry::default();
        let mut cursor = 0.0f32;
        for (row, build) in self.flow.rows.iter().zip(&built.rows) {
            let gap = match row.gap {
                Gap::None => 0.0,
                Gap::Small => t.space.x1,
                Gap::Large => t.space.x2,
            };
            let (first, last) = row.code.map_or((false, false), |c| (c.first, c.last));
            let top = cursor;
            let y = top + gap + if first { pad } else { 0.0 };
            let bottom = y + build.height + if last { pad } else { 0.0 };
            let start = indent(&row.frames, t, built.item_indent).text;
            let text_x = start
                + if row.code.is_some() {
                    pad + built.gutter
                } else {
                    0.0
                };
            geometry.rows.push(RowGeo {
                top,
                y,
                height: build.height,
                bottom,
                indent: start,
                text_x,
                scroll: 0.0,
            });
            cursor = bottom;
        }

        let mut block: Option<(u32, usize, f32)> = None;
        for (index, (row, build)) in self.flow.rows.iter().zip(&built.rows).enumerate() {
            let Some(code) = row.code else {
                continue;
            };
            if code.first {
                block = Some((code.id, index, 0.0));
            }
            if let Some(open) = block.as_mut() {
                open.2 = open.2.max(build.content);
            }
            if code.last
                && let Some((id, first, content)) = block.take()
            {
                let Some(top_row) = geometry.rows.get(first).copied() else {
                    continue;
                };
                let Some(bottom_row) = geometry.rows.get(index).copied() else {
                    continue;
                };
                let top = top_row.y - pad;
                let x = top_row.indent;
                let rect = Rectangle {
                    x,
                    y: top,
                    width: (width - x).max(0.0),
                    height: bottom_row.bottom - top,
                };
                geometry.boxes.push(CodeBox { id, rect, content });
            }
        }

        for (index, row) in self.flow.rows.iter().enumerate() {
            let Some(code) = row.code else {
                continue;
            };
            let Some(bx) = geometry.boxes.iter().find(|b| b.id == code.id) else {
                continue;
            };
            let inner = (bx.rect.width - 2.0 * pad).max(0.0);
            let offset = offsets.get(&code.id).copied().unwrap_or(0.0);
            let scroll = clamp_scroll(offset, bx.content, inner);
            if let Some(geo) = geometry.rows.get_mut(index) {
                geo.scroll = scroll;
            }
        }
        geometry.height = cursor;
        geometry
    }

    /// The row and the position in it under `point` (relative to the widget), and what lies
    /// there: a link, a pill or a hidden spoiler, and whether the point is over the text.
    fn locate(&self, state: &State, point: Point) -> Location {
        let Some(built) = state.built.as_ref() else {
            return Location::default();
        };
        let rows = &state.geometry.rows;
        let Some(last) = rows.len().checked_sub(1) else {
            return Location::default();
        };
        let index = rows.partition_point(|geo| geo.bottom <= point.y).min(last);
        let Some(geo) = rows.get(index).copied() else {
            return Location::default();
        };
        let Some(build) = built.rows.get(index) else {
            return Location::default();
        };
        let len = self.flow.lines.get(index).map_or(0, |line| line.text.len());
        let Some(paragraph) = build.paragraph.as_ref() else {
            return Location {
                pos: clamp(
                    &self.flow.lines,
                    Pos {
                        line: index,
                        byte: 0,
                    },
                ),
                target: None,
                over_text: false,
            };
        };
        let local = Point::new(point.x - geo.text_x + geo.scroll, point.y - geo.y);
        let inside = point.y >= geo.y && point.y <= geo.y + geo.height;
        let byte = match paragraph.hit_test(local) {
            Some(Hit::CharOffset(byte)) => byte,
            None => {
                if local.y < 0.0 || (local.y <= geo.height && local.x < 0.0) {
                    0
                } else {
                    len
                }
            }
        };
        let target = if inside {
            paragraph
                .hit_span(local)
                .and_then(|span| build.pieces.get(span))
                .and_then(|piece| piece.target.clone())
        } else {
            None
        };
        Location {
            pos: clamp(&self.flow.lines, Pos { line: index, byte }),
            target,
            over_text: inside,
        }
    }

    /// A press inside the widget: a click, a double or triple click (a word, a block), or a
    /// Shift+click that extends the selection.
    fn press(&self, state: &mut State, point: Point, shell: &mut Shell<'_, M>) {
        let location = self.locate(state, point);
        let click = Click::new(point, mouse::Button::Left, state.last_click);
        state.last_click = Some(click);
        state.focused = true;
        let lines = &self.flow.lines;
        let pos = location.pos;
        let kind = click.kind();
        let shift = state.modifiers.shift();
        let (selection, anchor) = match kind {
            ClickKind::Double => match lines.get(pos.line) {
                Some(line) => {
                    let word = word_at(&line.text, pos.byte);
                    let sel = Selection {
                        anchor: Pos {
                            line: pos.line,
                            byte: word.start,
                        },
                        focus: Pos {
                            line: pos.line,
                            byte: word.end,
                        },
                    };
                    (Some(sel), sel.anchor)
                }
                None => (None, pos),
            },
            ClickKind::Triple => match select_block(lines, pos.line) {
                Some(sel) => (Some(sel), sel.anchor),
                None => (None, pos),
            },
            ClickKind::Single => match state.selection {
                Some(sel) if shift => (
                    Some(Selection {
                        anchor: sel.anchor,
                        focus: pos,
                    }),
                    sel.anchor,
                ),
                _ => (
                    Some(Selection {
                        anchor: pos,
                        focus: pos,
                    }),
                    pos,
                ),
            },
        };
        state.press = Some(Press {
            origin: point,
            anchor,
            target: if shift { None } else { location.target },
            dragging: false,
            single: matches!(kind, ClickKind::Single),
        });
        // A press on the text, or one that leaves a selection, is the widget's. A press on the
        // blank space around the text is not captured, so the others see it.
        if location.over_text || selection.is_some_and(|sel| !sel.is_empty()) {
            shell.capture_event();
        }
        self.set_selection(state, shell, selection);
    }

    /// A press outside the widget: the selection and the focus go.
    fn dismiss(&self, state: &mut State, shell: &mut Shell<'_, M>) {
        state.focused = false;
        state.press = None;
        if state.selection.is_some() {
            self.set_selection(state, shell, None);
        }
    }

    /// Sets the selection, and asks for a layout when it changed: the cut of the rows follows it.
    fn set_selection(
        &self,
        state: &mut State,
        shell: &mut Shell<'_, M>,
        selection: Option<Selection>,
    ) {
        if state.selection != selection {
            state.selection = selection;
            shell.invalidate_layout();
        }
        shell.request_redraw();
    }
}

mod helpers;
use helpers::*;

#[cfg(test)]
mod tests;
