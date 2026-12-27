//! The edits of the attached pictures (17.11). The image editor gives an [`Edit`]; the composer
//! makes the edited file from it on the blocking pool, and the attachment changes at once to one
//! that waits for that file ([`Attachment::waiting`]). From then on the original is only kept
//! beside it, to edit the picture again: nothing that is sent or saved can take it.
//!
//! The message may be submitted before the file is ready: whoever took the attachments waits for
//! [`Out::EditDone`].

use std::sync::atomic::{AtomicU64, Ordering};

use super::attachments::size_label;
use super::*;
use crate::image_edit::Edit as PictureEdit;
use crate::image_edit::codec::{self, Refusal, Rendered};

/// The tickets given, over all the composers: an answer cannot reach another one's file.
static TICKETS: AtomicU64 = AtomicU64::new(0);

/// What the image editor did to an attachment.
#[derive(Clone)]
pub(super) enum Edited {
    /// Nothing: the attachment is the file as it was picked.
    No,
    /// Something: the attachment is the edited file, or waits for it.
    Yes {
        /// The file as it was picked. Never sent nor saved: it is there to be edited again.
        original: Attachment,
        /// What was done to it.
        edit: Arc<PictureEdit>,
        /// Whether the edited file could not be made. The attachment then has no bytes.
        failed: bool,
    },
}

/// What the image editor opens: a picture as it was picked, and what was done to it so far.
#[derive(Clone, Debug)]
pub struct EditSource {
    /// The picture.
    pub original: Attachment,
    /// The edits made so far.
    pub edit: Arc<PictureEdit>,
}

impl State {
    /// Shows or hides the Edit buttons of the pictures (the Image editor mod is on or off).
    pub fn set_image_editing(&mut self, on: bool) {
        self.image_editing = on;
    }

    /// The id of the last attachment, if it is a picture the image editor opens.
    pub fn last_editable(&self) -> Option<u64> {
        let chip = self.attachments.last()?;
        (self.image_editing && chip.can_edit()).then_some(chip.id)
    }

    /// What the image editor opens for the attachment `id`: `None` when it is gone, or is no
    /// picture that can be edited.
    pub fn edit_source(&self, id: u64) -> Option<EditSource> {
        let chip = self.attachments.iter().find(|chip| chip.id == id)?;
        if !chip.can_edit() {
            return None;
        }
        Some(match &chip.edited {
            Edited::No => EditSource {
                original: chip.attachment.clone(),
                edit: Arc::default(),
            },
            Edited::Yes { original, edit, .. } => EditSource {
                original: original.clone(),
                edit: Arc::clone(edit),
            },
        })
    }

    /// Applies `edit` to the attachment `id`, in place of the edits it had. The task makes the
    /// file; until it is ready the attachment has no bytes. An empty edit gives the picture back as
    /// it was picked. `None` when the attachment is gone.
    pub fn apply_edit(&mut self, id: u64, edit: Arc<PictureEdit>) -> Option<Task<Message>> {
        let EditSource { original, .. } = self.edit_source(id)?;
        let chip = self.attachments.iter_mut().find(|chip| chip.id == id)?;
        chip.thumbnail_generation = chip.thumbnail_generation.wrapping_add(1);
        chip.thumbnail = None;
        if edit.is_empty() {
            chip.edited = Edited::No;
            chip.set_file(original);
            let task = thumbnail_task(id, chip.thumbnail_generation, &chip.attachment);
            self.outbox.push(Out::AttachmentsChanged);
            return Some(task);
        }
        let ticket = EditTicket(TICKETS.fetch_add(1, Ordering::Relaxed));
        let mut waiting = Attachment::new(original.name.as_str(), original.mime.as_str(), vec![]);
        waiting.waiting = Some(ticket);
        chip.set_file(waiting);
        chip.edited = Edited::Yes {
            original: original.clone(),
            edit: Arc::clone(&edit),
            failed: false,
        };
        self.outbox.push(Out::AttachmentsChanged);
        Some(Task::perform(
            async move {
                let job = tokio::task::spawn_blocking(move || codec::render(&original, &edit));
                match job.await {
                    Ok(result) => result.map(Box::new),
                    Err(_) => Err(Refusal::Damaged),
                }
            },
            move |result| Message::EditReady(ticket, result),
        ))
    }

    /// Whether an edit failed: the message cannot be sent with it.
    pub(super) fn refuse_failed_edit(&mut self) -> bool {
        let failed = self
            .attachments
            .iter()
            .any(|chip| matches!(chip.edited, Edited::Yes { failed: true, .. }));
        if failed {
            self.outbox
                .push(Out::AttachmentRejected(AttachError::EditFailed));
        }
        failed
    }

    /// The edited file of `ticket` came. When its attachment is gone, the message was submitted
    /// before (or the file removed): the app is told.
    pub(super) fn edit_ready(
        &mut self,
        ticket: EditTicket,
        result: Result<Box<Rendered>, Refusal>,
    ) {
        let index = self
            .attachments
            .iter()
            .position(|chip| chip.attachment.waiting == Some(ticket));
        let Some(index) = index else {
            let attachment = match result {
                Ok(rendered) => {
                    let Rendered { attachment, .. } = *rendered;
                    check_edited_size(attachment.name.as_str(), attachment.size(), 0)
                        .is_ok()
                        .then_some(attachment)
                }
                Err(_) => None,
            };
            self.outbox.push(Out::EditDone(ticket, attachment));
            return;
        };
        let others = self
            .attachments
            .iter()
            .enumerate()
            .filter(|(other, _)| *other != index)
            .fold(0usize, |sum, (_, chip)| {
                sum.saturating_add(chip.attachment.size())
            });
        let chip = &mut self.attachments[index];
        match result {
            Ok(rendered) => {
                let Rendered {
                    attachment,
                    thumbnail,
                } = *rendered;
                if let Err(err) =
                    check_edited_size(attachment.name.as_str(), attachment.size(), others)
                {
                    tracing::warn!(%err, "an edited picture is over the size limit");
                    chip.thumbnail_generation = chip.thumbnail_generation.wrapping_add(1);
                    chip.attachment.waiting = None;
                    if let Edited::Yes { failed, .. } = &mut chip.edited {
                        *failed = true;
                    }
                    self.outbox.push(Out::AttachmentRejected(err));
                    self.outbox.push(Out::AttachmentsChanged);
                    return;
                }
                chip.thumbnail_generation = chip.thumbnail_generation.wrapping_add(1);
                chip.set_file(attachment);
                chip.thumbnail = Some(thumbnail);
                self.outbox.push(Out::AttachmentsChanged);
            }
            Err(err) => {
                tracing::warn!(%err, "a picture could not be edited");
                chip.thumbnail_generation = chip.thumbnail_generation.wrapping_add(1);
                chip.attachment.waiting = None;
                if let Edited::Yes { failed, .. } = &mut chip.edited {
                    *failed = true;
                }
                if matches!(err, Refusal::TooLarge) {
                    self.outbox
                        .push(Out::AttachmentRejected(AttachError::EditTooLarge {
                            name: chip.attachment.name.clone(),
                            max: MAX_ATTACHMENT_BYTES,
                        }));
                }
                self.outbox.push(Out::AttachmentsChanged);
            }
        }
    }
}

/// Why an edited file of `size` bytes cannot be kept with `others` bytes of other attachments:
/// over the per-file limit or over the total one. `Ok(())` when it fits.
pub(super) fn check_edited_size(name: &str, size: usize, others: usize) -> Result<(), AttachError> {
    if size == 0 {
        return Err(AttachError::Empty {
            name: name.to_owned(),
        });
    }
    if size > MAX_ATTACHMENT_BYTES {
        return Err(AttachError::EditTooLarge {
            name: name.to_owned(),
            max: MAX_ATTACHMENT_BYTES,
        });
    }
    if others.saturating_add(size) > MAX_TOTAL_BYTES {
        return Err(AttachError::EditTotalTooLarge {
            max: MAX_TOTAL_BYTES,
        });
    }
    Ok(())
}

impl Chip {
    /// Whether the image editor opens it now: not while its last edit is being applied.
    pub(super) fn can_edit(&self) -> bool {
        self.editable && self.attachment.waiting.is_none()
    }

    /// Changes the file. What it was edited from is not touched.
    pub(super) fn set_file(&mut self, attachment: Attachment) {
        self.name_label = display_name(&attachment.name, NAME_MAX_CHARS);
        self.size_label = size_label(attachment.size());
        self.attachment = attachment;
    }
}
