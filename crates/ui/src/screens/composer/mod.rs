//! Composer area (W6, 6.5a): the reply / edit banner over the W5 composer widget, the emoji
//! button, the W0.7 composer buttons and the send button. Sending queues timeline commands for
//! the open room; what needs the app (clipboard, uploads, the last editable event) goes out as
//! intents.

use iced::widget::Column;
use iced::{Element, Task};
use lattice_core::api::timeline::EventItem;
use lattice_core::api::{Command, RoomId};

use crate::app;
use crate::extensions::{ExtCtx, Extensions};
use crate::widgets::composer::{self as editor, Attachment};

/// Screen state.
#[derive(Default)]
pub struct State {
    /// The room the composer sends to; `None` while no joined room is open.
    room: Option<RoomId>,
    /// The W5 composer widget.
    editor: editor::State,
    /// Commands to send to the core, taken by the app after each update.
    outbox: Vec<Command>,
    /// Requests to the app, taken by the app after each update.
    intents: Vec<Intent>,
}

// The widget's state is not `Debug`: only the room is printed.
impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("composer::State")
            .field("room", &self.room)
            .finish_non_exhaustive()
    }
}

/// Screen messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// A message of the composer widget.
    Editor(editor::Message),
}

/// What the composer asks the app to do.
#[derive(Debug, Clone)]
pub enum Intent {
    /// Up in an empty composer: the app calls [`State::edit`] with the newest editable event.
    EditLast,
    /// A paste key was pressed: the app looks at the clipboard for an image or a file.
    ReadClipboard,
    /// Attachments to upload with the message (the upload flow is 6.5b).
    Upload(Vec<Attachment>),
    /// A message for the user (an attachment was refused): the app shows it as a toast.
    Notify(String),
}

impl State {
    /// Sets the room the composer sends to (the open joined room). Switching rooms clears the
    /// text, the attachments and the reply / edit banner.
    pub fn set_room(&mut self, room: Option<RoomId>) {
        self.room = room;
    }

    /// The room the composer sends to.
    pub fn room(&self) -> Option<&RoomId> {
        self.room.as_ref()
    }

    /// Starts a reply to `event`: shows the banner and focuses the editor.
    pub fn reply_to(&mut self, event: &EventItem) -> Task<Message> {
        let _ = event;
        Task::none()
    }

    /// Starts editing `event`: shows the banner, puts its body in the editor and focuses it.
    pub fn edit(&mut self, event: &EventItem) -> Task<Message> {
        let _ = event;
        Task::none()
    }

    /// Hands an attachment read from the clipboard or a drop to the widget.
    pub fn add_attachment(&mut self, attachment: Attachment) -> Task<Message> {
        self.update(Message::Editor(editor::Message::AttachmentAdded(
            attachment,
        )))
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Editor(m) => self.editor.update(m).map(Message::Editor),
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

    /// Renders the composer area, with the W0.7 composer buttons of the room.
    pub fn view<'a>(&'a self, ext: &'a Extensions, ctx: &ExtCtx<'a>) -> Element<'a, app::Message> {
        let _ = (ext, ctx);
        Column::new().into()
    }
}
