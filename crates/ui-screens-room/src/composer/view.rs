use super::*;
use crate::widgets::text_field::text_field;

/// The label of a Markdown link: the characters Markdown reads as markup (`\`, brackets, emphasis,
/// code and strikethrough marks) are escaped, so that the link text is the label.
/// Whether the send button is enabled: not while recording, and when there is something to send,
/// which is text that is not only spaces and line breaks, or an attachment.
pub(super) fn send_enabled(editor: &editor::State, recording: bool) -> bool {
    !recording && (!editor.is_blank() || !editor.attachments().is_empty())
}

pub(super) fn markdown_label(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    for c in label.chars() {
        if matches!(c, '\\' | '[' | ']' | '*' | '_' | '`' | '~') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// `text` with the characters HTML would read as markup escaped.
pub(super) fn html_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Plain `text` as HTML: escaped, with each newline as `<br>`.
pub(super) fn html_text(text: &str) -> String {
    html_escape(text).replace('\n', "<br>")
}

/// The format bar (F14b): one labelled icon button per format, above the editor. Disabled
/// buttons when the composer takes no input.
pub(super) fn format_bar<'a>(enabled: bool) -> Element<'a, composer::Message> {
    let tokens = theme::active();
    let formats = [
        (
            Icon::Bold,
            FormatAction::Bold,
            t!("w11-composer-format-bold"),
        ),
        (
            Icon::Italics,
            FormatAction::Italics,
            t!("w11-composer-format-italics"),
        ),
        (
            Icon::Strikethrough,
            FormatAction::Strikethrough,
            t!("w11-composer-format-strikethrough"),
        ),
        (
            Icon::InlineCode,
            FormatAction::Code,
            t!("w11-composer-format-inline-code"),
        ),
        (
            Icon::Quote,
            FormatAction::Quote,
            t!("w11-composer-format-quote"),
        ),
        (
            Icon::Link,
            FormatAction::Link,
            t!("w11-composer-format-insert-link"),
        ),
    ];
    let buttons = formats.into_iter().map(|(icon, action, label)| {
        icon::icon_button_labelled(
            icon,
            ICON_SIZE,
            enabled.then_some(Message::Format(action)),
            &label,
        )
    });
    Row::with_children(buttons)
        .spacing(tokens.space.x1)
        .align_y(Alignment::Center)
        .into()
}

/// What a rich text toolbar button shows: an icon of the set, or a short text where the set has no
/// icon for the action.
#[derive(Debug, Clone)]
pub(super) enum RichGlyph {
    Icon(Icon),
    Text(&'static str),
}

/// A button of the rich text toolbar, 28 px square like the round icon buttons. `active` draws it
/// as on: the selection is in its format, or rich mode is on. `press` is `None` when it is
/// disabled.
pub(super) fn rich_button<'a>(
    glyph: RichGlyph,
    active: bool,
    press: Option<composer::Message>,
    label: &str,
) -> Element<'a, composer::Message> {
    let tokens = theme::active();
    let colours = &tokens.colors;
    let enabled = press.is_some();
    let colour = if enabled {
        colours.icon_primary
    } else {
        colours.icon_disabled
    };
    let content: Element<'a, composer::Message> = match glyph {
        RichGlyph::Icon(icon) => icon::icon(icon, ICON_SIZE, colour),
        RichGlyph::Text(glyph_text) => text(glyph_text)
            .size(tokens.font.size_body_sm)
            .color(colour)
            .into(),
    };
    let hovered = colours.bg_action_tertiary_hovered;
    let selected = colours.bg_action_tertiary_selected;
    let radius = tokens.radius.full;
    let side = IconButtonSize::Small.side();
    let trigger = iced_button(container(content).center(Length::Fill))
        .width(side)
        .height(side)
        .padding(0)
        .on_press_maybe(press)
        .style(move |_: &iced::Theme, status| {
            let background = match status {
                iced_button::Status::Hovered if enabled => Some(Background::Color(hovered)),
                _ if active => Some(Background::Color(selected)),
                _ => None,
            };
            iced_button::Style {
                background,
                text_color: colour,
                border: Border {
                    radius: radius.into(),
                    ..Border::default()
                },
                ..iced_button::Style::default()
            }
        });
    tooltip::tooltip(
        accessible::labelled(trigger, label),
        label,
        Position::Bottom,
    )
}

/// The rich text format bar (F66b): one button per action of the rich model, above the editor.
/// A button is active when the selection is in its format, disabled when the action cannot apply.
pub(super) fn rich_format_bar<'a>(
    states: ActionStates,
    enabled: bool,
) -> Element<'a, composer::Message> {
    let tokens = theme::active();
    let press = |state: ActionState, action: RichAction| {
        (enabled && state != ActionState::Disabled).then(|| Message::RichFormat(action))
    };
    let actions = [
        (
            RichGlyph::Icon(Icon::Bold),
            states.bold,
            RichAction::Bold,
            t!("w11-composer-format-bold"),
        ),
        (
            RichGlyph::Icon(Icon::Italics),
            states.italic,
            RichAction::Italic,
            t!("w11-composer-format-italics"),
        ),
        (
            RichGlyph::Icon(Icon::Strikethrough),
            states.strike_through,
            RichAction::Strike,
            t!("w11-composer-format-strikethrough"),
        ),
        (
            RichGlyph::Text("U"),
            states.underline,
            RichAction::Underline,
            t!("w11-composer-format-underline"),
        ),
        (
            RichGlyph::Icon(Icon::InlineCode),
            states.inline_code,
            RichAction::InlineCode,
            t!("w11-composer-format-inline-code"),
        ),
        (
            RichGlyph::Icon(Icon::Quote),
            states.quote,
            RichAction::Quote,
            t!("w11-composer-format-quote"),
        ),
        (
            RichGlyph::Text("{ }"),
            states.code_block,
            RichAction::CodeBlock,
            t!("w11-composer-format-code-block"),
        ),
        (
            RichGlyph::Text("1."),
            states.ordered_list,
            RichAction::OrderedList,
            t!("w11-composer-format-ordered-list"),
        ),
        (
            RichGlyph::Text("•"),
            states.unordered_list,
            RichAction::UnorderedList,
            t!("w11-composer-format-unordered-list"),
        ),
        (
            RichGlyph::Text("→"),
            states.indent,
            RichAction::Indent,
            t!("w11-composer-format-indent"),
        ),
        (
            RichGlyph::Text("←"),
            states.unindent,
            RichAction::Unindent,
            t!("w11-composer-format-unindent"),
        ),
    ];
    let buttons = actions.into_iter().map(|(glyph, state, action, label)| {
        rich_button(
            glyph,
            state == ActionState::Reversed,
            press(state, action),
            &label,
        )
    });
    // The link button opens the link dialog (see `link_form_view`), so it is not a `RichAction`.
    let link_press = (enabled && states.link != ActionState::Disabled).then(|| Message::LinkOpen);
    let link = rich_button(
        RichGlyph::Icon(Icon::Link),
        states.link == ActionState::Reversed,
        link_press,
        &t!("w16-rt-link-button"),
    );
    Row::with_children(buttons.chain(std::iter::once(link)))
        .spacing(tokens.space.x1)
        .align_y(Alignment::Center)
        .into()
}

/// The link dialog of rich mode (Element's link modal), above the editor: the text field when the
/// selection is empty, the URL field, then Remove (when the selection is in a link), Cancel and
/// Save. Enter in a field saves; Save is disabled until the dialog is complete.
pub(super) fn link_form_view<'a>(
    form: &LinkForm,
    text_id: Id,
    url_id: Id,
) -> Element<'a, composer::Message> {
    let tokens = theme::active();
    let msg = |message: Message| message;
    let title = if form.editing {
        t!("w16-rt-link-title-edit")
    } else {
        t!("w16-rt-link-title-create")
    };
    let mut column = Column::new().spacing(tokens.space.x2).push(text(title));
    if form.show_text {
        let field = text_field(
            Some(&t!("w16-rt-link-text")),
            &form.text,
            "",
            move |value| msg(Message::LinkText(value)),
        )
        .id(text_id)
        .on_submit(msg(Message::LinkSave));
        column = column.push(field);
    }
    let url = text_field(
        Some(&t!("w16-rt-link-url")),
        &form.url,
        "https://",
        move |value| msg(Message::LinkUrl(value)),
    )
    .id(url_id)
    .on_submit(msg(Message::LinkSave));
    let mut buttons = Row::new().spacing(tokens.space.x2);
    if form.editing {
        buttons = buttons.push(button::destructive_secondary(
            &t!("w16-rt-link-remove"),
            Some(msg(Message::LinkRemove)),
        ));
    }
    buttons = buttons
        .push(button::secondary(
            &t!("w16-rt-link-cancel"),
            Some(msg(Message::LinkCancel)),
        ))
        .push(button::primary(
            &t!("w16-rt-link-save"),
            form.can_save().then(|| msg(Message::LinkSave)),
        ));
    column.push(url).push(buttons).into()
}

/// The rows of the spelling popover: one button per replacement, or a line saying there is none.
pub(super) fn spelling_items(popup: &SpellingPopup) -> Vec<menu::Item<Message>> {
    if popup.suggestions.is_empty() {
        return vec![menu::Item::Header(t!("w11-spell-no-suggestions"))];
    }
    popup
        .suggestions
        .iter()
        .enumerate()
        .map(|(index, suggestion)| menu::Item::Action {
            label: suggestion.clone(),
            icon: None,
            on_select: Some(Message::SpellingPick(index)),
            destructive: false,
        })
        .collect()
}

/// The composer box: one rounded frame, with the field and its buttons inside it, inset from the
/// edges of the pane by the space margin. The frame has no fill of its own: the pane behind it
/// already has one, and a second fill would double a translucent one (glass themes).
pub(super) fn composer_box<'a>(
    contents: Element<'a, composer::Message>,
    inset: f32,
) -> Element<'a, composer::Message> {
    let tokens = theme::active();
    let edge = tokens.colors.border_interactive_secondary;
    let radius = tokens.radius.lg;
    let framed = container(contents)
        .width(Length::Fill)
        .padding(Padding {
            top: 0.0,
            right: tokens.space.x1,
            bottom: 0.0,
            left: 0.0,
        })
        .style(move |_| container::Style {
            background: None,
            border: Border {
                color: edge,
                width: BOX_BORDER,
                radius: radius.into(),
            },
            ..container::Style::default()
        });
    container(framed)
        .width(Length::Fill)
        .padding(Padding {
            top: 0.0,
            right: inset,
            bottom: tokens.space.x2,
            left: inset,
        })
        .into()
}

/// The first line of `body`, cut to [`EXCERPT_CHARS`] characters with an ellipsis.
pub(super) fn excerpt(body: &str) -> String {
    let line = body.trim().lines().next().unwrap_or("");
    if line.chars().count() <= EXCERPT_CHARS {
        line.to_owned()
    } else {
        let cut: String = line.chars().take(EXCERPT_CHARS).collect();
        format!("{cut}…")
    }
}

/// Width below which the composer folds its secondary toolbar actions into the overflow menu, in
/// logical pixels (the width the box gives its contents). Above it the full toolbar leaves the
/// editor a comfortable share; below it the editor keeps about half of the bar or more.
const NARROW_WIDTH: f32 = 600.0;

impl State {
    /// Renders the composer area, with the W0.7 composer buttons of the room. Empty while no
    /// room is open.
    pub fn view<'a>(
        &'a self,
        ext: &'a Extensions,
        ctx: &ExtCtx<'a>,
    ) -> Element<'a, composer::Message> {
        let Some(room) = self.room.as_ref() else {
            return Column::new().into();
        };
        let tokens = theme::active();
        let spacing = tokens.space.x2;

        // While recording, the field and what writes to it (the attach menu, the emoji picker,
        // the format bar and the text send) are not offered.
        let recording = self.recording.as_ref();
        let can_send = send_enabled(&self.editor, recording.is_some());

        // The toolbar depends on the width the box gets: narrow, its secondary actions fold into
        // the overflow menu so the editor keeps a usable width. Build the contents in `responsive`.
        // The closure keeps a copy of the context, not the local `ExtCtx` borrow.
        let ctx = *ctx;
        let contents: Element<'_, composer::Message> =
            iced::widget::responsive(move |size| self.box_contents(ext, &ctx, room, size.width))
                .width(Length::Fill)
                .height(Length::Shrink)
                .into();
        // The same horizontal inset as the timeline and the thread header, so the composer box
        // lines up with the message rows around it.
        let inset = tokens.space.x4;
        let bar = Column::new()
            .push(editor::rule())
            .push(composer_box(contents, inset));

        let mut stack = Column::new().spacing(spacing);
        if let Some(banner) = banner::view(&self.mode, can_send) {
            stack = stack.push(banner);
        }
        if self.scheduled > 0 && recording.is_none() {
            stack = stack.push(banner::scheduled_view(self.scheduled));
        }
        if let Some(error) = self.command_error_view() {
            stack = stack.push(error);
        }
        if matches!(self.mode, Mode::Edit { .. }) && self.split_exceeds {
            let hint: Element<'_, composer::Message> = container(
                text(t!("w11-split-edit-hint"))
                    .size(tokens.font.size_root)
                    .color(tokens.colors.text_secondary),
            )
            .width(Length::Fill)
            .padding(tokens.space.x2)
            .into();
            stack = stack.push(hint);
        }
        if self.autocomplete.is_open() && recording.is_none() {
            let popup = autocomplete::view(&self.autocomplete, Arc::clone(&tokens))
                .map(Message::Autocomplete);
            stack = stack.push(popup);
        }
        if self.format_bar_shown() {
            // In rich mode the rich bar replaces the Markdown one (`rich_states` is `Some` only then).
            let enabled = self.editor.is_enabled();
            stack = match self.editor.rich_states() {
                Some(states) => stack.push(rich_format_bar(states, enabled)),
                None => stack.push(format_bar(enabled)),
            };
        }
        if let Some(form) = &self.link_form {
            stack = stack.push(link_form_view(
                form,
                self.link_text_field.clone(),
                self.link_url_field.clone(),
            ));
        }
        // The stack is inset like the composer box, so the banner text starts where the typed text
        // does; the rule above the box spans the pane.
        let stack = container(stack).width(Length::Fill).padding(Padding {
            top: 0.0,
            right: inset,
            bottom: 0.0,
            left: inset,
        });
        Column::new().push(stack).push(bar).into()
    }

    /// The contents of the box at `width`: the editor (or the recording bar) and, unless
    /// recording, the toolbar. Narrow, the toolbar keeps Emoji, the overflow menu and Send; wide,
    /// it keeps every button in Element's order: format, Aa, emoji, attach, composer buttons,
    /// schedule, send.
    fn box_contents<'a>(
        &'a self,
        ext: &'a Extensions,
        ctx: &ExtCtx<'a>,
        room: &'a RoomId,
        width: f32,
    ) -> Element<'a, composer::Message> {
        let tokens = theme::active();
        let recording = self.recording.as_ref();
        let input: Element<'_, composer::Message> = match recording {
            Some(recording) => self.recording_bar(recording),
            None => {
                let input: Element<'_, Message> =
                    container(editor::view(&self.editor, Arc::clone(&tokens)).map(Message::Editor))
                        .width(Length::Fill)
                        .into();
                self.external_popover(self.spelling_popover(input))
            }
        };
        if recording.is_some() {
            return input;
        }
        let can_send = send_enabled(&self.editor, false);
        let emoji = editor::toolbar_button(
            Icon::Emoji,
            Some(Message::TogglePicker),
            &t!("w6-composer-emoji"),
            Position::Top,
        );
        let emoji = self.emoji_popover(emoji, true);
        let split_parts = (self.split_preview > 1).then_some(self.split_preview as u32);
        let send = editor::send_button(
            can_send.then_some(Message::Send),
            &t!("w6-panel-send-message"),
            Position::Top,
            split_parts,
        );
        let narrow = width < NARROW_WIDTH;
        let tools: Element<'_, composer::Message> = if narrow {
            let more = self.more_button(ext, ctx, room);
            Row::new()
                .spacing(tokens.space.x1_5)
                .align_y(Alignment::Center)
                .push(emoji)
                .push(more)
                .push(send)
                .into()
        } else {
            let formatting_label = if self.show_formatting {
                t!("w11-composer-mode-plain")
            } else {
                t!("w11-composer-mode-rich-text")
            };
            let formatting = editor::toolbar_button(
                Icon::TextFormatting,
                self.editor
                    .is_enabled()
                    .then_some(Message::ToggleFormatting),
                &formatting_label,
                Position::Bottom,
            );
            let rich_toggle = rich_button(
                RichGlyph::Text("Aa"),
                self.editor.is_rich(),
                self.editor.is_enabled().then_some(Message::ToggleRich),
                &t!("w11-composer-rich-mode-toggle"),
            );
            let mut tools = Row::new()
                .spacing(tokens.space.x1_5)
                .align_y(Alignment::Center)
                .push(formatting)
                .push(rich_toggle)
                .push(emoji);
            if self.can_attach() {
                tools = tools.push(self.attach_button());
            }
            if !ext.composer_buttons.is_empty() {
                let target = ComposerTarget {
                    room: room.clone(),
                    thread: self.thread.clone(),
                    text: self.editor.text(),
                };
                for button in ext.composer_buttons.views(ctx, &target) {
                    tools = tools.push(button.map(composer::Message::Ext));
                }
            }
            if self.thread.is_none() {
                let can_schedule = self.schedulable();
                tools = tools.push(self.schedule_button(can_schedule));
            }
            tools = tools.push(send);
            tools.into()
        };
        let row: Element<'_, composer::Message> = Row::new()
            .align_y(Alignment::Center)
            .push(container(input).width(Length::Fill))
            .push(tools)
            .into();
        // The GIF button sits in the overflow menu when narrow, so its view (which carries the
        // picker popover) is not in the bar: show the picker over the bar itself while open.
        let gif_picker = ctx
            .get::<extras::State>()
            .filter(|extras| extras.gif_picker_open_for(room, self.thread.as_ref()));
        if let (true, Some(extras)) = (narrow, gif_picker) {
            let picker: Element<'_, composer::Message> =
                extras::gif_picker::view(extras).map(composer::Message::Extras);
            menu::popover_end(
                row,
                picker,
                true,
                composer::Message::Extras(extras::Message::CloseGifPicker),
            )
        } else {
            row
        }
    }

    /// The overflow button of a narrow composer: a round + button that opens the menu of the
    /// secondary actions the bar folded away.
    fn more_button<'a>(
        &'a self,
        ext: &'a Extensions,
        ctx: &ExtCtx<'a>,
        room: &'a RoomId,
    ) -> Element<'a, composer::Message> {
        let label = t!("w6-composer-more-options");
        let enabled = self.editor.is_enabled();
        let trigger = icon::round_icon_button(
            Icon::Plus,
            IconButtonSize::Small,
            enabled.then_some(Message::MoreMenu(true)),
        );
        let menu = menu::menu_button(
            trigger,
            menu::Menu::new(self.more_items(ext, ctx, room)),
            self.more_open,
            enabled,
            Message::MoreMenu,
        );
        tooltip::tooltip(accessible::labelled(menu, &label), &label, Position::Top)
    }

    /// The entries of the overflow menu: the secondary actions of the toolbar, in the order the
    /// wide bar shows them (formatting, rich text, attachment actions, composer buttons,
    /// schedule).
    fn more_items(
        &self,
        ext: &Extensions,
        ctx: &ExtCtx<'_>,
        room: &RoomId,
    ) -> Vec<menu::Item<composer::Message>> {
        let enabled = self.editor.is_enabled();
        let msg = |message: Message| message;
        let action = |label: String, icon: Option<Icon>, on_select: Option<composer::Message>| {
            menu::Item::Action {
                label,
                icon,
                on_select,
                destructive: false,
            }
        };
        let formatting_label = if self.show_formatting {
            t!("w11-composer-mode-plain")
        } else {
            t!("w11-composer-mode-rich-text")
        };
        let mut items = vec![
            action(
                formatting_label.to_string(),
                Some(Icon::TextFormatting),
                enabled.then(|| msg(Message::ToggleFormatting)),
            ),
            action(
                t!("w11-composer-rich-mode-toggle").to_string(),
                None,
                enabled.then(|| msg(Message::ToggleRich)),
            ),
        ];
        if self.can_attach() {
            items.push(menu::Item::Header(t!("w6-composer-attach").to_string()));
            items.push(action(
                t!("w6-composer-attach-file").to_string(),
                Some(Icon::Document),
                self.thread.is_none().then(|| msg(Message::PickFiles)),
            ));
            items.push(action(
                t!("w6-composer-attach-poll").to_string(),
                None,
                Some(msg(Message::CreatePoll)),
            ));
            items.push(action(
                t!("w6-composer-attach-location").to_string(),
                None,
                Some(msg(Message::ShareLocation)),
            ));
            items.push(action(
                t!("w6-composer-attach-voice").to_string(),
                None,
                self.thread.is_none().then(|| msg(Message::RecordVoice)),
            ));
        }
        let target = ComposerTarget {
            room: room.clone(),
            thread: self.thread.clone(),
            text: self.editor.text(),
        };
        items.extend(
            ext.composer_buttons
                .menu_items(ctx, &target)
                .into_iter()
                .map(|item| item.map(composer::Message::Ext)),
        );
        if self.thread.is_none() {
            let can_schedule = self.schedulable();
            items.push(action(
                t!("w16-scheduled-menu-item").to_string(),
                Some(Icon::Time),
                can_schedule.then(|| msg(Message::ScheduleMessage)),
            ));
        }
        items
    }

    /// The recording bar, in place of the text field while a voice message is recorded (Element's
    /// recording tile): a red dot with the accessible name "Recording", the elapsed time, a level
    /// meter, then Cancel and Send. Once the microphone is off, "Recording stopped" takes the place
    /// of the dot and the meter.
    pub(super) fn recording_bar(
        &self,
        recording: &RecordingView,
    ) -> Element<'_, composer::Message> {
        let tokens = theme::active();
        let colors = &tokens.colors;
        let space = tokens.space.x2;
        let dot_colour = colors.icon_critical_primary;
        let dot = accessible::labelled(
            container(Space::new())
                .width(Length::Fixed(RECORDING_DOT))
                .height(Length::Fixed(RECORDING_DOT))
                .style(move |_| container::Style {
                    background: Some(Background::Color(dot_colour)),
                    border: Border {
                        radius: (RECORDING_DOT / 2.0).into(),
                        ..Border::default()
                    },
                    ..container::Style::default()
                }),
            &t!("w10-voice-recording"),
        );
        let time = text(clock(recording.duration_ms))
            .size(tokens.font.size_body_sm)
            .color(colors.text_secondary);

        // The level is clamped: a meter outside 0 to 1 (or not a number) would draw past its track.
        let level = if recording.level.is_finite() {
            recording.level.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let fill_colour = colors.bg_accent_rest;
        let track_colour = colors.bg_subtle_secondary;
        let fill = container(Space::new())
            .width(Length::Fixed(METER_WIDTH * level))
            .height(Length::Fixed(METER_HEIGHT))
            .style(move |_| container::Style {
                background: Some(Background::Color(fill_colour)),
                border: Border {
                    radius: (METER_HEIGHT / 2.0).into(),
                    ..Border::default()
                },
                ..container::Style::default()
            });
        let meter = container(fill)
            .width(Length::Fixed(METER_WIDTH))
            .height(Length::Fixed(METER_HEIGHT))
            .style(move |_| container::Style {
                background: Some(Background::Color(track_colour)),
                border: Border {
                    radius: (METER_HEIGHT / 2.0).into(),
                    ..Border::default()
                },
                ..container::Style::default()
            });

        let cancel = button::tertiary(&t!("w10-voice-cancel"), Some(Message::CancelRecording));
        let send = button::primary(&t!("w10-voice-send"), Some(Message::SendRecording));
        let row = Row::new().spacing(space).align_y(Alignment::Center);
        let row = if recording.stopped {
            let stopped = text(t!("w11-voice-recording-stopped"))
                .size(tokens.font.size_body_sm)
                .color(colors.text_secondary);
            row.push(stopped).push(time)
        } else {
            row.push(dot).push(time).push(meter)
        };
        let row = row
            .push(Space::new().width(Length::Fill))
            .push(cancel)
            .push(send);
        container(row)
            .width(Length::Fill)
            .padding(Padding {
                top: tokens.space.x1,
                right: tokens.space.x1,
                bottom: tokens.space.x1,
                left: tokens.space.x3,
            })
            .into()
    }

    /// The line that says why the last send was refused, above the editor. An unknown command
    /// has a button that sends the text as a message. `None` when nothing was refused.
    pub(super) fn command_error_view(&self) -> Option<Element<'_, composer::Message>> {
        let error = self.command_error.as_ref()?;
        let tokens = theme::active();
        let colors = &tokens.colors;
        let mut line = Row::new()
            .spacing(tokens.space.x2)
            .align_y(Alignment::Center);
        let message = match error {
            CommandError::Unknown(name) => {
                line = line.push(button::tertiary(
                    &t!("w11-composer-send-as-message"),
                    Some(Message::SendAsMessage),
                ));
                t!("w11-composer-unknown-command", command = name.as_str())
            }
            CommandError::Invalid(usage) => {
                t!("w11-composer-invalid-command", usage = usage.as_str())
            }
            CommandError::RulesLeftNothing => t!("w10-composer-rules-left-nothing"),
            CommandError::EditWithAttachments => t!("w11-composer-edit-attachments"),
            CommandError::SplitInProgress => t!("w11-split-in-progress"),
        };
        line = line.push(
            text(message)
                .size(tokens.font.size_root)
                .color(colors.text_secondary),
        );
        Some(
            container(line)
                .width(Length::Fill)
                .padding(tokens.space.x2)
                .into(),
        )
    }

    /// The attach button: a round icon button that opens the attach menu above it. It has the
    /// accessible name and tooltip "Attach".
    pub(super) fn attach_button(&self) -> Element<'_, Message> {
        let label = t!("w6-composer-attach");
        // The trigger's press is replaced by the menu's toggle; `Some` only sets its colour.
        let trigger = icon::round_icon_button(
            Icon::Attachment,
            IconButtonSize::Small,
            Some(Message::ToggleAttachMenu),
        );
        let menu = menu::menu_button(
            trigger,
            menu::Menu::new(self.attach_items()),
            self.attach_open,
            true,
            Message::AttachMenu,
        );
        tooltip::tooltip(accessible::labelled(menu, &label), &label, Position::Top)
    }

    /// The entries of the attach menu: "File", "Poll", "Location" and "Voice". "File" and "Voice"
    /// are offered in the main timeline only; the GIF picker attaches its GIF to the thread
    /// composer directly. A pick closes the menu (the message does).
    pub(super) fn attach_items(&self) -> Vec<menu::Item<Message>> {
        let action = |label: String, on_select: Option<Message>| menu::Item::Action {
            label,
            icon: None,
            on_select,
            destructive: false,
        };
        vec![
            action(
                t!("w6-composer-attach-file").to_string(),
                self.thread.is_none().then_some(Message::PickFiles),
            ),
            action(
                t!("w6-composer-attach-poll").to_string(),
                Some(Message::CreatePoll),
            ),
            action(
                t!("w6-composer-attach-location").to_string(),
                Some(Message::ShareLocation),
            ),
            action(
                t!("w6-composer-attach-voice").to_string(),
                self.thread.is_none().then_some(Message::RecordVoice),
            ),
        ]
    }

    /// The schedule button beside Send: a round icon button that opens the schedule menu above it,
    /// whose one entry is "Schedule message" (off while there is nothing to schedule).
    pub(super) fn schedule_button(&self, can_schedule: bool) -> Element<'_, Message> {
        let label = t!("w16-scheduled-menu-button");
        let trigger = icon::round_icon_button(
            Icon::Time,
            IconButtonSize::Small,
            Some(Message::ToggleScheduleMenu),
        );
        let entry = menu::Item::Action {
            label: t!("w16-scheduled-menu-item").to_string(),
            icon: None,
            on_select: can_schedule.then_some(Message::ScheduleMessage),
            destructive: false,
        };
        let menu = menu::menu_button(
            trigger,
            menu::Menu::new(vec![entry]),
            self.schedule_open,
            true,
            Message::ScheduleMenu,
        );
        tooltip::tooltip(accessible::labelled(menu, &label), &label, Position::Top)
    }

    /// Applies what the widget and the popup did since the last drain: the widget's outputs and
    /// the keys the popup takes, until neither produces anything new (an accepted completion
    /// changes the text, which is then read in turn).
    pub(super) fn drain(&mut self) {
        loop {
            self.answer_autocomplete();
            let outs = self.editor.take_outbox();
            let keys = self.editor.take_autocomplete_keys();
            if outs.is_empty() && keys.is_empty() {
                break;
            }
            for out in outs {
                self.on_out(out);
            }
            for key in keys {
                self.autocomplete.update(autocomplete::Message::Key(key));
            }
        }
    }
}
