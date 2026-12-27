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
            // But the draft still loading has the text: it must fill the composer first.
            Out::AttachmentsChanged if self.draft_request.is_some() => self.save_after_load = true,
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
        let mut parts = VecDeque::new();
        if !body.is_empty() {
            let split = self
                .split
                .filter(|_| !matches!(self.mode, Mode::Edit { .. }));
            let rich_html = format == TextFormat::Html && self.editor.is_rich();
            let html_fallback = format == TextFormat::Html && !rich_html;
            let split = split.and_then(|settings| {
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
            if let Some((texts, keep_formatting)) = split {
                let mentions = self.editor.mentions_room();
                for (index, part) in texts.into_iter().enumerate() {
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
                    parts.push_back(Command::Timeline(command));
                }
            } else {
                let emoticons = self.emoticons_in(&body);
                let mentions_room = self.editor.mentions_room();
                let command =
                    self.message(room.clone(), body, format, kind, emoticons, mentions_room);
                if let Some(request) = Self::text_request(&command) {
                    self.sent_texts.insert(
                        request,
                        SentText {
                            room: room.clone(),
                            thread: self.thread.clone(),
                            // As typed: with its command, before the send-time steps.
                            text: self.editor.plain_text(),
                            edit: matches!(self.mode, Mode::Edit { .. }),
                        },
                    );
                }
                self.outbox.push(Command::Timeline(command));
            }
        }
        if !parts.is_empty() {
            self.splits.push(SplitSend {
                room: room.clone(),
                thread: self.thread.clone(),
                waiting: parts,
                in_flight: None,
                files: self.editor.held_attachments(),
                reply_to,
            });
            self.send_next_part(self.splits.len() - 1);
        } else if !attachments.is_empty() {
            self.send_attachments(&room, attachments, reply_to, self.thread.clone());
        }
        if sends && self.thread.is_none() && self.prefs.scroll_to_bottom_on_send {
            self.intents.push(Intent::Sent);
        }
        // The message replaces the draft it was written in. An edit never had one.
        let editing = matches!(self.mode, Mode::Edit { .. });
        if !editing {
            self.outbox.push(Command::Timeline(TimelineCmd::SaveDraft {
                room,
                thread: self.thread.clone(),
                draft: None,
            }));
            // The draft still loading, or the reply it was for, must not come back over it.
            self.forget_load();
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
        if editing {
            self.draft_after_edit();
        }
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
        // Held behind the parts of a split message, or left over from one that failed.
        let split = self.splits.iter_mut().map(|split| &mut split.files);
        let unsent = self.unsent.iter_mut().map(|unsent| &mut unsent.files);
        let held = split.chain(unsent).find_map(|files| {
            let at = files
                .iter()
                .position(|file| file.waiting() == Some(ticket))?;
            Some((files, at))
        });
        if let Some((files, at)) = held {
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
            self.intents.push(Intent::EditDone(ticket, attachment));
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

    /// Whether a picture attached in the composer has an edit that is not done: it runs, or failed.
    pub(super) fn unfinished_edit(&self) -> bool {
        // Any other attachment has bytes: an empty file is refused.
        let unfinished =
            |attachment: &Attachment| attachment.size() == 0 || attachment.waiting.is_some();
        self.editor.attachments().iter().any(unfinished)
    }

    /// Queues all that was sent and is not out yet, each without waiting for the one before: the
    /// account is being left, and nothing it answers is followed any more. Only a picture whose
    /// edit still runs stays behind (see [`State::drop_unsent`]).
    pub fn send_all_waiting(&mut self) {
        for split in std::mem::take(&mut self.splits) {
            // Each part is a text of its own from now on (see [`State::take_unanswered`]).
            let waiting = split.waiting.iter().filter_map(|command| match command {
                Command::Timeline(cmd) => Self::timeline_part(cmd),
                _ => None,
            });
            let waiting = waiting.map(|(request, body)| (request, body.to_owned()));
            let in_flight = split.in_flight.map(|part| (part.request, part.body));
            for (request, text) in in_flight.into_iter().chain(waiting) {
                self.sent_texts.insert(
                    request,
                    SentText {
                        room: split.room.clone(),
                        thread: split.thread.clone(),
                        text,
                        edit: false,
                    },
                );
            }
            self.outbox.extend(split.waiting);
            let files = split.files.into_iter();
            let files = files.map(HeldAttachment::into_attachment).collect();
            self.send_attachments(&split.room, files, split.reply_to, split.thread);
        }
        for file in std::mem::take(&mut self.attachment_waiting) {
            match file {
                WaitingFile::Ready(command) => self.outbox.push(command),
                WaitingFile::Rendering(_) => self.attachment_waiting.push_back(file),
            }
        }
    }

    /// The session ended: what is not given to the core yet is dropped. It would go out from the
    /// next account.
    pub(super) fn drop_unsent(&mut self) {
        self.attachment_in_flight = None;
        self.attachment_requests.clear();
        let held = |files: &Vec<HeldAttachment>| !files.is_empty();
        let files = !self.attachment_waiting.is_empty()
            || self.splits.iter().any(|split| held(&split.files))
            || self.unsent.iter().any(|unsent| held(&unsent.files));
        self.attachment_waiting.clear();
        self.splits.clear();
        self.sent_texts.clear();
        self.unsent.clear();
        if files {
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
            self.cancel_load();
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

    /// Whether a split message written in the open room or thread is still being sent.
    pub(super) fn split_in_progress(&self) -> bool {
        self.splits
            .iter()
            .any(|split| Some(&split.room) == self.room.as_ref() && split.thread == self.thread)
    }

    /// Sends the next part of a split message, unless the part sent before is not queued yet. When
    /// no part is left, its files go.
    pub(super) fn send_next_part(&mut self, at: usize) {
        let Some(split) = self
            .splits
            .get_mut(at)
            .filter(|split| split.in_flight.is_none())
        else {
            return;
        };
        let Some(command) = split.waiting.pop_front() else {
            let split = self.splits.remove(at);
            let files = split.files.into_iter();
            let files = files.map(HeldAttachment::into_attachment).collect();
            self.send_attachments(&split.room, files, split.reply_to, split.thread);
            return;
        };
        if let Command::Timeline(cmd) = &command
            && let Some((request, body)) = Self::timeline_part(cmd)
        {
            split.in_flight = Some(PendingPart {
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

    /// The split message whose part `request` is in flight.
    fn split_of(&self, request: &RequestId) -> Option<usize> {
        self.splits.iter().position(|split| {
            split
                .in_flight
                .as_ref()
                .is_some_and(|part| &part.request == request)
        })
    }

    /// The core queued `request`: when it is a part in flight, the next part goes out.
    pub(super) fn part_queued(&mut self, request: &RequestId) {
        if let Some(at) = self.split_of(request) {
            self.splits[at].in_flight = None;
            self.send_next_part(at);
        }
    }

    /// The core refused or timed out `request`: stops the remaining parts of its message and tells
    /// the user. The unsent text and the held files go back to the composer (see
    /// [`State::place_unsent`]). When it shows another room or thread, the text goes to the stored
    /// draft too, so that it outlives the app.
    pub(super) fn part_failed(&mut self, request: &RequestId) {
        let Some(at) = self.split_of(request) else {
            return;
        };
        let split = self.splits.remove(at);
        let mut text = split.in_flight.map(|part| part.body).unwrap_or_default();
        for command in &split.waiting {
            if let Command::Timeline(cmd) = command
                && let Some((_, body)) = Self::timeline_part(cmd)
            {
                append_text(&mut text, body);
            }
        }
        self.give_back(split.room, split.thread, text, split.files);
        self.intents
            .push(Intent::Notify(t!("w11-split-send-failed")));
    }

    /// The core refused `request`: when it is a text sent in one piece or an edit, the user is told
    /// and the text goes back to the composer, as for a split message.
    pub(super) fn text_failed(&mut self, request: &RequestId) {
        let Some(sent) = self.sent_texts.remove(request) else {
            return;
        };
        self.give_back(sent.room, sent.thread, sent.text, Vec::new());
        self.intents.push(Intent::Notify(if sent.edit {
            t!("w11-composer-edit-refused")
        } else {
            t!("w11-composer-text-refused")
        }));
    }

    /// Keeps what a message did not send until it is back in the composer or in the stored draft.
    fn give_back(
        &mut self,
        room: RoomId,
        thread: Option<EventId>,
        text: String,
        files: Vec<HeldAttachment>,
    ) {
        // One per room and thread: two would each add to the same stored draft, and the second
        // would overwrite the first.
        let same = |unsent: &&mut Unsent| unsent.room == room && unsent.thread == thread;
        if let Some(unsent) = self.unsent.iter_mut().find(same) {
            append_text(&mut unsent.text, &text);
            unsent.files.extend(files);
        } else {
            self.unsent.push(Unsent {
                room,
                thread,
                text,
                files,
                load: None,
            });
        }
        self.load_for_unsent();
    }

    /// Loads the stored draft of each room or thread, but the one shown, where a text failed to go
    /// out: it is added there (see [`State::unsent_draft`]).
    pub(super) fn load_for_unsent(&mut self) {
        let (room, thread) = (&self.room, &self.thread);
        for unsent in &mut self.unsent {
            let shown = room.as_ref() == Some(&unsent.room) && *thread == unsent.thread;
            if shown || unsent.load.is_some() || unsent.text.is_empty() {
                continue;
            }
            let request = RequestId::next();
            unsent.load = Some(request);
            self.outbox.push(Command::Timeline(TimelineCmd::LoadDraft {
                request,
                room: unsent.room.clone(),
                thread: unsent.thread.clone(),
            }));
        }
    }

    /// Hands over what the core did not answer yet: the account is being left, and this does not see
    /// the answers of its core any more.
    pub fn take_unanswered(&mut self) -> Vec<Unanswered> {
        let texts = self.sent_texts.drain().map(|(request, sent)| Unanswered {
            request,
            what: Sent::Text {
                room: sent.room,
                thread: sent.thread,
                text: sent.text,
            },
        });
        let files = self.attachment_requests.drain();
        let files = files.map(|(request, name)| Unanswered {
            request,
            what: Sent::File(name),
        });
        texts.chain(files).collect()
    }

    /// Takes back a text that failed to go out from the account shown: it goes to the composer, or
    /// to the stored draft of its room or thread when another one is shown.
    pub fn take_back(&mut self, room: RoomId, thread: Option<EventId>, text: String) {
        self.give_back(room, thread, text, Vec::new());
    }

    /// Hands over the texts that wait for their stored draft: the account is being left, and this
    /// does not see the answers of its core any more.
    pub fn take_unsent_texts(&mut self) -> Vec<UnsentText> {
        let waiting = self.unsent.iter_mut().filter_map(|unsent| {
            Some(UnsentText {
                request: unsent.load.take()?,
                room: unsent.room.clone(),
                thread: unsent.thread.clone(),
                text: std::mem::take(&mut unsent.text),
            })
        });
        let texts = waiting.collect();
        self.unsent
            .retain(|unsent| !unsent.files.is_empty() || !unsent.text.is_empty());
        texts
    }

    /// Whether the composer is on this room and thread.
    fn shows(&self, room: &RoomId, thread: &Option<EventId>) -> bool {
        self.room.as_ref() == Some(room) && self.thread == *thread
    }

    /// The answer to the load of the stored draft a failed message is added to: `Some` with the
    /// draft, `None` when it could not be read. Returns whether `request` was such a load.
    pub(super) fn unsent_draft(
        &mut self,
        request: &RequestId,
        stored: Option<Option<&Draft>>,
    ) -> bool {
        let Some(at) = self
            .unsent
            .iter()
            .position(|unsent| unsent.load.as_ref() == Some(request))
        else {
            return false;
        };
        let unsent = &mut self.unsent[at];
        unsent.load = None;
        // Shown again meanwhile: it goes to the composer (see `place_unsent`).
        let shown = self.room.as_ref() == Some(&unsent.room) && self.thread == unsent.thread;
        let Some(stored) = stored.filter(|_| !shown) else {
            return true;
        };
        let text = std::mem::take(&mut unsent.text);
        self.outbox.push(Command::Timeline(TimelineCmd::SaveDraft {
            room: unsent.room.clone(),
            thread: unsent.thread.clone(),
            draft: Some(with_text(stored, &text)),
        }));
        if unsent.files.is_empty() {
            self.unsent.remove(at);
        }
        true
    }

    /// Puts back in the composer what failed to go out from the room and the thread it shows, after
    /// what is there. Waits for the draft still loading, and for the end of an edit: this is no
    /// part of it.
    pub(super) fn place_unsent(&mut self) {
        if self.draft_request.is_some() || matches!(self.mode, Mode::Edit { .. }) {
            return;
        }
        while let Some(at) = self
            .unsent
            .iter()
            .position(|unsent| unsent.load.is_none() && self.shows(&unsent.room, &unsent.thread))
        {
            let unsent = self.unsent.remove(at);
            if !unsent.files.is_empty() {
                let restore = self.editor.restore_attachments(unsent.files);
                self.part_tasks.push(restore.map(Message::Editor));
                self.text_edited = true;
            }
            if !unsent.text.is_empty() {
                let mut text = self.editor.text();
                if text.trim().is_empty() {
                    text.clear();
                }
                append_text(&mut text, &unsent.text);
                self.editor.set_text(&text);
                self.text_replaced();
                self.recheck_spelling();
                self.answer_autocomplete();
                self.text_changed();
            }
        }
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

    /// The request of a command that sends a text or an edit, `None` for the others.
    fn text_request(cmd: &TimelineCmd) -> Option<RequestId> {
        match cmd {
            TimelineCmd::Edit { request, .. } => Some(*request),
            cmd => Self::timeline_part(cmd).map(|(request, _)| request),
        }
    }

    /// Tells the room the user is typing on each change of a non-empty text (the core keeps
    /// one notice alive and ignores the repeats), and that they stopped when it empties. Nothing
    /// is sent for typing while the typing notifications are off.
    pub(super) fn text_changed(&mut self) {
        self.text_revision = self.text_revision.wrapping_add(1);
        self.command_error = None;
        self.edit_changed = matches!(self.mode, Mode::Edit { .. });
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
            self.cancel_load();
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
            self.draft_after_edit();
        }
        self.settle_format();
        self.update_split_preview();
    }
}

impl Unanswered {
    /// Whether `event` is the answer to this.
    pub fn answered_by(&self, event: &Event) -> bool {
        match event {
            Event::Timeline(
                TimelineEvt::Queued { request, .. } | TimelineEvt::Done { request },
            )
            | Event::Error {
                request: Some(request),
                ..
            } => *request == self.request,
            _ => false,
        }
    }

    /// What was sent.
    pub fn into_sent(self) -> Sent {
        self.what
    }
}

impl UnsentText {
    /// `text`, to add to the stored draft of `room` and `thread`, and the command that loads this.
    pub fn new(room: RoomId, thread: Option<EventId>, text: String) -> (Self, Command) {
        let request = RequestId::next();
        let load = Command::Timeline(TimelineCmd::LoadDraft {
            request,
            room: room.clone(),
            thread: thread.clone(),
        });
        let unsent = Self {
            request,
            room,
            thread,
            text,
        };
        (unsent, load)
    }

    /// Adds `text` when it goes to the same draft. Returns whether it does.
    pub fn joins(&mut self, room: &RoomId, thread: Option<&EventId>, text: &str) -> bool {
        let same = self.room == *room && self.thread.as_ref() == thread;
        if same {
            append_text(&mut self.text, text);
        }
        same
    }

    /// The room, the thread and the text.
    pub fn into_parts(self) -> (RoomId, Option<EventId>, String) {
        (self.room, self.thread, self.text)
    }

    /// Whether `event` is the answer this waits for.
    pub fn awaits(&self, event: &Event) -> bool {
        match event {
            Event::Timeline(TimelineEvt::Draft { request, .. })
            | Event::Error {
                request: Some(request),
                ..
            } => *request == self.request,
            _ => false,
        }
    }

    /// The command that stores the draft `event` answers with this text added. `None` when it could
    /// not be read: what is stored is not overwritten.
    pub fn added_to(self, event: &Event) -> Option<Command> {
        let Event::Timeline(TimelineEvt::Draft { draft, .. }) = event else {
            return None;
        };
        Some(Command::Timeline(TimelineCmd::SaveDraft {
            draft: Some(with_text(draft.as_ref(), &self.text)),
            room: self.room,
            thread: self.thread,
        }))
    }
}

/// The draft `stored` with `text` added at its end.
fn with_text(stored: Option<&Draft>, text: &str) -> Draft {
    let mut draft = stored.cloned().unwrap_or(Draft {
        text: String::new(),
        html: None,
        kind: DraftKind::NewMessage,
        attachments: Vec::new(),
    });
    if let Some(html) = draft.html.as_mut() {
        html.push_str(&format!("<p>{}</p>", html_text(text)));
    }
    append_text(&mut draft.text, text);
    draft
}

/// Adds `more` to `text`, as a paragraph of its own.
fn append_text(text: &mut String, more: &str) {
    if !text.is_empty() {
        text.push_str("\n\n");
    }
    text.push_str(more);
}
