//! What the composer was doing in a room, kept while another tab is shown (the Room tabs mod). The
//! text of a message or a reply is in the draft the core stores. The banner of a reply, an edit in
//! progress, which has no draft, and the files with what was done to them are kept here.

use super::*;

/// A reply or an edit in progress, and the files attached. No `Debug`: it holds what the user wrote.
pub struct Parked {
    mode: Mode,
    /// The text of an edit.
    edit: Option<EditText>,
    /// The files, oldest first: ready, waiting for their edit, or whose edit failed.
    files: Vec<HeldAttachment>,
    /// An edited picture came since: the stored draft does not have it.
    rendered: bool,
}

impl Parked {
    /// Whether dropping this loses something: what the stored draft does not hold.
    pub fn loses_work(&self) -> bool {
        let edit = self.edit.as_ref();
        let edit = edit.is_some_and(|edit| edit.changed || !self.files.is_empty());
        let sizes = self.files.iter().map(|file| file.attachment().size());
        edit || self.rendered
            // A picture whose edit is not done has no bytes.
            || sizes.clone().any(|size| size == 0)
            || sizes.sum::<usize>() > DRAFT_FILES_MAX_BYTES
    }

    /// The memory the files hold, in bytes.
    pub fn bytes(&self) -> usize {
        self.files
            .iter()
            .fold(0usize, |sum, file| sum.saturating_add(file.bytes()))
    }

    /// The edited picture of `ticket` is ready, or could not be made (`None`): it goes in its place
    /// among the files. Gives it back when it is not one of them. One that takes over `spare` bytes
    /// more than was counted for it is a failed edit: never the original in its place.
    pub fn edit_done(
        &mut self,
        ticket: EditTicket,
        attachment: Option<Attachment>,
        spare: usize,
    ) -> Result<(), Option<Attachment>> {
        let file = self
            .files
            .iter_mut()
            .find(|file| file.waiting() == Some(ticket));
        match (file, attachment) {
            (Some(file), Some(attachment)) if file.has_room_for(attachment.size(), spare) => {
                file.set_rendered(attachment);
                self.rendered = true;
            }
            (Some(file), _) => file.set_failed(),
            (None, attachment) => return Err(attachment),
        }
        Ok(())
    }
}

struct EditText {
    text: String,
    /// Its HTML, when it is edited as rich text.
    html: Option<String>,
    format: TextFormat,
    /// See [`State::edit_changed`].
    changed: bool,
}

impl State {
    /// The reply or the edit in progress and the files, to give back to [`State::unpark`] when the
    /// room is shown again. `None` for a new message without files. Files that hold more than
    /// `room_for` bytes in memory are left to the stored draft, as when a room is left.
    ///
    /// Called just before the composer leaves the room: that switch then tells the user nothing
    /// about files that are not lost.
    pub fn park(&mut self, room_for: usize) -> Option<Parked> {
        let edit = match &self.mode {
            Mode::Normal | Mode::Reply { .. } => None,
            Mode::Edit { .. } => Some(EditText {
                text: self.editor.plain_text(),
                html: self.editor.rich_html(),
                format: self.editor.format(),
                changed: self.edit_changed,
            }),
        };
        let mode = match &self.mode {
            // Left again before its draft came: the reply is still the one kept.
            Mode::Normal => self.parked_reply.clone().unwrap_or_default(),
            mode => mode.clone(),
        };
        let mut parked = Parked {
            mode,
            edit,
            files: self.editor.held_attachments(),
            rendered: false,
        };
        if parked.bytes() > room_for {
            parked.files.clear();
        } else {
            self.leaves_parked = true;
        }
        (parked.mode != Mode::Normal || !parked.files.is_empty()).then_some(parked)
    }

    /// Puts back what [`State::park`] kept, once the composer is on its room again. The task decodes
    /// the thumbnails of the files edited meanwhile.
    pub fn unpark(&mut self, parked: Parked) -> Task<Message> {
        if self.room.is_none() {
            return Task::none();
        }
        let has_files = !parked.files.is_empty();
        let thumbnails = self.editor.restore_attachments(parked.files);
        let Some(edit) = parked.edit else {
            // The text comes with the draft, which fills only a composer that does nothing yet.
            if self.draft_request.is_some() {
                self.parked_files = has_files;
                // The stored one has no picture whose edit ended meanwhile.
                self.save_after_load = has_files;
                self.parked_reply = Some(parked.mode).filter(|mode| *mode != Mode::Normal);
            } else {
                self.mode = parked.mode;
            }
            return thumbnails.map(Message::Editor);
        };
        self.forget_load();
        // The draft of the room comes after the edit.
        self.draft_waits = true;
        self.edit_changed = edit.changed;
        self.mode = parked.mode;
        self.clear_pills();
        self.editor.set_rich(edit.html.is_some());
        let restored = edit
            .html
            .as_deref()
            .is_some_and(|html| self.editor.set_rich_html(html).is_ok());
        if !restored {
            self.editor.set_rich(false);
            self.editor.set_text(&edit.text);
        }
        self.editor.set_format(edit.format);
        // The default format comes back when the edit ends.
        self.format_pending = true;
        self.text_replaced();
        self.recheck_spelling();
        thumbnails.map(Message::Editor)
    }
}
