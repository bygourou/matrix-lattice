use super::*;

use iced::advanced::text::Paragraph as _;

use crate::widgets::ellipsis;
use crate::widgets::rich_text::emoji;

/// The state of a [`TextEditor`].
pub(super) struct State {
    pub(super) focus: Option<Focus>,
    pub(super) preedit: Option<input_method::Preedit>,
    pub(super) last_click: Option<mouse::Click>,
    pub(super) drag_click: Option<mouse::click::Kind>,
    pub(super) partial_scroll: f32,
    /// The mark pressed, until the button is released or the pointer drags.
    pub(super) pressed_mark: Option<PressedMark>,
    /// The placeholder last cut for its bounds, so an empty editor shapes it once per width.
    placeholder: RefCell<Option<ShownPlaceholder>>,
}

/// A placeholder cut to the editor's text bounds.
struct ShownPlaceholder {
    source: String,
    width: f32,
    size: Pixels,
    font: Font,
    line_height: LineHeight,
    text: String,
}

/// Measures `line` as one line in `font` at `size`.
fn measure_line(line: &str, font: Font, size: Pixels, line_height: LineHeight) -> f32 {
    <iced::Renderer as text::Renderer>::Paragraph::with_text(Text {
        content: line,
        bounds: Size::new(f32::INFINITY, f32::INFINITY),
        size,
        line_height,
        font,
        align_x: text::Alignment::Default,
        align_y: iced::alignment::Vertical::Top,
        shaping: text::Shaping::Advanced,
        wrapping: Wrapping::None,
    })
    .min_bounds()
    .width
}

/// The placeholder of an empty editor, cut with an ellipsis to `width` so that it never wraps
/// under the one-line field and is not clipped mid-word.
fn shown_placeholder(
    state: &State,
    source: &str,
    width: f32,
    size: Pixels,
    font: Font,
    line_height: LineHeight,
) -> String {
    let mut cache = state.placeholder.borrow_mut();
    if let Some(cached) = cache.as_ref()
        && cached.source == source
        && cached.width == width
        && cached.size == size
        && cached.font == font
        && cached.line_height == line_height
    {
        return cached.text.clone();
    }
    let single = ellipsis::one_line(source);
    let text = ellipsis::truncate(&single, width, |line| {
        measure_line(line, font, size, line_height)
    });
    if text.is_empty() {
        // Nothing fits: keep the cache empty so a wider editor recalculates.
        *cache = None;
        return text;
    }
    *cache = Some(ShownPlaceholder {
        source: source.to_owned(),
        width,
        size,
        font,
        line_height,
        text: text.clone(),
    });
    text
}

#[derive(Debug, Clone)]
pub(super) struct PressedMark {
    pub(super) source: &'static str,
    pub(super) id: u64,
    pub(super) anchor: Rectangle,
}

#[derive(Debug, Clone)]
pub(super) struct Focus {
    pub(super) updated_at: Instant,
    pub(super) now: Instant,
    pub(super) is_window_focused: bool,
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
            placeholder: RefCell::new(None),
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
            self.font.unwrap_or_else(crate::theme::fonts::text_font),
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

        let font = self.font.unwrap_or_else(crate::theme::fonts::text_font);

        // Emoji are highlighted without style ranges too (they take the emoji font), so the text is
        // scanned for them. Without either, nothing is highlighted, unless the formats of an earlier
        // draw are still on the lines: then the draws reset them. The editor only highlights the
        // lines up to the last visible one, so the reset is kept up until a draw has reached the
        // last line.
        let lines = internal.editor.line_count();
        let emoji = (0..lines).any(|index| {
            internal
                .editor
                .line(index)
                .is_some_and(|line| !emoji::ranges(&line.text).is_empty())
        });
        if !self.styles.is_empty() || emoji || internal.styled {
            let mut highlighter = StyleHighlighter::new(&self.styles);
            let colors = self.style_colors;
            internal
                .editor
                .highlight(font, &mut highlighter, |emphasis: &Emphasis| {
                    emphasis.format(font, &colors)
                });
            internal.styled = stays_styled(
                self.styles.is_empty() && !emoji,
                highlighter.current_line(),
                lines,
            );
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
            if let Some(placeholder) = self.placeholder.as_deref() {
                let size = self
                    .text_size
                    .unwrap_or_else(|| core_text::Renderer::default_size(renderer));
                let shown = shown_placeholder(
                    state,
                    placeholder,
                    text_bounds.width,
                    size,
                    font,
                    self.line_height,
                );
                if !shown.is_empty() {
                    renderer.fill_text(
                        Text {
                            content: shown,
                            bounds: text_bounds.size(),
                            size,
                            line_height: self.line_height,
                            font,
                            align_x: text::Alignment::Default,
                            align_y: iced::alignment::Vertical::Top,
                            shaping: text::Shaping::Advanced,
                            wrapping: Wrapping::None,
                        },
                        text_bounds.position(),
                        style.placeholder,
                        text_bounds,
                    );
                }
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
        renderer: &iced::Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();
        if self.content.0.borrow().editor.is_empty()
            && let Some(placeholder) = self.placeholder.as_deref()
        {
            let size = self
                .text_size
                .unwrap_or_else(|| core_text::Renderer::default_size(renderer));
            let font = self.font.unwrap_or_else(crate::theme::fonts::text_font);
            let area = bounds.shrink(self.padding);
            let shown =
                shown_placeholder(state, placeholder, area.width, size, font, self.line_height);
            if !shown.is_empty() {
                let width = measure_line(&shown, font, size, self.line_height).min(area.width);
                let shown_bounds = Rectangle::new(area.position(), Size::new(width, area.height));
                operation.text(None, shown_bounds, placeholder);
            }
        }

        operation.focusable(self.id.as_ref(), bounds, state);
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
