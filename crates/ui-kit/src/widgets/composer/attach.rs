use super::edits::Edited;
use super::*;

/// An attachment set aside with its file and its edit state, to be put back in a composer later.
/// The room composer keeps it opaque.
#[derive(Clone)]
pub struct HeldAttachment(Chip);

impl HeldAttachment {
    /// The file as the composer holds it now.
    pub fn attachment(&self) -> &Attachment {
        &self.0.attachment
    }

    /// The file, once the held attachments are sent.
    pub fn into_attachment(self) -> Attachment {
        let HeldAttachment(chip) = self;
        chip.attachment
    }

    /// The ticket of the edited file it waits for, if any.
    pub fn waiting(&self) -> Option<EditTicket> {
        self.0.attachment.waiting
    }

    /// Whether the image editor changed it.
    pub fn is_edited(&self) -> bool {
        matches!(self.0.edited, Edited::Yes { .. })
    }

    /// Replaces the waiting file with the rendered one, keeping the original and the edit so
    /// the picture can be edited again or put back in the composer.
    pub fn set_rendered(&mut self, attachment: Attachment) {
        self.0.thumbnail = None;
        self.0.thumbnail_generation = self.0.thumbnail_generation.wrapping_add(1);
        self.0.set_file(attachment);
    }

    /// The edited file it waits for could not be made. It stays without a file, as in a composer:
    /// the user makes the edit again, or removes it.
    pub fn set_failed(&mut self) {
        self.0.thumbnail_generation = self.0.thumbnail_generation.wrapping_add(1);
        self.0.attachment.waiting = None;
        if let Edited::Yes { failed, .. } = &mut self.0.edited {
            *failed = true;
        }
    }

    /// Whether the edited file it waits for, of `size` bytes, takes at most `spare` more memory than
    /// what [`Self::bytes`] counted for it.
    pub fn has_room_for(&self, size: usize, spare: usize) -> bool {
        // Counted as the original twice: the file to come and the original itself.
        size <= (self.bytes() / 2).saturating_add(spare)
    }

    /// The memory it holds, in bytes: its file, and the picture an edited one was made from. One
    /// still being made counts as big as that picture.
    pub fn bytes(&self) -> usize {
        let original = match &self.0.edited {
            Edited::Yes { original, .. } => original.size(),
            Edited::No => 0,
        };
        let file = match self.waiting() {
            Some(_) => original,
            None => self.0.attachment.size(),
        };
        original.saturating_add(file)
    }
}

impl State {
    /// The attachments, oldest first. Cloning them shares the bytes.
    pub fn attachments(&self) -> Vec<Attachment> {
        self.attachments
            .iter()
            .map(|chip| chip.attachment.clone())
            .collect()
    }

    /// Adds an attachment. For an image in the limit, the returned [`Task`] decodes its
    /// thumbnail on the blocking pool and answers with [`Message::ThumbnailReady`]: the app
    /// runs it (by returning it from its update). Until then the chip shows a generic icon.
    /// Other attachments return [`Task::none`].
    ///
    /// Errors: [`AttachError::Disabled`] while disabled; empty; larger than
    /// [`MAX_ATTACHMENT_BYTES`]; the message already has [`MAX_ATTACHMENTS`]; the total would
    /// pass [`MAX_TOTAL_BYTES`]. The same file added twice is kept twice and sent twice.
    pub fn add_attachment(&mut self, attachment: Attachment) -> Result<Task<Message>, AttachError> {
        self.check(&attachment)?;
        let id = self.next_id();
        let task = thumbnail_task(id, 0, &attachment);
        self.attachments.push(Chip::new(id, attachment));
        Ok(task)
    }

    /// Adds an attachment with its thumbnail already decoded, with no task. For fixtures and
    /// previews, which have no runtime to run the decode. The app uses
    /// [`State::add_attachment`].
    ///
    /// Errors: the same as [`State::add_attachment`].
    pub fn with_thumbnail(
        &mut self,
        attachment: Attachment,
        thumbnail: Handle,
    ) -> Result<(), AttachError> {
        self.check(&attachment)?;
        let id = self.next_id();
        let mut chip = Chip::new(id, attachment);
        chip.thumbnail = Some(thumbnail);
        self.attachments.push(chip);
        Ok(())
    }

    /// Removes the attachment at `index` and returns it, or `None` when there is none there.
    pub fn remove_attachment(&mut self, index: usize) -> Option<Attachment> {
        (index < self.attachments.len()).then(|| self.attachments.remove(index).attachment)
    }

    /// Removes every attachment. The text stays.
    pub fn clear_attachments(&mut self) {
        self.attachments.clear();
    }

    /// The attachments held now, with their edit state, to put back after a failed split send.
    pub fn held_attachments(&self) -> Vec<HeldAttachment> {
        self.attachments
            .iter()
            .cloned()
            .map(HeldAttachment)
            .collect()
    }

    /// Puts back attachments taken with [`State::held_attachments`] as they were, without
    /// validating them again: a picture that is still being edited has no bytes yet and waits
    /// for its ticket. Returns the tasks that decode the thumbnails of restored files without
    /// one.
    pub fn restore_attachments(&mut self, held: Vec<HeldAttachment>) -> Task<Message> {
        let mut tasks = Vec::new();
        for HeldAttachment(chip) in held {
            if chip.thumbnail.is_none() && chip.attachment.waiting.is_none() {
                tasks.push(thumbnail_task(
                    chip.id,
                    chip.thumbnail_generation,
                    &chip.attachment,
                ));
            }
            self.attachments.push(chip);
        }
        if tasks.is_empty() {
            Task::none()
        } else {
            Task::batch(tasks)
        }
    }

    /// Sets the decorations of `source`, replacing its previous ones; an empty list clears it.
    /// The ranges are byte ranges of the text, on character boundaries and inside the text, with
    /// ids unique within the source, at most [`MAX_DECORATIONS`] per source. On error nothing
    /// changes. Decorations of other sources are kept. The replaced decorations are not kept in
    /// the undo history: undo does not bring them back.
    pub fn set_decorations(
        &mut self,
        source: &'static str,
        items: Vec<Decoration>,
    ) -> Result<(), DecorationError> {
        let text = self.text();
        self.decorations.set(source, items, &text)
    }

    /// Removes the decorations of `source`.
    pub fn clear_decorations(&mut self, source: &'static str) {
        self.decorations.clear(source);
    }

    /// The decorations of `source`, in the order they were set.
    pub fn decorations(&self, source: &str) -> &[Decoration] {
        self.decorations.of(source)
    }

    /// Adds an attachment that came in as a message. A refusal is logged and reported to the
    /// app through the outbox.
    pub(super) fn attach(&mut self, attachment: Attachment) -> Task<Message> {
        match self.add_attachment(attachment) {
            Ok(task) => task,
            Err(err) => {
                tracing::warn!(%err, "attachment refused");
                self.outbox.push(Out::AttachmentRejected(err));
                Task::none()
            }
        }
    }

    /// Gives the decoded thumbnail to attachment `id`, when it is still the file `generation`
    /// of it. An id that is gone or another file is ignored.
    pub(super) fn set_thumbnail(&mut self, id: u64, generation: u64, thumbnail: Option<Handle>) {
        if let Some(chip) = self
            .attachments
            .iter_mut()
            .find(|chip| chip.id == id && chip.thumbnail_generation == generation)
        {
            chip.thumbnail = thumbnail;
        }
    }

    /// Whether `attachment` can be added now, and why not.
    fn check(&self, attachment: &Attachment) -> Result<(), AttachError> {
        if !self.enabled {
            return Err(AttachError::Disabled);
        }
        if self.attachments.len() >= MAX_ATTACHMENTS {
            return Err(AttachError::TooMany {
                max: MAX_ATTACHMENTS,
            });
        }
        validate(attachment)?;
        let total = self
            .attachments
            .iter()
            .fold(attachment.size(), |sum, chip| {
                sum.saturating_add(chip.attachment.size())
            });
        if total > MAX_TOTAL_BYTES {
            return Err(AttachError::TotalTooLarge {
                max: MAX_TOTAL_BYTES,
            });
        }
        Ok(())
    }

    fn next_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        id
    }

    /// The text, when decorations exist and must follow the next change; `None` otherwise, so
    /// typing copies nothing.
    pub(super) fn text_if_decorated(&self) -> Option<String> {
        (!self.decorations.is_empty()).then(|| self.text())
    }

    /// Moves the decorations across the edit made at `cursor`, from `old` to the text now.
    pub(super) fn follow_decorations(&mut self, old: Option<String>, cursor: Cursor, edit: &Edit) {
        if let Some(old) = old {
            let new = self.text();
            self.remap_for_edit(&old, cursor, edit, &new);
        }
    }

    /// Moves the decorations across an edit made at `cursor`, from `old` to `new`. The change is
    /// taken from the edit; the texts are compared only when the edit does not explain them.
    pub(super) fn remap_for_edit(&mut self, old: &str, cursor: Cursor, edit: &Edit, new: &str) {
        if !self.decorations.is_empty() {
            let change =
                exact_change(old, cursor, edit, new).unwrap_or_else(|| change_between(old, new));
            self.decorations.remap(change);
        }
    }

    /// Moves the decorations across the one change from `old` to `new`, found by comparing the
    /// texts. Used where no edit is known: undo, redo and set_text.
    pub(super) fn remap_decorations(&mut self, old: &str, new: &str) {
        if !self.decorations.is_empty() {
            self.decorations.remap(change_between(old, new));
        }
    }
}
