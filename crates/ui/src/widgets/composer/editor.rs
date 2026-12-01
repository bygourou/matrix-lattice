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

mod input;
mod marks;
mod styles;
mod widget_impl;

pub use input::KeyPress;
use input::*;
pub use marks::MarkClick;
use marks::*;
use styles::*;
use widget_impl::*;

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

#[cfg(test)]
mod tests;
