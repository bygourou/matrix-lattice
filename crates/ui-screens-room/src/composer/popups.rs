use super::*;

impl State {
    /// Brings the popup up to date with the composer: applies a chosen completion first (it
    /// changes the text), then reads the trigger under the caret and handles the queries it
    /// raises, and tells the widget which keys the popup takes now.
    pub(super) fn answer_autocomplete(&mut self) {
        // A choice is the only output before `on_text`, so the text read below is the new one
        // and the completed token raises no query.
        for out in self.autocomplete.take_outbox() {
            self.popup_out(out);
        }
        let text = self.editor.text();
        let caret = self.editor.caret_byte();
        self.autocomplete.on_text(&text, caret);
        for out in self.autocomplete.take_outbox() {
            self.popup_out(out);
        }
        self.editor.set_autocomplete(self.autocomplete.routing());
    }

    /// Handles one output of the popup: a query (commands are answered here, users and rooms
    /// asked of the app) or a chosen completion, applied to the composer.
    pub(super) fn popup_out(&mut self, out: autocomplete::Out) {
        match out {
            autocomplete::Out::Query {
                kind: autocomplete::Kind::Command,
                query,
            } => {
                let items = suggest::commands_with(&query, &self.custom_commands);
                self.autocomplete
                    .set_suggestions(autocomplete::Suggestions {
                        kind: autocomplete::Kind::Command,
                        query,
                        items,
                    });
            }
            autocomplete::Out::Query { kind, query } => {
                self.intents.push(Intent::Suggest { kind, query });
            }
            autocomplete::Out::Accepted { trigger, item } => {
                // In rich mode a user becomes a pill of the model: one unit, sent as a link.
                // `@room` becomes the at-room pill, which the send turns into `m.mentions.room`.
                if item.mention.as_deref() == Some(suggest::AT_ROOM) {
                    if self.editor.insert_at_room(trigger.range.clone()) {
                        return;
                    }
                } else if let Some(user) = item.mention.as_deref() {
                    let url = format!("https://matrix.to/#/{user}");
                    if self
                        .editor
                        .insert_mention(trigger.range.clone(), &url, &item.text)
                    {
                        return;
                    }
                }
                let start = trigger.range.start;
                let applied = autocomplete::apply_with(
                    &mut self.editor,
                    &trigger,
                    &item,
                    self.prefs.insert_trailing_colon,
                );
                match (applied, item.mention.as_deref()) {
                    // The plain `@room` text is an at-room mention when sent, not a user pill: it
                    // is only drawn as a chip.
                    (true, Some(suggest::AT_ROOM)) => {
                        self.add_at_room_chip(start..start + item.text.len(), &item.text);
                    }
                    (true, Some(user)) => {
                        self.add_pill(start..start + item.text.len(), user, &item.text);
                    }
                    _ => {}
                }
                if let (true, Some(emoticon)) = (applied, &item.emoticon) {
                    self.record_emoticon(emoticon.clone());
                }
            }
        }
    }

    /// Marks `range` of the text as the pill of `user`, whose label is `label`. Nothing is marked
    /// when the text at `range` is not `label` (the composer changed it), or when the source is
    /// full: the label then stays plain text.
    pub(super) fn add_pill(&mut self, range: Range<usize>, user: &str, label: &str) {
        if self.editor.text().get(range.clone()) != Some(label) {
            return;
        }
        if let Some(id) = self.push_chip(range) {
            self.pills.insert(
                id,
                Pill {
                    user: UserId::from(user),
                    label: label.to_owned(),
                },
            );
        }
    }

    /// Draws `range` of the text, which reads `label`, as an at-room chip: a chip with no user, so
    /// it is not a pill of the map. Nothing is drawn when the text at `range` is not `label`.
    pub(super) fn add_at_room_chip(&mut self, range: Range<usize>, label: &str) {
        if self.editor.text().get(range.clone()) == Some(label) {
            self.push_chip(range);
        }
    }

    /// Adds a chip decoration for `range` under a new id, and returns the id; `None` when the
    /// source is full.
    fn push_chip(&mut self, range: Range<usize>) -> Option<u64> {
        let id = self.next_pill;
        self.next_pill = self.next_pill.wrapping_add(1);
        let mut decorations = self.editor.decorations(PILLS).to_vec();
        decorations.push(Decoration {
            id,
            range,
            severity: Severity::Info,
            stroke: Stroke::Chip,
            tooltip: None,
        });
        self.editor
            .set_decorations(PILLS, decorations)
            .is_ok()
            .then_some(id)
    }

    /// The pills still whole in `text`: the byte range of each one and the pill, in text order.
    /// A pill counts only while its decoration exists and its range still reads its label.
    pub(super) fn live_pills(&self, text: &str) -> Vec<(Range<usize>, Pill)> {
        let mut found: Vec<(Range<usize>, Pill)> = self
            .editor
            .decorations(PILLS)
            .iter()
            .filter_map(|decoration| {
                let pill = self.pills.get(&decoration.id)?;
                (text.get(decoration.range.clone()) == Some(pill.label.as_str()))
                    .then(|| (decoration.range.clone(), pill.clone()))
            })
            .collect();
        found.sort_by_key(|(range, _)| range.start);
        found
    }

    /// Forgets the pills: their decorations and the map.
    pub(super) fn clear_pills(&mut self) {
        self.editor.clear_decorations(PILLS);
        self.pills.clear();
    }

    /// Sets the spell checker of the text (see [`crate::host::Host::spell_check`]), or `None` to
    /// underline nothing, then checks the text again.
    pub fn set_spell_checker(&mut self, checker: Option<Arc<SpellChecker>>) {
        self.spell = checker;
        self.spell_scan = None;
        self.recheck_spelling();
    }

    /// Sets the spell suggester of the misspelled words (see
    /// [`crate::host::Host::spell_suggest`]), or `None` to offer no replacement.
    pub fn set_spell_suggester(&mut self, suggester: Option<Arc<SpellSuggester>>) {
        self.spell_suggest = suggester;
    }

    /// Opens the spelling popover for the misspelled word `id` clicked at `anchor`: its replacements
    /// come from the suggester, asked once here. Nothing opens when no decoration has `id`, or
    /// when its range no longer reads as a word of the text.
    pub(super) fn open_spelling(&mut self, id: u64, anchor: Rectangle) {
        let Some(mark) = self
            .editor
            .decorations(SPELLING)
            .iter()
            .find(|mark| mark.id == id)
        else {
            return;
        };
        let range = mark.range.clone();
        let text = self.editor.text();
        let Some(word) = text.get(range.clone()).map(str::to_owned) else {
            return;
        };
        let suggestions = match &self.spell_suggest {
            Some(suggest) => {
                let mut items = suggest(&word, SPELL_SUGGESTIONS);
                items.truncate(SPELL_SUGGESTIONS);
                items
            }
            None => Vec::new(),
        };
        self.external_popup = None;
        self.spelling_popup = Some(SpellingPopup {
            range,
            word,
            suggestions,
            anchor,
        });
    }

    /// Replaces the misspelled word of the open popover with its suggestion `index`, and keeps the
    /// caret after it. Nothing changes when the text at the range is no longer that word (the
    /// popover only closes). Either way the popover closes.
    pub(super) fn pick_spelling(&mut self, index: usize) {
        let Some(popup) = self.spelling_popup.take() else {
            return;
        };
        let Some(suggestion) = popup.suggestions.get(index) else {
            return;
        };
        if self.editor.text().get(popup.range.clone()) != Some(popup.word.as_str()) {
            return;
        }
        // The change goes through `text_changed`, which checks the spelling and schedules the save.
        let _ = self.editor.replace_range(popup.range.clone(), suggestion);
    }

    /// The editor's box wrapped as the anchor of the spelling popover: the popover opens under the
    /// misspelled word while there is one. The box is always wrapped, so that its state survives
    /// the popover opening and closing. A right click on the box closes the popover.
    pub(super) fn spelling_popover<'a>(
        &'a self,
        input: Element<'a, Message>,
    ) -> Element<'a, Message> {
        let (open_at, items) = match &self.spelling_popup {
            Some(popup) => {
                let anchor = popup.anchor;
                (
                    Some(Point::new(anchor.x, anchor.y + anchor.height)),
                    spelling_items(popup),
                )
            }
            None => (None, Vec::new()),
        };
        let state = ContextMenuState { open_at };
        menu::context_menu(
            input,
            menu::Menu::new(items),
            &state,
            |_| Message::SpellingClose,
            Message::SpellingClose,
        )
    }

    /// The text of the composer.
    pub fn text(&self) -> String {
        self.editor.text()
    }

    /// Turns the Clean URLs mod on or off: the links of the text sent lose their tracking
    /// parameters.
    pub fn set_clean_urls(&mut self, on: bool) {
        self.clean_urls = on;
    }

    /// Gives the compiled text replacement rules of the account (empty while the mod is off). They
    /// are applied to the text of the messages sent, before the Clean URLs mod.
    pub fn set_text_rules(&mut self, rules: Vec<extras::text_mods::CompiledRule>) {
        self.text_rules = rules;
    }

    /// Gives the Split long messages settings of the account, or `None` while the mod is off.
    pub fn set_split_settings(&mut self, settings: Option<SplitSettings>) {
        if self.split != settings {
            self.split = settings;
            self.update_split_preview();
        }
    }

    /// Gives the custom commands of the account (empty while the mod is off).
    pub fn set_custom_commands(&mut self, commands: Vec<CustomCommand>) {
        self.custom_commands = commands;
    }

    /// Gives the own user ID, used by the `{me}` placeholder of custom commands.
    pub fn set_own_user(&mut self, user: Option<UserId>) {
        self.own_user = user;
    }

    /// Recomputes how many parts the draft would be split into, and whether it exceeds the
    /// limit. Called after every change of the text, the mode or the settings.
    pub(super) fn update_split_preview(&mut self) {
        let Some(settings) = self.split else {
            self.split_preview = 0;
            self.split_exceeds = false;
            return;
        };
        if self.room.is_none() {
            self.split_preview = 0;
            self.split_exceeds = false;
            return;
        }
        let text = if self.editor.is_rich() {
            self.editor.plain_text()
        } else {
            self.editor.text()
        };
        let max_chars = settings.max_chars as usize;
        let exceeds = text.chars().count() > max_chars;
        self.split_exceeds = exceeds;
        self.split_preview = if exceeds && !matches!(self.mode, Mode::Edit { .. }) {
            let count = extras::split_messages::part_count(&text, max_chars, settings.show_counter);
            if count > 1 { count } else { 0 }
        } else {
            0
        };
    }

    /// Turns the Anonymise uploads mod on or off: the files sent get a random name and lose the
    /// metadata of their JPEG and PNG images (see [`extras::upload_mods::anonymise`]).
    pub fn set_anonymise_uploads(&mut self, on: bool) {
        self.anonymise_uploads = on;
    }

    /// Turns the native speller on or off. Off while another source of spelling marks the words, so
    /// that the two do not underline the same text twice. Turning it off clears its marks.
    pub fn set_native_spelling(&mut self, on: bool) {
        if self.native_spelling == on {
            return;
        }
        self.native_spelling = on;
        self.recheck_spelling();
    }

    /// Sets the decorations of an external source (the Autocorrect mod) on the text `text`, which
    /// the source checked. They are applied only while the text is still `text`: otherwise the
    /// source is cleared, and the source checks the text again. The decorations then follow the
    /// edits of the text like the others.
    pub fn set_external_decorations(
        &mut self,
        source: &'static str,
        text: &str,
        items: Vec<Decoration>,
    ) {
        if self.editor.text() != text {
            self.editor.clear_decorations(source);
            return;
        }
        if let Err(err) = self.editor.set_decorations(source, items) {
            tracing::debug!(%err, "cannot mark the external decorations");
            self.editor.clear_decorations(source);
        }
    }

    /// Opens the popover of an external source at `anchor`, the rectangle of the decorated text,
    /// with its `items`. The spelling popover closes. Nothing opens without items.
    pub fn open_external_popover(
        &mut self,
        anchor: Rectangle,
        items: Vec<menu::Item<extras::autocorrect::Choice>>,
    ) {
        use extras::autocorrect::Choice;
        let items = items
            .into_iter()
            .map(|item| {
                item.map(|choice| match choice {
                    Choice::Replace { range, with } => Message::ReplaceRange { range, with },
                    Choice::Mod(message) => Message::External(message),
                })
            })
            .collect::<Vec<_>>();
        self.spelling_popup = None;
        self.external_popup = (!items.is_empty()).then_some(ExternalPopup { anchor, items });
    }

    /// The editor's box wrapped as the anchor of the external popover, while one is open. Without
    /// one the box is returned as it is, so the widget tree is the one of a composer without the
    /// mod.
    pub(super) fn external_popover<'a>(
        &'a self,
        input: Element<'a, Message>,
    ) -> Element<'a, Message> {
        let Some(popup) = &self.external_popup else {
            return input;
        };
        let anchor = popup.anchor;
        let state = ContextMenuState {
            open_at: Some(Point::new(anchor.x, anchor.y + anchor.height)),
        };
        menu::context_menu(
            input,
            menu::Menu::new(popup.items.clone()),
            &state,
            |_| Message::ExternalClose,
            Message::ExternalClose,
        )
    }

    /// The number of changes of the text. Every edit, draft load, switch, send, cancel and
    /// replacement bumps it, so a caller that keeps the number it last read knows whether the text
    /// may have changed without reading it.
    pub fn text_revision(&self) -> u64 {
        self.text_revision
    }

    /// The decorations the composer holds for a source.
    pub fn decorations(&self, source: &str) -> &[Decoration] {
        self.editor.decorations(source)
    }

    /// Whether the popover of an external source (the Autocorrect mod's matches) is open.
    pub fn external_popover_open(&self) -> bool {
        self.external_popup.is_some()
    }

    /// Whether a popup of the composer is open over the timeline: the emoji picker (not while
    /// recording), the attach, schedule or overflow menu, the spelling or Autocorrect popover, or
    /// the autocomplete list. The GIF picker is the extras' popover, so it is not counted here.
    pub fn popup_open(&self) -> bool {
        (self.picker.is_some() && self.recording.is_none())
            || self.attach_open
            || self.schedule_open
            || self.more_open
            || self.spelling_popup.is_some()
            || self.external_popup.is_some()
            || self.autocomplete.is_open()
    }

    /// Records a replacement of the whole text (a switch, a draft load, an edit, a send, a cancel):
    /// bumps the revision, and clears the marks of the Autocorrect mod, which were for the text
    /// replaced. The mod checks the new text (see [`State::text_revision`]).
    pub(super) fn text_replaced(&mut self) {
        self.text_revision = self.text_revision.wrapping_add(1);
        self.editor.clear_decorations(extras::autocorrect::SOURCE);
        self.update_split_preview();
    }

    /// The byte ranges underlined as misspelled, in the order they were set. For tests.
    #[cfg(any(test, feature = "test-util"))]
    pub fn spelled_ranges(&self) -> Vec<Range<usize>> {
        self.editor
            .decorations(SPELLING)
            .iter()
            .map(|mark| mark.range.clone())
            .collect()
    }

    /// Replaces the text without checking it, as a draft load or an edit does. For tests.
    #[cfg(any(test, feature = "test-util"))]
    pub fn set_text_unchecked(&mut self, text: &str) {
        self.editor.set_text(text);
    }

    /// Enables the editor without a room, which the view does once a room is open. For tests.
    #[cfg(any(test, feature = "test-util"))]
    pub fn enable_for_test(&mut self) {
        self.editor.set_enabled(true);
    }

    /// Underlines the misspelled words of the text in [`SPELLING`]. A word under a mention pill is
    /// left alone. Without a checker the source is cleared. The source holds at most
    /// [`MAX_DECORATIONS`]: the first words beyond that stay plain. The spelling popover closes
    /// too: it holds a range of the text, and every change of the text comes here. The external
    /// popover closes as well, for the same reason. Nothing is underlined while the native speller
    /// is off (see [`State::set_native_spelling`]).
    pub fn recheck_spelling(&mut self) {
        self.spelling_popup = None;
        self.external_popup = None;
        let Some(checker) = self.spell.clone().filter(|_| self.native_spelling) else {
            self.editor.clear_decorations(SPELLING);
            return;
        };
        let text = self.editor.text();
        let pills: Vec<Range<usize>> = [PILLS, editor::RICH_PILLS]
            .into_iter()
            .flat_map(|source| self.editor.decorations(source).iter())
            .map(|pill| pill.range.clone())
            .collect();
        let scan = rescan(self.spell_scan.as_ref(), &text, &*checker);
        let items: Vec<Decoration> = scan
            .found
            .iter()
            .filter(|word| {
                !pills
                    .iter()
                    .any(|pill| word.start < pill.end && pill.start < word.end)
            })
            .take(MAX_DECORATIONS)
            .enumerate()
            .map(|(index, range)| Decoration {
                id: index as u64,
                range: range.clone(),
                severity: Severity::Error,
                stroke: Stroke::Squiggly,
                tooltip: None,
            })
            .collect();
        self.spell_scan = Some(scan);
        if let Err(err) = self.editor.set_decorations(SPELLING, items) {
            tracing::debug!(%err, "cannot mark the misspelled words");
            self.editor.clear_decorations(SPELLING);
        }
    }

    /// The emoji button as the anchor of the emoji picker: the picker opens as a popover of the
    /// button, at its right edge (above it, as the composer is at the bottom of the window). The
    /// picker is shown only when `shown` is set (not while recording).
    pub(super) fn emoji_popover<'a>(
        &'a self,
        button: Element<'a, composer::Message>,
        shown: bool,
    ) -> Element<'a, composer::Message> {
        let picker = self.picker.as_ref().filter(|_| shown);
        let images = |mxc: &str| self.emoji.image(mxc);
        let content: Element<'a, composer::Message> = match picker {
            Some(picker) => emoji_picker::view(picker, &images).map(Message::Picker),
            None => Space::new().into(),
        };
        menu::popover_end(button, content, picker.is_some(), Message::PickerClose)
    }

    /// Opens the emoji picker, as a popover of the emoji button, with the saved recents and tone,
    /// or closes it. Nothing opens while no room is open.
    pub(super) fn toggle_picker(&mut self) -> Task<Message> {
        if self.picker.take().is_some() {
            return self.focus_editor();
        }
        if self.room.is_none() {
            return Task::none();
        }
        self.attach_open = false;
        let mut picker =
            emoji_picker::State::with_field_id(&self.recent, self.picker_field.clone());
        let _ = picker.update(emoji_picker::Message::Tone(self.tone));
        picker.set_packs(self.packs.clone());
        self.request_packs();
        let focus = picker.focus().map(Message::Picker);
        self.picker = Some(picker);
        focus
    }

    /// Opens the schedule menu above the composer, or closes it when it is open. Nothing opens while
    /// no room is open, in a thread (scheduling is for the main timeline), or while recording.
    pub(super) fn toggle_schedule_menu(&mut self) -> Task<Message> {
        if self.schedule_open {
            self.schedule_open = false;
            return self.focus_editor();
        }
        if self.room.is_none() || self.thread.is_some() || self.is_recording() {
            return Task::none();
        }
        self.picker = None;
        self.attach_open = false;
        self.schedule_open = true;
        Task::none()
    }

    /// How many messages the open room has scheduled: the banner above the composer shows it.
    pub fn set_scheduled(&mut self, count: usize) {
        self.scheduled = count;
    }

    /// Clears the text once its message is scheduled: the message is no longer typed here.
    pub fn text_scheduled(&mut self) {
        self.editor.clear();
        self.text_replaced();
        self.clear_pills();
    }

    /// Opens the attach menu above the composer, or closes it when it is open. Opening it closes
    /// the emoji picker. Nothing opens while no room is open or where the button is not shown.
    pub(super) fn toggle_attach_menu(&mut self) -> Task<Message> {
        if self.attach_open {
            self.attach_open = false;
            return self.focus_editor();
        }
        if self.room.is_none() || !self.can_attach() {
            return Task::none();
        }
        self.picker = None;
        self.attach_open = true;
        Task::none()
    }

    /// Applies a message of the open picker. A pick inserts the glyph at the caret and closes the
    /// picker; the recents and a tone change are saved.
    pub(super) fn picker_update(&mut self, message: emoji_picker::Message) -> Task<Message> {
        let Some(mut picker) = self.picker.take() else {
            // The popover and the picker both hear Escape: when the popover's close came first,
            // the picker is already closed and the focus still returns to the editor.
            return if matches!(message, emoji_picker::Message::Escape) {
                self.focus_editor()
            } else {
                Task::none()
            };
        };
        let tone_chosen = matches!(message, emoji_picker::Message::Tone(_));
        let mut task = picker.update(message).map(Message::Picker);
        let mut closed = false;
        for out in picker.take_outbox() {
            match out {
                emoji_picker::Out::Picked(glyph) => {
                    self.insert_at_caret(&glyph);
                    // The stored recents may have changed while the picker was open: push onto
                    // them, not onto the picker's copy.
                    emoji_picker::recent::push(&mut self.recent, &glyph);
                    let value = serde_json::json!(self.recent);
                    self.save(RECENT_KEY, value);
                    closed = true;
                }
                // A custom emoji goes in as its `:shortcode:`, and is recorded for the send. It is
                // not added to the recents, which keep glyphs.
                emoji_picker::Out::PickedCustom(emoticon) => {
                    self.insert_at_caret(&format!(":{}:", emoticon.shortcode));
                    self.record_emoticon(emoticon);
                    closed = true;
                }
                emoji_picker::Out::Closed => closed = true,
            }
        }
        if tone_chosen {
            self.tone = picker.tone();
            let value = serde_json::json!(self.tone);
            self.save(TONE_KEY, value);
        }
        if closed {
            task = Task::batch([task, self.focus_editor()]);
        } else {
            self.picker = Some(picker);
        }
        task
    }

    /// Inserts `glyph` at the caret of the composer.
    pub(super) fn insert_at_caret(&mut self, glyph: &str) {
        let caret = self.editor.caret_byte();
        let _ = self.editor.replace_range(caret..caret, glyph);
    }

    /// Applies a saved value of a device setting: the recents or the tone. Other keys, and values
    /// of the wrong type (a recents value that is not a list, a tone out of range), are ignored:
    /// the saved ones stay. An open picker keeps the recents it was opened with; the next pick
    /// goes onto `self.recent`.
    pub(super) fn restore_setting(&mut self, key: &str, value: &serde_json::Value) {
        match key {
            RECENT_KEY => {
                let Some(items) = value.as_array() else {
                    return;
                };
                let stored: Vec<String> = items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_owned))
                    .collect();
                self.recent = emoji_picker::recent::load(&stored);
            }
            TONE_KEY => {
                let tone = value
                    .as_u64()
                    .and_then(|tone| u8::try_from(tone).ok())
                    .filter(|tone| *tone <= emoji_picker::data::TONES);
                if let Some(tone) = tone {
                    self.tone = tone;
                }
            }
            _ => {}
        }
    }

    /// Saves a device setting.
    pub(super) fn save(&mut self, key: &str, value: serde_json::Value) {
        self.outbox.push(Command::Settings(SettingsCmd::Set {
            request: RequestId::next(),
            key: key.to_owned(),
            level: SettingLevel::Device,
            value,
        }));
    }
}
