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

/// The rows of `flow` that the selection covers, each with its cuts: the bytes where a row's
/// spans are split. Sorted, and empty for a row that is not covered.
fn row_cuts(flow: &Flow, selection: Option<Selection>) -> Vec<Vec<usize>> {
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
fn scroll_code(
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

/// The spans of a row, split at `cuts`, with one piece per span. The spans borrow the text of
/// the row, the pieces say where each span is in the row and what it does.
fn spans_of<'r>(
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
        let mut from = start;
        let inside = cuts
            .iter()
            .copied()
            .filter(|cut| !whole && *cut > start && *cut < end);
        for to in inside.chain(std::iter::once(end)) {
            let fragment = match &label {
                Some(label) => Some(Span::new(label.clone())),
                None => run.text.get(from - start..to - start).map(Span::new),
            };
            if to > from
                && let Some(text) = fragment
            {
                let mut span = text
                    .size(size)
                    .font(attr.font)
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
fn glyph_color(role: &Role, color: Color) -> Color {
    match role {
        Role::Hidden(_) => Color::TRANSPARENT,
        _ => color,
    }
}

/// How a run is drawn and what a click on it does. A line of code is drawn with its syntax
/// colours and no link.
fn attr_of(t: &Tokens, row: &Row, run: &Run) -> Attr {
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
            color: t.colors.text_primary,
            background: code_background,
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
            target: Some(Target::Href(href.clone())),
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
fn toggle_label(expanded: bool) -> String {
    if expanded {
        t!("w6-tile-collapse")
    } else {
        t!("w6-tile-expand")
    }
}

/// The avatar of a pill of the matrix id `id` and the label `name`: its initials, on the
/// decorative colour the id picks, as the member avatars are drawn.
fn badge_of(t: &Tokens, id: &str, name: &str) -> Badge {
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
fn indent(frames: &[Frame], t: &Tokens, item_indent: f32) -> Indent {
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
fn marker_paragraph(t: &Tokens, marker: &str) -> Paragraph {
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
fn number_paragraph(t: &Tokens, number: &str) -> Paragraph {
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
fn gutter_of(t: &Tokens, flow: &Flow) -> f32 {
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
fn clamp_scroll(offset: f32, content: f32, inner: f32) -> f32 {
    offset.clamp(0.0, (content - inner).max(0.0))
}

/// The line height of a text of `size`, as the widget lays it out.
fn line_height(size: f32) -> f32 {
    LineHeight::default().to_absolute(Pixels(size)).0
}

/// A rectangle of the paragraph at `at`, moved to where the paragraph is drawn.
fn shifted(at: Point, region: Rectangle) -> Rectangle {
    Rectangle::new(at + Vector::new(region.x, region.y), region.size())
}

/// The square a custom emoji is drawn in: the side of the span (its width, with the line height
/// of the text as the other side at most), centred in the span.
fn emoji_box(span: Rectangle) -> Rectangle {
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
fn absolute(origin: Point, rect: Rectangle) -> Rectangle {
    Rectangle::new(origin + Vector::new(rect.x, rect.y), rect.size())
}

/// Fills `bounds` with `color`, with corners of `radius`.
fn fill(renderer: &mut Renderer, bounds: Rectangle, color: Color, radius: f32) {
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
fn size_of(t: &Tokens, size: TextSize) -> f32 {
    match size {
        TextSize::Body => t.font.size_body_md,
        TextSize::Big => big_emoji_size(t),
        TextSize::Code => t.font.size_body_sm,
        TextSize::Heading(level) => heading_size(t, level),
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
fn token_color(t: &Tokens, token: super::model::Token) -> Color {
    use super::model::Token;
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
            style: iced::font::Style::Italic,
            ..base
        }
    } else {
        base
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use super::super::flow::{EMOJI_PLACEHOLDER, Look, flatten, flatten_look};
    use super::super::model::{Block, Doc, Inline};

    #[test]
    fn scroll_stays_within_the_overflow() {
        assert_eq!(clamp_scroll(-5.0, 100.0, 40.0), 0.0);
        assert_eq!(clamp_scroll(70.0, 100.0, 40.0), 60.0);
        assert_eq!(clamp_scroll(30.0, 100.0, 40.0), 30.0);
        assert_eq!(clamp_scroll(10.0, 20.0, 40.0), 0.0);
    }

    /// A widget over one paragraph of plain text.
    fn widget(text: &str, key: u64) -> DocWidget<'static, ()> {
        let block = Block::Paragraph(vec![Inline::Text {
            text: text.to_owned(),
            style: Style::default(),
            link: None,
            spoiler: None,
        }]);
        let flow = flatten(&Doc::new(vec![block], 0), &|_| false);
        DocWidget::new(
            flow,
            key,
            Arc::new(Tokens::default()),
            Some(Box::new(|_: Target| ())),
            BTreeMap::new(),
        )
    }

    #[test]
    fn a_wheel_scrolls_only_the_code_block_under_the_pointer() {
        let mut state = State::default();
        state.geometry.boxes.push(CodeBox {
            id: 0,
            rect: Rectangle::new(Point::new(0.0, 0.0), Size::new(100.0, 50.0)),
            content: 300.0,
        });
        let bounds = Rectangle::new(Point::new(0.0, 0.0), Size::new(800.0, 600.0));
        let inside = mouse::Cursor::Available(Point::new(10.0, 10.0));
        let outside = mouse::Cursor::Available(Point::new(300.0, 300.0));
        let sideways = mouse::ScrollDelta::Lines { x: -1.0, y: 0.0 };
        let vertical = mouse::ScrollDelta::Lines { x: 0.0, y: -1.0 };
        // Off the block, and a vertical wheel without Shift, go on to the timeline.
        assert!(!scroll_code(&mut state, 8.0, bounds, outside, sideways));
        assert!(!scroll_code(&mut state, 8.0, bounds, inside, vertical));
        // A Shift wheel scrolls the block, and so does a sideways one.
        state.modifiers = keyboard::Modifiers::SHIFT;
        assert!(scroll_code(&mut state, 8.0, bounds, inside, vertical));
        state.modifiers = keyboard::Modifiers::empty();
        assert!(scroll_code(&mut state, 8.0, bounds, inside, sideways));
        assert_eq!(state.code_scroll.get(&0), Some(&(2.0 * LINE_STEP)));
        // The block shows 84 px of its 300 px of content, so the last offset is 216 and it stops.
        let far = mouse::ScrollDelta::Pixels { x: -1000.0, y: 0.0 };
        assert!(scroll_code(&mut state, 8.0, bounds, inside, far));
        assert!(!scroll_code(&mut state, 8.0, bounds, inside, far));
    }

    #[test]
    fn a_hidden_spoiler_draws_no_glyphs() {
        assert_eq!(
            glyph_color(&Role::Hidden(0), Color::BLACK),
            Color::TRANSPARENT
        );
        assert_eq!(glyph_color(&Role::Text, Color::BLACK), Color::BLACK);
    }

    #[test]
    fn a_new_document_clears_the_selection_and_the_code_scroll() {
        let mut state = State::default();
        let first = widget("alpha", 1);
        first.prepare(&mut state, 300.0);
        state.selection = Some(select_all(&first.flow.lines));
        state.code_scroll.insert(0, 20.0);
        widget("beta", 2).prepare(&mut state, 300.0);
        assert_eq!(state.selection, None);
        assert!(state.code_scroll.is_empty());
    }

    #[test]
    fn a_selection_survives_a_width_change_and_cuts_the_rows_again() {
        let mut state = State::default();
        let doc = widget("alpha beta gamma", 1);
        doc.prepare(&mut state, 300.0);
        let selection = select_all(&doc.flow.lines);
        state.selection = Some(selection);
        doc.prepare(&mut state, 60.0);
        assert_eq!(state.selection, Some(selection));
        let built = state.built.as_ref().expect("built");
        assert_eq!(built.rows[0].cuts, vec![0, 16]);
        assert_eq!(built.width, 60.0);
    }

    #[test]
    fn an_unbounded_width_is_the_natural_width_of_the_rows() {
        let mut state = State::default();
        let doc = widget("a line long enough that a narrow column would wrap it", 1);
        let natural = doc.natural_width(&mut state);
        assert!(natural > 100.0, "natural width {natural}");
        // The text fits in that width without wrapping: one row high.
        doc.prepare(&mut state, natural);
        let one_line = state.geometry.height;
        doc.prepare(&mut state, 60.0);
        assert!(state.geometry.height > one_line);
    }

    /// The pieces of the first row of a paragraph holding a user pill, drawn with `look`.
    fn pill_pieces(look: Look) -> Vec<Piece> {
        let pill = Block::Paragraph(vec![
            Inline::Pill {
                kind: super::super::model::PillKind::User,
                label: "Alice".to_owned(),
                href: "https://matrix.to/#/@alice:example.org".to_owned(),
            },
            Inline::Text {
                text: " hi".to_owned(),
                style: Style::default(),
                link: None,
                spoiler: None,
            },
        ]);
        let flow = flatten_look(
            &Doc::new(vec![pill], 0),
            &|_| false,
            &|_| false,
            &|_| false,
            look,
        );
        spans_of(
            &Tokens::default(),
            &flow.rows[0],
            &[],
            14.0,
            &BTreeMap::new(),
        )
        .1
    }

    #[test]
    fn a_pill_avatar_is_a_badge_over_its_placeholder_when_the_switch_is_on() {
        let pieces = pill_pieces(Look::default());
        let badge = pieces[0].badge.as_ref().expect("the avatar of the pill");
        assert_eq!(pieces[0].range, 0..EMOJI_PLACEHOLDER.len());
        let tokens = Tokens::default();
        let (background, foreground) =
            avatar::decorative_pair(&tokens, avatar::colour_index("@alice:example.org"));
        assert_eq!(badge.background, background);
        assert_eq!(badge.foreground, foreground);
        // The label of the pill follows its avatar, and carries no badge.
        assert!(pieces[1].badge.is_none());
        assert_eq!(
            pieces[1].target,
            Some(Target::Href(
                "https://matrix.to/#/@alice:example.org".to_owned()
            ))
        );
    }

    #[test]
    fn no_pill_has_an_avatar_when_the_switch_is_off() {
        let look = Look {
            pill_avatar: false,
            ..Look::default()
        };
        assert!(pill_pieces(look).iter().all(|piece| piece.badge.is_none()));
    }

    #[test]
    fn a_toggle_is_drawn_with_its_label_and_clicks_its_block() {
        let code = Block::Code {
            language: None,
            text: (1..=6)
                .map(|n| format!("line {n}"))
                .collect::<Vec<_>>()
                .join("\n"),
            highlight: None,
        };
        let look = Look {
            collapse_code: true,
            ..Look::default()
        };
        let flow = flatten_look(
            &Doc::new(vec![code], 0),
            &|_| false,
            &|_| false,
            &|_| false,
            look,
        );
        let toggle_row = flow.rows.last().expect("the toggle row");
        let Some(Role::Toggle { id, expanded }) = toggle_row.runs.first().map(|run| &run.role)
        else {
            panic!("the last row is the toggle");
        };
        assert!(!expanded);
        let (spans, pieces) = spans_of(&Tokens::default(), toggle_row, &[], 14.0, &BTreeMap::new());
        assert_eq!(&*spans[0].text, toggle_label(false));
        assert_eq!(pieces[0].target, Some(Target::CodeToggle(*id)));
        assert_ne!(toggle_label(true), toggle_label(false));
    }
}
