use super::*;

impl State {
    /// Queues the save of the draft of the open (room, thread) pair: its text and its files, as a
    /// new message or as a reply. A new message with neither text nor files clears the stored
    /// draft. An edit saves nothing: its text is not a draft.
    pub(super) fn save_draft(&mut self) {
        let Some(room) = self.room.clone() else {
            return;
        };
        // Not filled yet, nor changed by the user: the stored draft is the right one, whether a
        // reply was started meanwhile or not.
        if self.draft_request.is_some() && self.editor.is_empty() {
            // The files a tab gave back are in it, but over the limit: the user is told.
            let _ = self.draft_files();
            return;
        }
        // In rich mode the draft keeps the plain text and the HTML, so that it reopens as rich text.
        let (text, html) = if self.editor.is_rich() {
            (self.editor.plain_text(), self.editor.rich_html())
        } else {
            (self.editor.text(), None)
        };
        let kind = match &self.mode {
            Mode::Edit { .. } => return,
            Mode::Normal => DraftKind::NewMessage,
            Mode::Reply { event, .. } => DraftKind::Reply(event.clone()),
        };
        let attachments = self.draft_files();
        let draft = match kind {
            DraftKind::NewMessage if text.is_empty() && attachments.is_empty() => None,
            kind => Some(Draft {
                text,
                html,
                kind,
                attachments,
            }),
        };
        self.outbox.push(Command::Timeline(TimelineCmd::SaveDraft {
            room,
            thread: self.thread.clone(),
            draft,
        }));
    }

    /// The files the draft of the open pair keeps: the attachments of the composer. Over
    /// [`DRAFT_FILES_MAX_BYTES`] in all, none are kept (the text is): the user is told once per
    /// composer.
    pub(super) fn draft_files(&mut self) -> Vec<DraftFile> {
        let mut attachments = self.editor.attachments();
        // A picture whose edit is not done has no bytes; it is saved once it has.
        attachments.retain(|attachment| attachment.size() > 0);
        let total: usize = attachments.iter().map(Attachment::size).sum();
        if total > DRAFT_FILES_MAX_BYTES {
            if !self.draft_files_notified {
                self.draft_files_notified = true;
                self.intents
                    .push(Intent::Notify(t!("w11-draft-files-too-big")));
            }
            return Vec::new();
        }
        attachments
            .into_iter()
            .map(|attachment| DraftFile {
                name: attachment.name,
                mime: attachment.mime,
                data: attachment.data.to_vec(),
            })
            .collect()
    }

    /// Queues the save of the open draft now, without the debounce. The app calls it before it
    /// quits (see `App::flush_drafts`).
    pub fn save_now(&mut self) {
        self.save_draft();
    }

    /// Makes the draft saves already scheduled stale: they must not save the text of a pair or a
    /// message the composer moved on from.
    pub(super) fn invalidate_draft_ticks(&mut self) {
        self.draft_generation = self.draft_generation.wrapping_add(1);
    }

    /// Schedules the save of the draft after [`DRAFT_DEBOUNCE`] of unchanged text. The tick
    /// carries a new generation: an earlier tick, or one of a switch or a send, saves nothing.
    pub(super) fn schedule_draft(&mut self) -> Task<Message> {
        self.invalidate_draft_ticks();
        let generation = self.draft_generation;
        // The sleep is built inside the future so that it only needs a runtime when polled.
        Task::perform(
            async move {
                tokio::time::sleep(DRAFT_DEBOUNCE).await;
                generation
            },
            Message::DraftTick,
        )
    }

    /// Asks the core for the draft of the open (room, thread) pair, and awaits its answer. Without
    /// a room there is nothing to load.
    pub(super) fn load_draft(&mut self) {
        let Some(room) = self.room.clone() else {
            self.draft_request = None;
            return;
        };
        let request = RequestId::next();
        self.draft_request = Some(request);
        self.outbox.push(Command::Timeline(TimelineCmd::LoadDraft {
            request,
            room,
            thread: self.thread.clone(),
        }));
    }

    /// An edit starts, in place of what the composer holds: that is stored now. A draft still
    /// loading is stored already.
    pub(super) fn draft_before_edit(&mut self) {
        if matches!(self.mode, Mode::Edit { .. }) {
            return;
        }
        let loading = self.draft_request.is_some();
        self.draft_waits = loading || !self.editor.is_empty() || self.mode != Mode::Normal;
        self.save_draft();
        self.invalidate_draft_ticks();
        self.forget_load();
    }

    /// An edit ended: the draft it took the place of comes back.
    pub(super) fn draft_after_edit(&mut self) {
        if std::mem::take(&mut self.draft_waits) {
            self.load_draft();
            // The files added to an edit that is cancelled stay, and the draft joins them.
            self.save_after_load = !self.editor.attachments().is_empty();
        }
    }

    /// Forgets the draft load still in flight and all that waits for it.
    pub(super) fn forget_load(&mut self) {
        self.draft_request = None;
        self.pending_reply = None;
        self.parked_reply = None;
        self.parked_files = false;
        self.save_after_load = false;
    }

    /// Forgets the draft load still in flight, if any: its answer fills nothing. The reply a tab
    /// came back to does not wait for it any more.
    pub(super) fn cancel_load(&mut self) {
        self.draft_request = None;
        self.parked_files = false;
        self.save_after_load = false;
        if let Some(reply) = self.parked_reply.take()
            && self.mode == Mode::Normal
        {
            self.mode = reply;
        }
    }

    /// Applies the answer to a draft load. The text and the files fill the composer only while it
    /// still shows that pair, it has no text and no edit is in progress. A reply draft keeps its reply
    /// as pending, unless the user started another one meanwhile. Any other answer just ends the
    /// wait. The task decodes the thumbnails of the files restored.
    pub(super) fn draft_loaded(
        &mut self,
        request: RequestId,
        room: &RoomId,
        thread: &Option<EventId>,
        draft: Option<&Draft>,
    ) -> Task<Message> {
        if self.draft_request != Some(request) {
            return Task::none();
        }
        self.draft_request = None;
        // The reply started meanwhile, else the one of the tab.
        if let Some(reply) = self.parked_reply.take()
            && self.mode == Mode::Normal
        {
            self.mode = reply;
        }
        let parked_files = std::mem::take(&mut self.parked_files);
        // Saved by the update this ends.
        self.text_edited |= std::mem::take(&mut self.save_after_load);
        let Some(draft) = draft else {
            return Task::none();
        };
        let shown = self.room.as_ref() == Some(room) && self.thread == *thread;
        if !shown || !self.editor.is_empty() || matches!(self.mode, Mode::Edit { .. }) {
            return Task::none();
        }
        self.clear_pills();
        // The draft decides the mode: a draft with HTML reopens as rich text, any other in plain
        // text (Markdown). Invalid HTML gives the plain text, as a draft without HTML does.
        self.editor.set_rich(draft.html.is_some());
        let restored = match draft.html.as_deref() {
            Some(html) => self.editor.set_rich_html(html).is_ok(),
            None => false,
        };
        if !restored {
            self.editor.set_rich(false);
            self.editor.set_text(&draft.text);
        }
        self.emoticons_from_text();
        self.text_replaced();
        self.recheck_spelling();
        self.answer_autocomplete();
        // With a reply already there, its message need not be loaded: the banner is known.
        if let DraftKind::Reply(event) = &draft.kind
            && self.mode == Mode::Normal
        {
            self.pending_reply = Some(event.clone());
        }
        if parked_files {
            return Task::none();
        }
        let tasks = draft
            .attachments
            .iter()
            .map(|file| {
                let attachment =
                    Attachment::new(file.name.as_str(), file.mime.as_str(), file.data.clone());
                self.add_attachment(attachment)
            })
            .collect::<Vec<_>>();
        Task::batch(tasks)
    }
}
