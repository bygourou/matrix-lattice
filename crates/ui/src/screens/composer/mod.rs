//! Composer area (W6, 6.5a): the reply / edit banner over the W5 composer widget, the emoji
//! button, the W0.7 composer buttons and the send button. Sending queues timeline commands for
//! the open room; what needs the app (clipboard, uploads, the last editable event) goes out as
//! intents.

mod banner;

use std::sync::Arc;

use iced::widget::{Column, Row, container, operation};
use iced::{Alignment, Element, Length, Task};
use lattice_core::api::timeline::{
    EventItem, EventKey, MessageKind, TextFormat, TextKind, TimelineCmd, TimelineContent,
};
use lattice_core::api::{Command, EventId, RequestId, RoomId};

use crate::app;
use crate::extensions::{ComposerTarget, ExtCtx, Extensions};
use crate::t;
use crate::theme;
use crate::widgets::button;
use crate::widgets::composer::{self as editor, Attachment, Out};

/// Longest excerpt of a replied-to message shown in the banner, in characters.
const EXCERPT_CHARS: usize = 120;

/// Prefix of an emote ("/me waves").
const EMOTE_PREFIX: &str = "/me ";

/// Screen state.
pub struct State {
    /// The room the composer sends to; `None` while no joined room is open.
    room: Option<RoomId>,
    /// The W5 composer widget.
    editor: editor::State,
    /// What the composer sends: a new message, a reply or an edit.
    mode: Mode,
    /// Whether the room was told that the user is typing.
    typing: bool,
    /// Commands to send to the core, taken by the app after each update.
    outbox: Vec<Command>,
    /// Requests to the app, taken by the app after each update.
    intents: Vec<Intent>,
}

/// What the composer sends.
#[derive(Debug, Clone, Default, PartialEq)]
enum Mode {
    /// A new message.
    #[default]
    Normal,
    /// A reply to `event`; the banner shows the sender's name and an excerpt of the message.
    Reply {
        event: EventId,
        sender: String,
        excerpt: String,
    },
    /// An edit of the message `key`.
    Edit { key: EventKey },
}

// The widget's state is not `Debug`: only the room is printed.
impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("composer::State")
            .field("room", &self.room)
            .finish_non_exhaustive()
    }
}

impl Default for State {
    fn default() -> Self {
        // No room is open yet: the composer takes no input until `set_room` gives one.
        let mut editor = editor::State::new();
        editor.set_enabled(false);
        Self {
            room: None,
            editor,
            mode: Mode::default(),
            typing: false,
            outbox: Vec::new(),
            intents: Vec::new(),
        }
    }
}

/// Screen messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// A message of the composer widget.
    Editor(editor::Message),
    /// The send button: the same as Enter in the composer.
    Send,
    /// The close button of the banner: leaves the reply or the edit.
    CancelMode,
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
        if self.room == room {
            return;
        }
        // Told while the old room is still the current one.
        self.stop_typing();
        self.editor.clear();
        self.mode = Mode::Normal;
        self.room = room;
        self.editor.set_enabled(self.room.is_some());
    }

    /// The room the composer sends to.
    pub fn room(&self) -> Option<&RoomId> {
        self.room.as_ref()
    }

    /// Starts a reply to `event`: shows the banner and focuses the editor. Nothing happens for
    /// an event that cannot be replied to, an unsent one, or while no room is open.
    pub fn reply_to(&mut self, event: &EventItem) -> Task<Message> {
        let EventKey::Remote(id) = &event.key else {
            return Task::none();
        };
        if !event.can_reply || self.room.is_none() {
            return Task::none();
        }
        let sender = event
            .sender_name
            .clone()
            .unwrap_or_else(|| event.sender.as_str().to_owned());
        let excerpt = match &event.content {
            TimelineContent::Message(content) => excerpt(&content.body),
            _ => String::new(),
        };
        // Leaving an edit drops its draft, so that it is not sent as the reply.
        self.cancel_mode();
        self.mode = Mode::Reply {
            event: id.clone(),
            sender,
            excerpt,
        };
        operation::focus(editor::editor_id())
    }

    /// Starts editing `event`: shows the banner, puts its body in the editor and focuses it.
    /// An emote keeps its `/me ` prefix in the editor. Nothing happens for an event that cannot
    /// be edited, a kind other than a message, while no room is open, or while attachments are
    /// pending (they would go out with the edit).
    pub fn edit(&mut self, event: &EventItem) -> Task<Message> {
        let TimelineContent::Message(content) = &event.content else {
            return Task::none();
        };
        if !event.can_edit || self.room.is_none() || !self.editor.attachments().is_empty() {
            return Task::none();
        }
        self.mode = Mode::Edit {
            key: event.key.clone(),
        };
        let text = match content.kind {
            MessageKind::Emote => format!("/me {}", content.body),
            _ => content.body.clone(),
        };
        self.editor.set_text(&text);
        operation::focus(editor::editor_id())
    }

    /// Hands an attachment read from the clipboard or a drop to the widget.
    pub fn add_attachment(&mut self, attachment: Attachment) -> Task<Message> {
        self.update(Message::Editor(editor::Message::AttachmentAdded(
            attachment,
        )))
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        let task = match message {
            Message::Editor(message) => self.editor.update(message).map(Message::Editor),
            Message::Send => self
                .editor
                .update(editor::Message::Submit)
                .map(Message::Editor),
            Message::CancelMode => {
                self.cancel_mode();
                Task::none()
            }
        };
        self.drain();
        task
    }

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Takes what the composer asks the app to do.
    pub fn take_intents(&mut self) -> Vec<Intent> {
        std::mem::take(&mut self.intents)
    }

    /// Renders the composer area, with the W0.7 composer buttons of the room. Empty while no
    /// room is open.
    pub fn view<'a>(&'a self, ext: &'a Extensions, ctx: &ExtCtx<'a>) -> Element<'a, app::Message> {
        let Some(room) = self.room.as_ref() else {
            return Column::new().into();
        };
        let tokens = theme::active();
        let spacing = tokens.space.x2;

        // No emoji picker yet, so the button is shown disabled.
        let emoji: Element<'a, app::Message> =
            button::tertiary::<app::Message>(&t!("w6-composer-emoji"), None).into();
        let input = container(
            editor::view(&self.editor, Arc::clone(&tokens))
                .map(Message::Editor)
                .map(app::Message::Composer),
        )
        .width(Length::Fill);
        let can_send = !self.editor.is_empty() || !self.editor.attachments().is_empty();
        let send: Element<'a, app::Message> = button::primary(
            &t!("w6-composer-send"),
            can_send.then_some(app::Message::Composer(Message::Send)),
        )
        .into();

        let mut bar = Row::new()
            .spacing(spacing)
            .align_y(Alignment::Center)
            .push(emoji)
            .push(input);
        if !ext.composer_buttons.is_empty() {
            let target = ComposerTarget {
                room: room.clone(),
                thread: None,
                text: self.editor.text(),
            };
            for button in ext.composer_buttons.views(ctx, &target) {
                bar = bar.push(button);
            }
        }
        let bar = bar.push(send);

        let mut stack = Column::new().spacing(spacing);
        if let Some(banner) = banner::view(&self.mode) {
            stack = stack.push(banner);
        }
        stack.push(bar).into()
    }

    /// Applies what the widget did since the last drain: its outputs, one by one.
    fn drain(&mut self) {
        for out in self.editor.take_outbox() {
            self.on_out(out);
        }
    }

    /// Handles one output of the widget: a send, a typing change, or a request to the app.
    fn on_out(&mut self, out: Out) {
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
            Out::DecorationClicked { source, id, anchor } => {
                tracing::debug!(source, id, ?anchor, "decoration clicked: no popover yet");
            }
        }
    }

    /// Sends the message of the composer to the open room, as the mode says, then resets the
    /// composer. Nothing is sent without a room.
    fn submit(&mut self, text: String, format: TextFormat, attachments: Vec<Attachment>) {
        let Some(room) = self.room.clone() else {
            return;
        };
        if !text.is_empty() {
            let command = self.message(room, text, format);
            self.outbox.push(Command::Timeline(command));
        }
        if !attachments.is_empty() {
            self.intents.push(Intent::Upload(attachments));
        }
        self.editor.clear();
        self.mode = Mode::Normal;
        self.stop_typing();
    }

    /// The command that sends `text` in the current mode: an edit, a reply, or a new text.
    fn message(&self, room: RoomId, text: String, format: TextFormat) -> TimelineCmd {
        let request = RequestId::next();
        // "/me waves" is an emote. An edit has no kind: its text is sent as typed.
        let (body, kind) = match text.strip_prefix(EMOTE_PREFIX) {
            Some(rest) if !rest.trim().is_empty() => (rest.to_owned(), TextKind::Emote),
            _ => (text.clone(), TextKind::Text),
        };
        match &self.mode {
            Mode::Edit { key } => TimelineCmd::Edit {
                request,
                room,
                key: key.clone(),
                body: text,
                format,
            },
            Mode::Reply { event, .. } => TimelineCmd::Reply {
                request,
                room,
                to: event.clone(),
                body,
                format,
                kind,
            },
            Mode::Normal => TimelineCmd::SendText {
                request,
                room,
                body,
                format,
                kind,
            },
        }
    }

    /// Tells the room the user is typing on each change of a non-empty text (the core keeps
    /// one notice alive and ignores the repeats), and that they stopped when it empties.
    fn text_changed(&mut self) {
        if self.room.is_none() {
            return;
        }
        if self.editor.is_empty() {
            self.stop_typing();
        } else {
            self.typing = true;
            self.push_typing(true);
        }
    }

    /// Tells the room the user stopped typing, if it was told they started.
    fn stop_typing(&mut self) {
        if std::mem::take(&mut self.typing) {
            self.push_typing(false);
        }
    }

    fn push_typing(&mut self, typing: bool) {
        if let Some(room) = self.room.clone() {
            self.outbox
                .push(Command::Timeline(TimelineCmd::SetTyping { room, typing }));
        }
    }

    /// Leaves the reply or the edit. An edit also drops its text: the draft was the edit.
    fn cancel_mode(&mut self) {
        let editing = matches!(self.mode, Mode::Edit { .. });
        self.mode = Mode::Normal;
        if editing {
            self.editor.set_text("");
            self.stop_typing();
        }
    }
}

/// The first line of `body`, cut to [`EXCERPT_CHARS`] characters with an ellipsis.
fn excerpt(body: &str) -> String {
    let line = body.trim().lines().next().unwrap_or("");
    if line.chars().count() <= EXCERPT_CHARS {
        line.to_owned()
    } else {
        let cut: String = line.chars().take(EXCERPT_CHARS).collect();
        format!("{cut}…")
    }
}

#[cfg(test)]
mod tests {
    use iced::widget::text_editor::{Action, Edit};
    use lattice_core::api::UserId;
    use lattice_core::api::timeline::MessageContent;

    use super::*;

    fn room() -> RoomId {
        RoomId::from("!room:example.org")
    }

    /// A composer open on the room.
    fn open() -> State {
        let mut state = State::default();
        state.set_room(Some(room()));
        state
    }

    /// A text message `id` from `sender`, editable and replyable when `own`.
    fn event(id: &str, sender: &str, body: &str, own: bool) -> EventItem {
        EventItem {
            key: EventKey::Remote(EventId::from(id)),
            sender: UserId::from(sender),
            sender_name: Some(sender.trim_start_matches('@').to_owned()),
            sender_avatar: None,
            timestamp_ms: 0,
            is_own: own,
            content: TimelineContent::Message(MessageContent {
                body: body.to_owned(),
                formatted_html: None,
                kind: MessageKind::Text,
            }),
            reactions: Vec::new(),
            read_by: Vec::new(),
            send_state: None,
            edited: false,
            in_reply_to: None,
            thread_root: None,
            thread_summary: None,
            shield: None,
            can_edit: own,
            can_reply: true,
        }
    }

    /// Types `text` one character at a time, as the keyboard does.
    fn type_text(state: &mut State, text: &str) {
        for c in text.chars() {
            let _ = state.update(Message::Editor(editor::Message::Edit(Action::Edit(
                Edit::Insert(c),
            ))));
        }
    }

    fn send(state: &mut State) {
        let _ = state.update(Message::Send);
    }

    /// The timeline commands in the outbox, typing notices included.
    fn timeline(state: &mut State) -> Vec<TimelineCmd> {
        state
            .take_outbox()
            .into_iter()
            .filter_map(|cmd| match cmd {
                Command::Timeline(cmd) => Some(cmd),
                _ => None,
            })
            .collect()
    }

    /// The timeline commands in the outbox, without the typing notices.
    fn messages(state: &mut State) -> Vec<TimelineCmd> {
        timeline(state)
            .into_iter()
            .filter(|cmd| !matches!(cmd, TimelineCmd::SetTyping { .. }))
            .collect()
    }

    #[test]
    fn submit_sends_text_to_open_room() {
        let mut state = open();
        type_text(&mut state, "hello");
        send(&mut state);
        let cmds = messages(&mut state);
        let [
            TimelineCmd::SendText {
                room: sent_to,
                body,
                format,
                kind,
                ..
            },
        ] = cmds.as_slice()
        else {
            panic!("one text expected: {cmds:?}");
        };
        assert_eq!(sent_to, &room());
        assert_eq!(body, "hello");
        assert_eq!(*format, TextFormat::Markdown);
        assert_eq!(*kind, TextKind::Text);
        assert!(state.editor.is_empty());
    }

    #[test]
    fn me_prefix_sends_emote() {
        let mut state = open();
        type_text(&mut state, "/me waves");
        send(&mut state);
        let cmds = messages(&mut state);
        assert!(
            matches!(
                cmds.as_slice(),
                [TimelineCmd::SendText { body, kind: TextKind::Emote, .. }] if body == "waves"
            ),
            "{cmds:?}"
        );
    }

    #[test]
    fn submit_without_room_sends_nothing() {
        let mut state = State::default();
        state.on_out(Out::Submit {
            text: "hi".to_owned(),
            format: TextFormat::Markdown,
            attachments: Vec::new(),
        });
        assert!(state.take_outbox().is_empty());
        assert!(state.take_intents().is_empty());

        // Even with text in the widget (set without the input), a send goes nowhere.
        state.editor.set_text("hi");
        send(&mut state);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn reply_mode_sends_reply_then_resets() {
        let mut state = open();
        let _ = state.reply_to(&event(
            "$alice",
            "@alice:example.org",
            "Hi, how are you?",
            false,
        ));
        assert!(matches!(
            &state.mode,
            Mode::Reply { sender, excerpt, .. } if sender == "alice:example.org" && excerpt == "Hi, how are you?"
        ));
        type_text(&mut state, "fine");
        send(&mut state);
        let cmds = messages(&mut state);
        let [TimelineCmd::Reply { to, body, kind, .. }] = cmds.as_slice() else {
            panic!("one reply expected: {cmds:?}");
        };
        assert_eq!(to, &EventId::from("$alice"));
        assert_eq!(body, "fine");
        assert_eq!(*kind, TextKind::Text);
        assert_eq!(state.mode, Mode::Normal);
        assert!(state.editor.is_empty());
    }

    #[test]
    fn edit_mode_sends_edit_with_key() {
        let mut state = open();
        let mine = event("$own", "@em:example.org", "Fine", true);
        let _ = state.edit(&mine);
        assert_eq!(state.editor.text(), "Fine");
        state.editor.set_text("Fine, thanks");
        send(&mut state);
        let cmds = messages(&mut state);
        let [
            TimelineCmd::Edit {
                key, body, format, ..
            },
        ] = cmds.as_slice()
        else {
            panic!("one edit expected: {cmds:?}");
        };
        assert_eq!(key, &EventKey::Remote(EventId::from("$own")));
        assert_eq!(body, "Fine, thanks");
        assert_eq!(*format, TextFormat::Markdown);
        assert_eq!(state.mode, Mode::Normal);
        assert!(state.editor.is_empty());
    }

    #[test]
    fn edit_ignores_non_editable_event() {
        let mut state = open();
        let _ = state.edit(&event("$alice", "@alice:example.org", "Hi", false));
        assert_eq!(state.mode, Mode::Normal);
        assert!(state.editor.is_empty());
        send(&mut state);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn set_room_clears_text_and_banner() {
        let mut state = open();
        let _ = state.reply_to(&event("$alice", "@alice:example.org", "Hi", false));
        type_text(&mut state, "draft");
        let other = RoomId::from("!other:example.org");
        state.set_room(Some(other.clone()));
        assert!(state.editor.is_empty());
        assert_eq!(state.mode, Mode::Normal);
        assert_eq!(state.room(), Some(&other));
        // The typing notice of the old room is stopped there.
        let cmds = timeline(&mut state);
        assert!(
            cmds.iter().any(|cmd| matches!(
                cmd,
                TimelineCmd::SetTyping { room: sent, typing: false } if *sent == room()
            )),
            "{cmds:?}"
        );
    }

    #[test]
    fn typing_on_each_change_then_off_on_send() {
        let mut state = open();
        type_text(&mut state, "ab");
        let typing = timeline(&mut state);
        assert!(
            !typing.is_empty()
                && typing
                    .iter()
                    .all(|cmd| matches!(cmd, TimelineCmd::SetTyping { typing: true, .. })),
            "{typing:?}"
        );
        type_text(&mut state, "c");
        assert!(matches!(
            timeline(&mut state).as_slice(),
            [TimelineCmd::SetTyping { typing: true, .. }]
        ));

        send(&mut state);
        let cmds = timeline(&mut state);
        let stops = cmds
            .iter()
            .filter(|cmd| matches!(cmd, TimelineCmd::SetTyping { typing: false, .. }))
            .count();
        assert_eq!(stops, 1, "{cmds:?}");
        assert!(
            cmds.iter()
                .any(|cmd| matches!(cmd, TimelineCmd::SendText { .. }))
        );
    }

    #[test]
    fn paste_requested_becomes_read_clipboard_intent() {
        let mut state = open();
        let _ = state.update(Message::Editor(editor::Message::PasteRequested));
        assert!(matches!(
            state.take_intents().as_slice(),
            [Intent::ReadClipboard]
        ));
    }

    #[test]
    fn attachments_go_to_the_upload_intent() {
        let mut state = open();
        let _ = state.add_attachment(Attachment::new(
            "notes.bin",
            "application/octet-stream",
            vec![1, 2],
        ));
        send(&mut state);
        let intents = state.take_intents();
        assert!(
            matches!(intents.as_slice(), [Intent::Upload(files)] if files.len() == 1),
            "{intents:?}"
        );
        assert!(messages(&mut state).is_empty());
    }

    #[test]
    fn cancel_edit_clears_the_text_and_cancel_reply_keeps_it() {
        let mut state = open();
        let _ = state.edit(&event("$own", "@em:example.org", "Fine", true));
        let _ = state.update(Message::CancelMode);
        assert_eq!(state.mode, Mode::Normal);
        assert!(state.editor.is_empty());

        let _ = state.reply_to(&event("$alice", "@alice:example.org", "Hi", false));
        type_text(&mut state, "ok");
        let _ = state.update(Message::CancelMode);
        assert_eq!(state.mode, Mode::Normal);
        assert_eq!(state.editor.text(), "ok");
    }

    #[test]
    fn reply_after_edit_drops_the_edit_text() {
        let mut state = open();
        let _ = state.edit(&event("$own", "@em:example.org", "Fine", true));
        let _ = state.reply_to(&event("$alice", "@alice:example.org", "Hi", false));
        assert!(state.editor.is_empty());
        type_text(&mut state, "ok");
        send(&mut state);
        let cmds = messages(&mut state);
        assert!(
            matches!(
                cmds.as_slice(),
                [TimelineCmd::Reply { body, .. }] if body == "ok"
            ),
            "{cmds:?}"
        );
    }

    #[test]
    fn edit_is_refused_while_attachments_are_pending() {
        let mut state = open();
        let _ = state.add_attachment(Attachment::new(
            "notes.bin",
            "application/octet-stream",
            vec![1, 2],
        ));
        let _ = state.edit(&event("$own", "@em:example.org", "Fine", true));
        assert_eq!(state.mode, Mode::Normal);
        assert!(state.editor.is_empty());
        assert_eq!(state.editor.attachments().len(), 1);
    }

    #[test]
    fn edit_of_an_emote_prefills_me() {
        let mut state = open();
        let mut emote = event("$own", "@em:example.org", "waves", true);
        if let TimelineContent::Message(content) = &mut emote.content {
            content.kind = MessageKind::Emote;
        }
        let _ = state.edit(&emote);
        assert_eq!(state.editor.text(), "/me waves");
    }

    #[test]
    fn excerpt_keeps_the_first_line_and_cuts_it() {
        assert_eq!(excerpt("first\nsecond"), "first");
        assert_eq!(excerpt(""), "");
        let long = "x".repeat(EXCERPT_CHARS + 5);
        assert_eq!(excerpt(&long).chars().count(), EXCERPT_CHARS + 1);
    }
}
