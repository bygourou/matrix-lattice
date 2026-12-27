//! What the composer was doing in a room, kept while another tab is shown (the Room tabs mod). The
//! text and the files of a message or a reply are in the draft the core stores: only the banner of
//! a reply, and an edit in progress, which has no draft, are kept here.

use super::*;

/// A reply or an edit in progress. No `Debug`: it holds what the user wrote.
pub struct Parked {
    mode: Mode,
    /// The text of an edit.
    edit: Option<EditText>,
}

struct EditText {
    text: String,
    /// Its HTML, when it is edited as rich text.
    html: Option<String>,
    format: TextFormat,
}

impl State {
    /// The reply or the edit in progress, to give back to [`State::unpark`] when the room is shown
    /// again. `None` for a new message.
    pub fn park(&self) -> Option<Parked> {
        let edit = match &self.mode {
            // Left again before its draft came: the reply is still the one kept.
            Mode::Normal => {
                return self
                    .parked_reply
                    .clone()
                    .map(|mode| Parked { mode, edit: None });
            }
            Mode::Reply { .. } => None,
            Mode::Edit { .. } => Some(EditText {
                text: self.editor.plain_text(),
                html: self.editor.rich_html(),
                format: self.editor.format(),
            }),
        };
        Some(Parked {
            mode: self.mode.clone(),
            edit,
        })
    }

    /// Puts back what [`State::park`] kept, once the composer is on its room again.
    pub fn unpark(&mut self, parked: Parked) {
        if self.room.is_none() {
            return;
        }
        let Some(edit) = parked.edit else {
            // The text comes with the draft, which fills only a composer that does nothing yet.
            if self.draft_request.is_some() {
                self.parked_reply = Some(parked.mode);
            } else {
                self.mode = parked.mode;
            }
            return;
        };
        self.draft_request = None;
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
    }
}
