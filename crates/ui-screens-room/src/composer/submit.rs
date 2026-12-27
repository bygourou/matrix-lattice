use super::*;

impl State {
    /// Handles one output of the widget: a send, a typing change, or a request to the app.
    pub(super) fn on_out(&mut self, out: Out) {
        match out {
            Out::Submit {
                text,
                format,
                attachments,
            } => self.submit(text, format, attachments),
            Out::EditLast => self.intents.push(Intent::EditLast),
            Out::PasteRequested => self.intents.push(Intent::ReadClipboard),
            Out::AttachmentRejected(err) => self.intents.push(Intent::Notify(err.user_message())),
            Out::EditAttachment(id) => self.intents.push(Intent::EditImage(id)),
            Out::EditDone(ticket, attachment) => self.edit_done(ticket, attachment),
            // As for a file added: the draft is saved again.
            Out::AttachmentsChanged => self.text_edited = self.room.is_some(),
            Out::TextChanged => self.text_changed(),
            Out::DecorationClicked { source, id, anchor } if source == SPELLING => {
                self.open_spelling(id, anchor);
            }
            Out::DecorationClicked { source, id, anchor } => {
                self.intents
                    .push(Intent::DecorationClicked { source, id, anchor });
            }
        }
    }

    /// Sends the message of the composer to the open room (or its thread), as the mode says,
    /// then the attachments, then resets the composer. Nothing is sent without a room.
    pub(super) fn submit(
        &mut self,
        text: String,
        format: TextFormat,
        attachments: Vec<Attachment>,
    ) {
        let Some(room) = self.room.clone() else {
            return;
        };
        if self.split_in_progress() {
            self.command_error = Some(CommandError::SplitInProgress);
            return;
        }
        let date = chrono::Local::now().format("%Y-%m-%d").to_string();
        // A line starting with `/` is a command, except in an edit (its text is sent as typed) or
        // when the user sends an unknown command as a message.
        let parsed = match self.mode {
            Mode::Edit { .. } => None,
            _ if self.send_unparsed => None,
            // Rich mode sends HTML, but what the user typed is the plain text of the editor: a
            // command is read from that, as in the plain editor.
            _ if self.editor.is_rich() => commands::parse_with(
                &self.editor.plain_text(),
                &room,
                TextFormat::Plain,
                &self.custom_commands,
                self.own_user.as_ref(),
                &date,
            ),
            // Other HTML is never a command.
            _ if format == TextFormat::Html => None,
            _ => commands::parse_with(
                &text,
                &room,
                format,
                &self.custom_commands,
                self.own_user.as_ref(),
                &date,
            ),
        };
        let mut body = text;
        let mut format = format;
        let mut kind = TextKind::Text;
        match parsed {
            None => {}
            Some(Slash::Send {
                body: sent,
                format: sent_format,
                kind: sent_kind,
            }) => {
                body = sent;
                format = sent_format;
                kind = sent_kind;
            }
            // A command runs; the attachments go out as usual, the text is not a message.
            Some(Slash::Run(command)) => {
                if let Some(request) = commands::request_of(&command) {
                    self.command_requests.insert(request);
                }
                self.outbox.push(command);
                body.clear();
            }
            // The app opens the help or the developer tools dialog, asks for the room picture or
            // sets its `mxc://` URL; the text is not a message.
            Some(Slash::Help) => {
                self.intents.push(Intent::ShowHelp);
                body.clear();
            }
            Some(Slash::Devtools) => {
                self.intents.push(Intent::ShowDevtools(room.clone()));
                body.clear();
            }
            Some(Slash::PickRoomAvatar) => {
                self.intents.push(Intent::PickRoomAvatar(room.clone()));
                body.clear();
            }
            Some(Slash::SetRoomAvatarUrl(url)) => {
                self.intents.push(Intent::SetRoomAvatarUrl {
                    room: room.clone(),
                    url,
                });
                body.clear();
            }
            Some(Slash::Invite { user, reason }) => {
                self.intents.push(Intent::Invite {
                    room: room.clone(),
                    user,
                    reason,
                });
                body.clear();
            }
            // A custom command in insert mode: the expansion replaces the text, nothing is sent.
            Some(Slash::Insert(expanded)) => {
                self.editor.set_text(&expanded);
                self.text_replaced();
                self.recheck_spelling();
                self.answer_autocomplete();
                self.text_changed();
                self.command_error = None;
                return;
            }
            // Refused: the text and the attachments stay in the composer.
            Some(Slash::Unknown(name)) => {
                self.command_error = Some(CommandError::Unknown(name));
                return;
            }
            Some(Slash::Invalid { usage }) => {
                self.command_error = Some(CommandError::Invalid(usage));
                return;
            }
        }
        let had_text = !body.is_empty();
        let pre_steps_body = body.clone();
        (body, format) = self.send_steps(body, format, kind);
        // Rules that leave nothing to send keep the text in the editor, as a refused command does.
        if had_text && body.is_empty() && attachments.is_empty() {
            self.command_error = Some(CommandError::RulesLeftNothing);
            return;
        }
        // A reply with no text sends its reply with the first file, so the files answer it.
        let reply_to = match &self.mode {
            Mode::Reply { event, .. } if body.is_empty() => Some(event.clone()),
            _ => None,
        };
        let sends = !body.is_empty() || !attachments.is_empty();
        let mut split_sent = false;
        if !body.is_empty() {
            let split = self
                .split
                .filter(|_| !matches!(self.mode, Mode::Edit { .. }));
            let rich_html = format == TextFormat::Html && self.editor.is_rich();
            let html_fallback = format == TextFormat::Html && !rich_html;
            let parts = split.and_then(|settings| {
                let source = if rich_html {
                    self.editor.plain_text()
                } else if html_fallback {
                    pre_steps_body.clone()
                } else {
                    body.clone()
                };
                let parts = extras::split_messages::split_parts(
                    &source,
                    settings.max_chars as usize,
                    settings.show_counter,
                );
                (parts.len() > 1).then_some((parts, settings.keep_formatting))
            });
            if let Some((parts, keep_formatting)) = parts {
                let mentions = self.editor.mentions_room();
                for (index, part) in parts.into_iter().enumerate() {
                    let (part_body, part_format) = if format == TextFormat::Html {
                        if rich_html && keep_formatting {
                            (html_text(&part), TextFormat::Html)
                        } else {
                            (part, TextFormat::Plain)
                        }
                    } else if keep_formatting || format == TextFormat::Plain {
                        (part, format)
                    } else {
                        (part, TextFormat::Plain)
                    };
                    let emoticons = self.emoticons_in(&part_body);
                    let mentions_room = mentions && part_body.contains("@room");
                    let mode = if index == 0 {
                        self.mode.clone()
                    } else {
                        Mode::Normal
                    };
                    let command = self.message_in_mode(
                        room.clone(),
                        part_body,
                        part_format,
                        kind,
                        emoticons,
                        mentions_room,
                        (&mode, &self.thread),
                    );
                    self.parts_waiting.push_back(Command::Timeline(command));
                }
                split_sent = true;
                self.send_next_part();
            } else {
                let emoticons = self.emoticons_in(&body);
                let mentions_room = self.editor.mentions_room();
                let command =
                    self.message(room.clone(), body, format, kind, emoticons, mentions_room);
                self.outbox.push(Command::Timeline(command));
            }
        }
        if !attachments.is_empty() {
            if split_sent || !self.parts_waiting.is_empty() || self.part_in_flight.is_some() {
                let held = self.editor.held_attachments();
                self.deferred_attachments =
                    Some((room.clone(), held, reply_to, self.thread.clone()));
            } else {
                self.send_attachments(&room, attachments, reply_to, self.thread.clone());
            }
        }
        if sends && self.thread.is_none() && self.prefs.scroll_to_bottom_on_send {
            self.intents.push(Intent::Sent);
        }
        // The message replaces the draft it was written in. An edit never had one.
        if !matches!(self.mode, Mode::Edit { .. }) {
            self.outbox.push(Command::Timeline(TimelineCmd::SaveDraft {
                room,
                thread: self.thread.clone(),
                draft: None,
            }));
        }
        // A save still scheduled for the text just sent must not write it back.
        self.invalidate_draft_ticks();
        self.editor.clear();
        self.text_replaced();
        self.clear_pills();
        self.recheck_spelling();
        self.emoticons.clear();
        self.link_form = None;
        self.mode = Mode::Normal;
        self.attach_open = false;
        self.more_open = false;
        self.command_error = None;
        self.stop_typing();
    }

    /// The body and the format of a message whose mention pills become links, or `None` when the
    /// message is sent as typed. Only a plain text send links: not a command, not an edit, and
    /// only in Markdown or plain format. A Markdown message gets Markdown links; a plain one is
    /// sent as HTML. `body` is the text sent, the end of the editor text without its prefix.
    /// Rich text (HTML) is sent as it is. Each text piece between the pills goes through `rewrite`,
    /// before it is escaped; the links themselves are never passed to it.
    pub(super) fn link_pills(
        &self,
        body: &str,
        format: TextFormat,
        kind: TextKind,
        rewrite: &dyn Fn(&str) -> String,
    ) -> Option<(String, TextFormat)> {
        if body.is_empty()
            || !matches!(kind, TextKind::Text)
            || matches!(self.mode, Mode::Edit { .. })
            || format == TextFormat::Html
        {
            return None;
        }
        let full = self.editor.text();
        let body_end = full.trim_end().len();
        let body_start = body_end.checked_sub(body.len())?;
        if full.get(body_start..body_end) != Some(body) {
            return None;
        }
        let pills: Vec<(Range<usize>, Pill)> = self
            .live_pills(&full)
            .into_iter()
            .filter(|(range, _)| range.start >= body_start && range.end <= body_end)
            .map(|(range, pill)| (range.start - body_start..range.end - body_start, pill))
            .collect();
        if pills.is_empty() {
            return None;
        }
        let markdown = match format {
            TextFormat::Markdown => true,
            TextFormat::Plain => false,
            _ => return None,
        };
        let mut linked = String::new();
        let mut at = 0;
        for (range, pill) in &pills {
            if range.start < at {
                continue;
            }
            let before = body.get(at..range.start)?;
            let link = if markdown {
                format!(
                    "[{}](https://matrix.to/#/{})",
                    markdown_label(&pill.label),
                    pill.user.as_str()
                )
            } else {
                format!(
                    "<a href=\"https://matrix.to/#/{}\">{}</a>",
                    html_escape(pill.user.as_str()),
                    html_escape(&pill.label)
                )
            };
            if markdown {
                linked.push_str(&rewrite(before));
            } else {
                linked.push_str(&html_text(&rewrite(before)));
            }
            linked.push_str(&link);
            at = range.end;
        }
        let tail = body.get(at..)?;
        if markdown {
            linked.push_str(&rewrite(tail));
            Some((linked, TextFormat::Markdown))
        } else {
            linked.push_str(&html_text(&rewrite(tail)));
            Some((linked, TextFormat::Html))
        }
    }

    /// The text and format a message is sent with, after its send-time steps. Plain text gets the
    /// text rules and the URL cleaning, then its mention pills become links (see `link_pills`). The
    /// rules follow the format the user typed in, not the markup of the pills: they run on the text
    /// pieces, before the links are made, so no link is ever rewritten. An edit gets no rule, only
    /// the URL cleaning. Other text is kept as it is.
    pub(super) fn send_steps(
        &self,
        body: String,
        format: TextFormat,
        kind: TextKind,
    ) -> (String, TextFormat) {
        if !matches!(kind, TextKind::Text) || format == TextFormat::Html {
            return (body, format);
        }
        let rules: &[extras::text_mods::CompiledRule] = if matches!(self.mode, Mode::Edit { .. }) {
            &[]
        } else {
            &self.text_rules
        };
        let clean = self.clean_urls;
        let rewrite = |piece: &str| extras::text_mods::outgoing(piece, rules, clean);
        let mut linked = self.link_pills(&body, format, kind, &rewrite);
        // The pieces together stay under the cap: past it, the rules are not applied.
        if linked
            .as_ref()
            .is_some_and(|(text, _)| text.len() > extras::text_mods::MAX_OUTPUT_BYTES)
        {
            let clean_only = |piece: &str| extras::text_mods::outgoing(piece, &[], clean);
            linked = self.link_pills(&body, format, kind, &clean_only);
        }
        match linked {
            Some(linked) => linked,
            None => (rewrite(&body), format),
        }
    }

    /// The room and the message a schedule sends: the text as the composer would send it at once,
    /// with its command, its send-time steps and its custom emoji. `None` unless the composer writes
    /// a new message (no edit, no reply, no thread), without attachments, when the text is a command
    /// that is not a message, or when nothing is left to send. A reply cannot be scheduled.
    pub(super) fn scheduled_message(&self) -> Option<(RoomId, TextMessage)> {
        if !matches!(self.mode, Mode::Normal) || self.thread.is_some() {
            return None;
        }
        let room = self.room.clone()?;
        let (format, text) = self.editor.scheduled_text()?;
        let parsed = match format {
            TextFormat::Html => None,
            _ => commands::parse(&text, &room, format),
        };
        let (body, format, kind) = match parsed {
            None => (text, format, TextKind::Text),
            Some(Slash::Send { body, format, kind }) => (body, format, kind),
            Some(_) => return None,
        };
        let (body, format) = self.send_steps(body, format, kind);
        if body.is_empty() {
            return None;
        }
        let emoticons = self.emoticons_in(&body);
        Some((
            room,
            TextMessage {
                body,
                format,
                kind,
                emoticons,
            },
        ))
    }

    /// Whether the schedule menu offers the composer's message (see `scheduled_message`).
    ///
    /// Asked on every frame, so in rich mode it does not build the message: its HTML makes the
    /// rich model re-read the whole text, which took seconds for a 2000-letter word. The rich text
    /// is a message whenever it is not blank (its HTML is never empty).
    pub(super) fn schedulable(&self) -> bool {
        if self.editor.is_rich() {
            return matches!(self.mode, Mode::Normal)
                && self.thread.is_none()
                && self.room.is_some()
                && self.editor.rich_text_to_schedule();
        }
        self.scheduled_message().is_some()
    }

    /// Queues one `SendAttachment` per file, in order, and sends the first. Only the first one
    /// answers `in_reply_to`. The commands are not logged: their `Debug` prints the bytes.
    pub(super) fn send_attachments(
        &mut self,
        room: &RoomId,
        attachments: Vec<Attachment>,
        mut in_reply_to: Option<EventId>,
        thread: Option<EventId>,
    ) {
        for attachment in attachments {
            let reply = in_reply_to.take();
            let waiting = match attachment.waiting {
                Some(ticket) => WaitingFile::Rendering(RenderingFile {
                    ticket,
                    name: attachment.name,
                    room: room.clone(),
                    in_reply_to: reply,
                    thread: thread.clone(),
                }),
                None => {
                    WaitingFile::Ready(self.send_command(room, attachment, reply, thread.clone()))
                }
            };
            self.attachment_waiting.push_back(waiting);
        }
        self.send_next_attachment();
    }

    /// The `SendAttachment` of a file, whose answer is awaited from now on.
    fn send_command(
        &mut self,
        room: &RoomId,
        attachment: Attachment,
        in_reply_to: Option<EventId>,
        thread: Option<EventId>,
    ) -> Command {
        let Attachment {
            name, mime, data, ..
        } = attachment;
        let bytes = Arc::try_unwrap(data).unwrap_or_else(|arc| (*arc).clone());
        let request = RequestId::next();
        self.attachment_requests.insert(request, name.clone());
        // The error notice names the file as the user picked it, so only the sent name changes.
        let (sent_name, bytes) = if self.anonymise_uploads {
            extras::upload_mods::anonymise(&name, &mime, bytes)
        } else {
            (name, bytes)
        };
        Command::Timeline(TimelineCmd::SendAttachment {
            request,
            room: room.clone(),
            name: sent_name,
            mime,
            bytes,
            caption: None,
            in_reply_to,
            thread,
        })
    }

    /// The edited picture of `ticket` is ready, in a message submitted before: it takes its place
    /// among the files waiting. Without a file (the edit failed) nothing is sent in its place, and
    /// the user is told.
    pub(super) fn edit_done(&mut self, ticket: EditTicket, attachment: Option<Attachment>) {
        // Held behind the parts of a split message.
        if let Some((_, files, ..)) = &mut self.deferred_attachments
            && let Some(at) = files.iter().position(|file| file.waiting() == Some(ticket))
        {
            match attachment {
                Some(attachment) => files[at].set_rendered(attachment),
                None => {
                    let file = files.remove(at);
                    let name = file.attachment().name.clone();
                    self.edited_not_sent(&name);
                }
            }
            return;
        }
        let place = self
            .attachment_waiting
            .iter()
            .position(|file| matches!(file, WaitingFile::Rendering(file) if file.ticket == ticket));
        let Some(at) = place else {
            return;
        };
        let Some(WaitingFile::Rendering(file)) = self.attachment_waiting.remove(at) else {
            return;
        };
        match attachment {
            Some(attachment) => {
                let command =
                    self.send_command(&file.room, attachment, file.in_reply_to, file.thread);
                self.attachment_waiting
                    .insert(at, WaitingFile::Ready(command));
            }
            None => {
                self.edited_not_sent(&file.name);
                // The next file of the message is then the one that answers.
                if let Some(reply) = file.in_reply_to
                    && let Some(next) = self.attachment_waiting.get_mut(at)
                {
                    match next {
                        WaitingFile::Ready(Command::Timeline(TimelineCmd::SendAttachment {
                            in_reply_to,
                            ..
                        }))
                        | WaitingFile::Rendering(RenderingFile { in_reply_to, .. }) => {
                            in_reply_to.get_or_insert(reply);
                        }
                        WaitingFile::Ready(_) => {}
                    }
                }
            }
        }
        self.send_next_attachment();
    }

    /// Tells the user that a picture could not be edited, so it was not sent.
    fn edited_not_sent(&mut self, name: &str) {
        self.intents
            .push(Intent::Notify(t!("mod-image-editor-not-sent", name = name)));
    }

    /// Whether an attached picture has an edit that is not done: it runs, or failed, in the
    /// composer or among the files held for a split message.
    pub(super) fn unfinished_edit(&self) -> bool {
        // Any other attachment has bytes: an empty file is refused.
        let unfinished =
            |attachment: &Attachment| attachment.size() == 0 || attachment.waiting.is_some();
        self.editor
            .attachments()
            .iter()
            .any(|attachment| unfinished(attachment))
            || self
                .deferred_attachments
                .as_ref()
                .is_some_and(|(_, files, ..)| {
                    files.iter().any(|file| unfinished(file.attachment()))
                })
    }

    /// The session ended: the files not given to the core yet are dropped. They would go out from
    /// the next account.
    pub(super) fn drop_waiting_files(&mut self) {
        self.attachment_in_flight = None;
        if !self.attachment_waiting.is_empty() {
            self.attachment_waiting.clear();
            self.intents
                .push(Intent::Notify(t!("mod-image-editor-signed-out")));
        }
    }

    /// Shows or hides the Edit buttons of the attached pictures (the Image editor mod).
    pub fn set_image_editing(&mut self, on: bool) {
        self.editor.set_image_editing(on);
    }

    /// The attachment `id` for the image editor. `None` when it is gone.
    pub fn image_to_edit(&self, id: u64) -> Option<EditSource> {
        self.editor.edit_source(id)
    }

    /// The id of the attachment just added, if the image editor can open it.
    pub fn last_editable(&self) -> Option<u64> {
        self.editor.last_editable()
    }

    /// Applies the edits made to the attachment `id`. The task makes the edited file; the message
    /// can be sent before it ends. `None` when the attachment is gone.
    pub fn apply_image_edit(&mut self, id: u64, edit: Arc<Edit>) -> Option<Task<Message>> {
        let task = self.editor.apply_edit(id, edit)?.map(Message::Editor);
        self.drain();
        let draft = if std::mem::take(&mut self.text_edited) {
            self.draft_request = None;
            self.schedule_draft()
        } else {
            Task::none()
        };
        Some(Task::batch([task, draft]))
    }

    /// The core answered `request`: when it is the file in flight, the next file goes out.
    pub(super) fn attachment_answered(&mut self, request: &RequestId) {
        if self.attachment_in_flight.as_ref() == Some(request) {
            self.attachment_in_flight = None;
            self.send_next_attachment();
        }
    }

    /// Sends the next file waiting, unless the one sent before is not queued yet. The core
    /// queues a file once it is prepared, and files prepared at different speeds would otherwise
    /// reach the room out of order.
    pub(super) fn send_next_attachment(&mut self) {
        if self.attachment_in_flight.is_some() {
            return;
        }
        // An edited picture that is not ready holds the ones after it.
        if !matches!(self.attachment_waiting.front(), Some(WaitingFile::Ready(_))) {
            return;
        }
        let Some(WaitingFile::Ready(command)) = self.attachment_waiting.pop_front() else {
            return;
        };
        if let Command::Timeline(TimelineCmd::SendAttachment { request, .. }) = &command {
            self.attachment_in_flight = Some(*request);
        }
        self.outbox.push(command);
    }

    /// Whether a split message still has parts or held attachments to send.
    pub(super) fn split_in_progress(&self) -> bool {
        !self.parts_waiting.is_empty()
            || self.part_in_flight.is_some()
            || self.deferred_attachments.is_some()
    }

    /// Sends the next split part waiting, unless the part sent before is not queued yet. When no
    /// part is left, the attachments held until the parts are out go.
    pub(super) fn send_next_part(&mut self) {
        if self.part_in_flight.is_some() {
            return;
        }
        let Some(command) = self.parts_waiting.pop_front() else {
            if let Some((room, attachments, reply_to, thread)) = self.deferred_attachments.take() {
                let files = attachments
                    .into_iter()
                    .map(HeldAttachment::into_attachment)
                    .collect();
                self.send_attachments(&room, files, reply_to, thread);
            }
            return;
        };
        if let Command::Timeline(cmd) = &command
            && let Some((request, body)) = Self::timeline_part(cmd)
        {
            self.part_in_flight = Some(PendingPart {
                request,
                body: body.to_owned(),
            });
            self.part_tasks.push(Task::perform(
                async move {
                    tokio::time::sleep(PART_TIMEOUT).await;
                    request
                },
                Message::PartTimeout,
            ));
        }
        self.outbox.push(command);
    }

    /// The core queued `request`: when it is the part in flight, the next part goes out.
    pub(super) fn part_queued(&mut self, request: &RequestId) {
        if self
            .part_in_flight
            .as_ref()
            .is_some_and(|part| &part.request == request)
        {
            self.part_in_flight = None;
            self.send_next_part();
        }
    }

    /// The core refused or timed out `request`: stops the remaining parts, tells the user and puts
    /// the unsent text (and any held attachments) back in the composer. Returns whether `request`
    /// was the part in flight.
    pub(super) fn part_failed(&mut self, request: &RequestId) -> bool {
        let Some(pending) = self.part_in_flight.take_if(|part| &part.request == request) else {
            return false;
        };
        let mut unsent = pending.body;
        for command in self.parts_waiting.drain(..) {
            if let Command::Timeline(cmd) = &command
                && let Some((_, body)) = Self::timeline_part(cmd)
            {
                if !unsent.is_empty() {
                    unsent.push_str("\n\n");
                }
                unsent.push_str(body);
            }
        }
        self.part_tasks.clear();
        if let Some((_, attachments, _, _)) = self.deferred_attachments.take() {
            let restore = self.editor.restore_attachments(attachments);
            self.text_edited = self.room.is_some();
            self.part_tasks.push(restore);
        }
        if !unsent.is_empty() {
            let text = if self.editor.text().trim().is_empty() {
                unsent
            } else {
                let mut current = self.editor.text();
                current.push_str("\n\n");
                current.push_str(&unsent);
                current
            };
            self.editor.set_text(&text);
            self.text_replaced();
            self.recheck_spelling();
            self.answer_autocomplete();
            self.text_changed();
        }
        self.intents
            .push(Intent::Notify(t!("w11-split-send-failed")));
        true
    }

    /// The command that sends `body` in the current mode: an edit, a reply, or a new text. In a
    /// thread, a reply or a new text goes into the thread. An edit has no kind: its text is sent
    /// as typed.
    pub(super) fn message(
        &self,
        room: RoomId,
        body: String,
        format: TextFormat,
        kind: TextKind,
        emoticons: Vec<Emoticon>,
        mentions_room: bool,
    ) -> TimelineCmd {
        self.message_in_mode(
            room,
            body,
            format,
            kind,
            emoticons,
            mentions_room,
            (&self.mode, &self.thread),
        )
    }

    /// The command that sends `body` in `mode` and `thread` (see [`State::message`]).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn message_in_mode(
        &self,
        room: RoomId,
        body: String,
        format: TextFormat,
        kind: TextKind,
        emoticons: Vec<Emoticon>,
        mentions_room: bool,
        target: (&Mode, &Option<EventId>),
    ) -> TimelineCmd {
        let request = RequestId::next();
        let (mode, thread) = target;
        match (mode, thread) {
            (Mode::Edit { key }, _) => TimelineCmd::Edit {
                request,
                room,
                key: key.clone(),
                body,
                format,
            },
            (Mode::Reply { event, .. }, Some(root)) => TimelineCmd::SendThreadText {
                request,
                room,
                root: root.clone(),
                body,
                format,
                kind,
                in_reply_to: Some(event.clone()),
                emoticons,
            },
            (Mode::Reply { event, .. }, None) => TimelineCmd::Reply {
                request,
                room,
                to: event.clone(),
                body,
                format,
                kind,
            },
            (Mode::Normal, Some(root)) => TimelineCmd::SendThreadText {
                request,
                room,
                root: root.clone(),
                body,
                format,
                kind,
                in_reply_to: None,
                emoticons,
            },
            (Mode::Normal, None) => TimelineCmd::SendText {
                request,
                room,
                body,
                format,
                kind,
                emoticons,
                mentions_room,
            },
        }
    }

    /// The request and text of a timeline command a split part can be, `None` for the others.
    pub(super) fn timeline_part(cmd: &TimelineCmd) -> Option<(RequestId, &str)> {
        match cmd {
            TimelineCmd::SendText { request, body, .. }
            | TimelineCmd::Reply { request, body, .. }
            | TimelineCmd::SendThreadText { request, body, .. } => Some((*request, body)),
            _ => None,
        }
    }

    /// Tells the room the user is typing on each change of a non-empty text (the core keeps
    /// one notice alive and ignores the repeats), and that they stopped when it empties. Nothing
    /// is sent for typing while the typing notifications are off.
    pub(super) fn text_changed(&mut self) {
        self.text_revision = self.text_revision.wrapping_add(1);
        self.command_error = None;
        self.recheck_spelling();
        self.update_split_preview();
        if self.room.is_none() {
            return;
        }
        // The draft is saved once the text stops changing (see [`State::schedule_draft`]).
        self.text_edited = true;
        if self.editor.is_empty() {
            self.stop_typing();
        } else if self.prefs.send_typing_notifications {
            self.typing = true;
            self.push_typing(true);
        }
    }

    /// Tells the room the user stopped typing, if it was told they started.
    pub(super) fn stop_typing(&mut self) {
        if std::mem::take(&mut self.typing) {
            self.push_typing(false);
        }
    }

    pub(super) fn push_typing(&mut self, typing: bool) {
        if let Some(room) = self.room.clone() {
            self.outbox
                .push(Command::Timeline(TimelineCmd::SetTyping { room, typing }));
        }
    }

    /// Leaves the reply or the edit, for Escape: the editor gets the focus back, since the key
    /// press took it. `None` when the composer writes a new message, or while one of its popovers
    /// is open (Escape closes that first).
    pub fn leave_mode(&mut self) -> Option<Task<Message>> {
        let popover = self.picker.is_some()
            || self.autocomplete.is_open()
            || self.spelling_popup.is_some()
            || self.external_popup.is_some();
        if popover {
            return None;
        }
        if matches!(self.mode, Mode::Normal) {
            // Nothing to leave but the attached files: Escape drops them, as Element does. The text
            // stays, and the stored draft drops the files too.
            if self.editor.attachments().is_empty() {
                return None;
            }
            self.editor.clear_attachments();
            self.draft_request = None;
            return Some(Task::batch([self.focus_editor(), self.schedule_draft()]));
        }
        self.cancel_mode();
        Some(self.focus_editor())
    }

    /// Leaves the reply or the edit. An edit also drops its text: the draft was the edit.
    pub(super) fn cancel_mode(&mut self) {
        let editing = matches!(self.mode, Mode::Edit { .. });
        self.mode = Mode::Normal;
        self.command_error = None;
        if editing {
            self.clear_pills();
            self.editor.set_text("");
            self.text_replaced();
            self.recheck_spelling();
            self.stop_typing();
        }
        self.settle_format();
        self.update_split_preview();
    }
}
