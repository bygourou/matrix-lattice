use super::*;
use crate::widgets::composer::rich::LinkState;

impl State {
    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        // While recording, the text field is not drawn: its keys and its sends do not reach it.
        if self.is_recording()
            && matches!(
                message,
                Message::Editor(_)
                    | Message::Send
                    | Message::SendAsMessage
                    | Message::Format(_)
                    | Message::ToggleRich
                    | Message::RichFormat(_)
                    | Message::LinkOpen
            )
        {
            return Task::none();
        }
        let task = match message {
            // The app takes these before the screen (see `app::lift`).
            Message::Extras(_) | Message::Ext(_) => Task::none(),
            Message::Editor(message) => {
                // A file added or removed changes the draft too: its save is scheduled as for a text
                // change, so the stored draft never keeps a file the composer dropped.
                if matches!(
                    message,
                    editor::Message::AttachmentAdded(_)
                        | editor::Message::RemoveAttachment(_)
                        | editor::Message::ClearAttachments
                ) {
                    self.text_edited = self.room.is_some();
                }
                self.editor.update(message).map(Message::Editor)
            }
            Message::Send => {
                // With rows shown, the send button accepts the chosen row, as Enter does.
                if self.autocomplete.wants_keys() {
                    self.autocomplete
                        .update(autocomplete::Message::Key(autocomplete::Key::Accept));
                    Task::none()
                } else {
                    self.editor
                        .update(editor::Message::Submit)
                        .map(Message::Editor)
                }
            }
            Message::SendAsMessage => {
                self.send_unparsed = true;
                let task = self
                    .editor
                    .update(editor::Message::Submit)
                    .map(Message::Editor);
                self.drain();
                self.send_unparsed = false;
                task
            }
            Message::CancelMode => {
                self.cancel_mode();
                Task::none()
            }
            Message::Autocomplete(message) => {
                self.autocomplete.update(message);
                Task::none()
            }
            Message::Picker(message) => self.picker_update(message),
            Message::Emoji(message) => self.emoji.update(message).map(Message::Emoji),
            Message::TogglePicker => self.toggle_picker(),
            Message::PickerClose => {
                self.picker = None;
                Task::none()
            }
            Message::FocusEditor => self.focus_editor(),
            Message::ToggleAttachMenu => self.toggle_attach_menu(),
            Message::AttachMenu(open) => {
                if open == self.attach_open {
                    Task::none()
                } else {
                    self.toggle_attach_menu()
                }
            }
            Message::ToggleScheduleMenu => self.toggle_schedule_menu(),
            Message::ScheduleMenu(open) => {
                if open == self.schedule_open {
                    Task::none()
                } else {
                    self.toggle_schedule_menu()
                }
            }
            Message::ScheduleMessage => {
                self.schedule_open = false;
                if let Some((room, message)) = self.scheduled_message() {
                    self.intents.push(Intent::Schedule { room, message });
                }
                Task::none()
            }
            Message::MoreMenu(open) => {
                if open == self.more_open {
                    Task::none()
                } else if open {
                    self.picker = None;
                    self.attach_open = false;
                    self.schedule_open = false;
                    self.more_open = true;
                    Task::none()
                } else {
                    self.more_open = false;
                    Task::none()
                }
            }
            Message::OpenScheduled => {
                if let Some(room) = self.room.clone() {
                    self.intents.push(Intent::OpenScheduled(room));
                }
                Task::none()
            }
            Message::PickFiles => {
                self.attach_open = false;
                self.intents.push(Intent::PickFiles);
                Task::none()
            }
            Message::CreatePoll => {
                self.attach_open = false;
                self.intents.push(Intent::CreatePoll);
                Task::none()
            }
            Message::ShareLocation => {
                self.attach_open = false;
                self.intents.push(Intent::ShareLocation);
                Task::none()
            }
            Message::RecordVoice => {
                self.attach_open = false;
                if !self.is_recording() {
                    self.intents.push(Intent::StartRecording);
                }
                Task::none()
            }
            Message::CancelRecording => {
                if self.is_recording() {
                    self.intents.push(Intent::CancelRecording);
                }
                Task::none()
            }
            Message::SendRecording => {
                if self.is_recording() {
                    self.intents.push(Intent::SendRecording);
                }
                Task::none()
            }
            Message::ToggleFormatting => {
                self.show_formatting = !self.show_formatting;
                Task::none()
            }
            Message::Format(action) => {
                self.editor.apply_format(action);
                self.focus_editor()
            }
            Message::ToggleRich => {
                self.link_form = None;
                self.editor.set_rich(!self.editor.is_rich());
                // The text is the same in both modes, but a list marker or a block break may move.
                self.text_replaced();
                self.recheck_spelling();
                // The saved draft changes with the mode (its HTML): the save is scheduled as for a
                // text change (see the end of `update`).
                self.text_edited = self.room.is_some();
                self.focus_editor()
            }
            Message::RichFormat(action) => {
                self.editor.apply_rich(action);
                self.focus_editor()
            }
            Message::LinkOpen => self.open_link_form(),
            Message::LinkText(text) => {
                if let Some(form) = self.link_form.as_mut() {
                    form.text = text;
                }
                Task::none()
            }
            Message::LinkUrl(url) => {
                if let Some(form) = self.link_form.as_mut() {
                    form.url = url;
                }
                Task::none()
            }
            Message::LinkSave => {
                if self.save_link_form() {
                    self.focus_editor()
                } else {
                    Task::none()
                }
            }
            Message::LinkRemove => {
                self.link_form = None;
                self.editor.apply_rich(RichAction::RemoveLinks);
                self.focus_editor()
            }
            Message::LinkCancel => {
                self.link_form = None;
                self.focus_editor()
            }
            Message::DraftTick(generation) => {
                if generation == self.draft_generation {
                    self.save_draft();
                }
                Task::none()
            }
            Message::SpellingPick(index) => {
                self.pick_spelling(index);
                Task::none()
            }
            Message::SpellingClose => {
                self.spelling_popup = None;
                Task::none()
            }
            Message::ReplaceRange { range, with } => {
                // A refused range changes nothing: the text, the marks and the popover stay.
                if self.editor.replace_range(range, &with.0) {
                    self.text_replaced();
                    self.external_popup = None;
                }
                Task::none()
            }
            Message::External(message) => {
                self.external_popup = None;
                self.intents.push(Intent::External(message));
                Task::none()
            }
            Message::ExternalClose => {
                self.external_popup = None;
                Task::none()
            }
            Message::PartTimeout(request) => {
                self.part_failed(&request);
                Task::none()
            }
        };
        self.drain();
        self.settle_emoji();
        self.settle_format();
        self.settle(task)
    }

    /// Ends an update or an event: puts back what failed to go out, and gives the tasks this
    /// started with `task`.
    fn settle(&mut self, task: Task<Message>) -> Task<Message> {
        self.place_unsent();
        let mut tasks = vec![task];
        if std::mem::take(&mut self.text_edited) {
            // The user changed the composer: a draft load still in flight must not fill it now.
            self.cancel_load();
            tasks.push(self.schedule_draft());
        }
        tasks.append(&mut self.part_tasks);
        Task::batch(tasks)
    }

    /// Answers an [`Intent::Suggest`] with the members of the open room (users) or the joined
    /// rooms (rooms) matching `query`. An answer for a query the text moved on from is ignored.
    pub fn suggest(
        &mut self,
        kind: autocomplete::Kind,
        query: String,
        members: &[Member],
        rooms: &[RoomSummary],
    ) {
        let items = match kind {
            autocomplete::Kind::User => suggest::users(&query, members),
            autocomplete::Kind::Room => suggest::rooms(&query, rooms),
            // Emoji are answered by the widget, commands by the composer: nothing to ask.
            autocomplete::Kind::Emoji | autocomplete::Kind::Command => return,
        };
        self.autocomplete
            .set_suggestions(autocomplete::Suggestions { kind, query, items });
        self.editor.set_autocomplete(self.autocomplete.routing());
    }

    /// Asks the core for the saved emoji recents and skin tone. The app calls it on entering the
    /// shell.
    pub fn load_prefs(&mut self) {
        for key in [RECENT_KEY, TONE_KEY] {
            self.outbox.push(Command::Settings(SettingsCmd::Get {
                request: RequestId::next(),
                key: key.to_owned(),
                level: SettingLevel::Device,
            }));
        }
    }

    /// Applies a core event: a draft load (its files decode their thumbnails: the returned task
    /// runs), the saved emoji recents and skin tone.
    pub fn on_event(&mut self, event: &Event) -> Task<Message> {
        let task = match event {
            Event::Timeline(TimelineEvt::Draft { request, draft, .. })
                if self.unsent_draft(request, Some(draft.as_ref())) =>
            {
                Task::none()
            }
            Event::Error {
                request: Some(request),
                ..
            } if self.unsent_draft(request, None) => Task::none(),
            Event::Timeline(TimelineEvt::Draft {
                request,
                room,
                thread,
                draft,
            }) => self.draft_loaded(*request, room, thread, draft.as_ref()),
            Event::Error {
                request: Some(request),
                ..
            } if self.draft_request == Some(*request) => {
                self.cancel_load();
                Task::none()
            }
            Event::Timeline(TimelineEvt::ImagePacks { request, packs, .. })
                if self.packs_request.as_ref() == Some(request) =>
            {
                self.packs_arrived(packs);
                Task::none()
            }
            Event::Timeline(TimelineEvt::Queued { request, .. }) => {
                self.attachment_requests.remove(request);
                self.sent_texts.remove(request);
                self.attachment_answered(request);
                self.part_queued(request);
                Task::none()
            }
            Event::Timeline(TimelineEvt::Done { request, .. }) => {
                self.sent_texts.remove(request);
                Task::none()
            }
            Event::Media(evt) => self.emoji.on_evt(evt).map(Message::Emoji),
            Event::Session(SessionEvt::LoggedOut { .. }) => {
                self.drop_unsent();
                Task::none()
            }
            Event::Error {
                request: Some(request),
                kind,
                ..
            } => {
                self.emoji.on_error(request);
                self.attachment_answered(request);
                self.part_failed(request);
                self.text_failed(request);
                if self.command_requests.remove(request) {
                    self.intents
                        .push(Intent::Notify(commands::failure_text(kind)));
                }
                if let Some(name) = self.attachment_requests.remove(request) {
                    self.intents.push(Intent::Notify(file_refused(&name, kind)));
                }
                Task::none()
            }
            _ => Task::none(),
        };
        if let Event::Settings(
            SettingsEvt::Value {
                key,
                level: SettingLevel::Device,
                value: Some(value),
                ..
            }
            | SettingsEvt::Changed {
                key,
                level: SettingLevel::Device,
                value: Some(value),
            },
        ) = event
        {
            self.restore_setting(key, value);
        }
        self.settle_emoji();
        self.settle(task)
    }

    /// The keyboard of the emoji picker (Escape closes it), while it is open. The app keeps it
    /// in its subscriptions.
    pub fn subscription(&self) -> Subscription<Message> {
        match &self.picker {
            Some(picker) => picker.subscription().map(Message::Picker),
            None => Subscription::none(),
        }
    }

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Takes what the composer asks the app to do.
    pub fn take_intents(&mut self) -> Vec<Intent> {
        std::mem::take(&mut self.intents)
    }

    /// Opens the link dialog for the selection: it edits the link there, or asks for the URL, and
    /// for the text too when the selection is empty. Nothing opens outside rich mode, or where
    /// links cannot be made (a code block, a mention).
    fn open_link_form(&mut self) -> Task<Message> {
        let (form, focus) = match self.editor.rich_link_state() {
            Some(LinkState::Edit(url)) => (
                LinkForm {
                    text: String::new(),
                    url,
                    editing: true,
                    show_text: false,
                },
                self.link_url_field.clone(),
            ),
            Some(LinkState::CreateWithText) => (
                LinkForm {
                    text: String::new(),
                    url: String::new(),
                    editing: false,
                    show_text: true,
                },
                self.link_text_field.clone(),
            ),
            Some(LinkState::Create) => (
                LinkForm {
                    text: String::new(),
                    url: String::new(),
                    editing: false,
                    show_text: false,
                },
                self.link_url_field.clone(),
            ),
            Some(LinkState::Disabled) | None => return Task::none(),
        };
        self.link_form = Some(form);
        operation::focus(focus)
    }

    /// Saves the link dialog: links the selection (or the text the dialog gives, then the link)
    /// and closes it. An incomplete dialog stays open. Returns whether the dialog closed.
    fn save_link_form(&mut self) -> bool {
        let Some(form) = self.link_form.as_ref() else {
            return false;
        };
        if !form.can_save() {
            return false;
        }
        let action = if form.show_text {
            RichAction::LinkWithText {
                url: form.url.clone(),
                text: form.text.clone(),
            }
        } else {
            RichAction::Link(form.url.clone())
        };
        self.link_form = None;
        self.editor.apply_rich(action);
        true
    }
}

/// The notice of the file `name` the core refused.
pub fn file_refused(name: &str, kind: &ErrorKind) -> String {
    let reason = match kind {
        ErrorKind::Other(text) => text.clone(),
        _ => t!("w11-composer-attachment-refused-generic"),
    };
    t!(
        "w11-composer-attachment-refused",
        name = name,
        reason = reason.as_str()
    )
}
