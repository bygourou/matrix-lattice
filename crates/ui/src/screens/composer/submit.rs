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
        // A line starting with `/` is a command, except in an edit (its text is sent as typed) or
        // when the user sends an unknown command as a message.
        let parsed = match self.mode {
            Mode::Edit { .. } => None,
            _ if self.send_unparsed => None,
            // Rich mode sends HTML, but what the user typed is the plain text of the editor: a
            // command is read from that, as in the plain editor.
            _ if self.editor.is_rich() => {
                commands::parse(&self.editor.plain_text(), &room, TextFormat::Plain)
            }
            // Other HTML is never a command.
            _ if format == TextFormat::Html => None,
            _ => commands::parse(&text, &room, format),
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
        if !body.is_empty() {
            let emoticons = self.emoticons_in(&body);
            let mentions_room = self.editor.mentions_room();
            let command = self.message(room.clone(), body, format, kind, emoticons, mentions_room);
            self.outbox.push(Command::Timeline(command));
        }
        if !attachments.is_empty() {
            if self.thread.is_some() {
                self.intents
                    .push(Intent::Notify(t!("w6-composer-thread-no-files")));
            } else {
                self.send_attachments(&room, attachments, reply_to);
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
    ) {
        for attachment in attachments {
            let Attachment { name, mime, data } = attachment;
            let bytes = Arc::try_unwrap(data).unwrap_or_else(|arc| (*arc).clone());
            let request = RequestId::next();
            self.attachment_requests.insert(request, name.clone());
            // The error notice names the file as the user picked it, so only the sent name changes.
            let (sent_name, bytes) = if self.anonymise_uploads {
                extras::upload_mods::anonymise(&name, &mime, bytes)
            } else {
                (name, bytes)
            };
            self.attachment_waiting
                .push_back(Command::Timeline(TimelineCmd::SendAttachment {
                    request,
                    room: room.clone(),
                    name: sent_name,
                    mime,
                    bytes,
                    caption: None,
                    in_reply_to: in_reply_to.take(),
                }));
        }
        self.send_next_attachment();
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
        let Some(command) = self.attachment_waiting.pop_front() else {
            return;
        };
        if let Command::Timeline(TimelineCmd::SendAttachment { request, .. }) = &command {
            self.attachment_in_flight = Some(*request);
        }
        self.outbox.push(command);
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
        let request = RequestId::next();
        match (&self.mode, &self.thread) {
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

    /// Tells the room the user is typing on each change of a non-empty text (the core keeps
    /// one notice alive and ignores the repeats), and that they stopped when it empties. Nothing
    /// is sent for typing while the typing notifications are off.
    pub(super) fn text_changed(&mut self) {
        self.text_revision = self.text_revision.wrapping_add(1);
        self.command_error = None;
        self.recheck_spelling();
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
    }
}
