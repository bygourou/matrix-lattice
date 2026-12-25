//! Tile actions (W6): the hover action bar and the context menu of a timeline event.
//!
//! Interface stub written by the W6 orchestrator for wave 2: task 6.4c1 fills it in. The room
//! view (6.4a) wraps each event tile with `decorate`, shows `overlay` over the room, and
//! merges `take_outbox` / `take_intents` into its own: keep these signatures.
//!
//! The copy of a text or a link is a clipboard [`Task`], which only the app can run: the room
//! view returns [`State::take_task`] from its `update`, after `update` of this module.

mod update;
mod view;

use view::*;

use std::collections::HashSet;

use crate::theme::fonts::text;
use core_api::media::MediaRef;
use core_api::rooms::RoomsCmd;
use core_api::timeline::{
    EventItem, EventKey, MessageKind, SendState, TimelineCmd, TimelineContent,
};
use core_api::{Command, EventId, RequestId, RoomId, UserId};
use iced::widget::text::{LineHeight, Shaping};
use iced::widget::{Space, container, row};
use iced::{Border, Element, Length, Point, Task};

use crate::model::extensions::{ExtCtx, Extensions, MessageTarget, MessageText};
use crate::screens::{extras, room};

/// An item of a menu of this screen.
pub(crate) type MenuItem = crate::widgets::menu::Item<room::Message>;
use crate::i18n::tr;
use crate::message_ref::MessageRef;
use crate::permalink::event_link;
use crate::t;
use crate::theme::{self, fonts};
use crate::widgets::accessible;
use crate::widgets::button;
use crate::widgets::icon::{self, Icon};
use crate::widgets::menu::{self, ContextMenuState, Item, Menu};
use crate::widgets::modal::{self, Dialog};
use crate::widgets::overhang::overhang;
use crate::widgets::text_field::text_field;
use crate::widgets::tooltip::{self, Position};

/// Size of the icons of the bar, in logical pixels.
const ICON_SIZE: f32 = 16.0;

/// The quick reactions of the bar: the emoji, and the key of its tooltip.
const QUICK_REACTIONS: [(&str, &str); 3] = [
    ("👍", "w6-actions-react-thumbs-up"),
    ("❤️", "w6-actions-react-heart"),
    ("😂", "w6-actions-react-laugh"),
];

/// The event an action applies to: its room and its key.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    /// The room of the event.
    pub room: RoomId,
    /// The event (a local echo or a remote one).
    pub key: EventKey,
}

/// The view the actions are offered in: the main timeline, or a thread (whose replies get
/// fewer actions, and whose messages carry the thread root).
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Surface {
    /// The room's main timeline.
    #[default]
    Timeline,
    /// The thread rooted on this event.
    Thread(EventId),
}

/// Action state: the open context menu and the pending confirmation.
#[derive(Debug, Default)]
pub struct State {
    /// The view the actions are offered in.
    surface: Surface,
    /// The events pinned in the open room: they get Unpin instead of Pin. Set by the room view.
    pinned: HashSet<EventId>,
    /// Whether we may redact others' events in the open room (our level reaches its redact
    /// level). Set by the room view: the menu then offers Remove on the others' messages too.
    can_redact: bool,
    /// Position of the right-click context menu. `menu_for` says which event it is open for.
    menu: ContextMenuState,
    /// The event whose right-click menu is open.
    menu_for: Option<Target>,
    /// The event whose options menu (opened from its bar) is open.
    options_for: Option<Target>,
    /// The event waiting for the remove confirmation.
    pending_remove: Option<Target>,
    /// The optional reason typed in the remove confirmation.
    remove_reason: String,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
    /// What the actions ask the app to do, waiting for the room view.
    intents: Vec<Intent>,
    /// The clipboard copy asked for, waiting for the app to run it.
    task: Option<Task<Message>>,
}

/// Action messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// A quick reaction: toggles `reaction` on the event.
    React {
        /// The event reacted to.
        target: Target,
        /// The emoji.
        reaction: String,
    },
    /// The React button: opens the reaction picker of the event. The room view opens it (it owns
    /// the overlays), so this only closes the menus here.
    ReactMore(Target),
    /// Reply to the event.
    Reply(Target),
    /// Reply to the event in a thread rooted on it.
    ReplyInThread(Target),
    /// Edit the event.
    Edit(Target),
    /// Quote the text of the message (the composer puts it before its draft).
    Quote(String),
    /// Retry a failed local echo.
    Retry(Target),
    /// Cancel a failed local echo.
    Cancel(Target),
    /// A right click on the event, at this window position: opens the context menu.
    OpenMenu {
        /// The event the menu is for.
        target: Target,
        /// Where the pointer was.
        at: Point,
    },
    /// The context menu closes (a press outside, Escape, an action chosen).
    CloseMenu,
    /// The options button was pressed (`open`) or its menu closed (`!open`).
    Options {
        /// The event the menu is for.
        target: Target,
        /// Whether the menu is shown.
        open: bool,
    },
    /// Copies this text to the clipboard.
    Copy(String),
    /// Copies the image of an image message to the clipboard.
    CopyImage(MediaRef),
    /// Saves the image of an image message under `name`.
    SaveImage {
        /// The image file.
        source: MediaRef,
        /// The name it is saved under.
        name: String,
    },
    /// The user asked to remove the event: the confirmation opens.
    AskRemove(Target),
    /// The user confirmed the removal.
    ConfirmRemove,
    /// The user cancelled the removal.
    CancelRemove,
    /// The user typed the reason of the removal.
    RemoveReason(String),
    /// Forward the message: the forward dialog opens.
    Forward(Target),
    /// Pin the event in its room.
    Pin(Target),
    /// Unpin the event from its room.
    Unpin(Target),
    /// View the original JSON of the event: the source dialog opens.
    ViewSource(Target),
    /// View the earlier versions of the edited event: the edit history dialog opens.
    ViewEditHistory(Target),
    /// Report the event, sent by `sender`: the report dialog opens.
    Report {
        /// The event reported.
        target: Target,
        /// Who sent it.
        sender: UserId,
    },
    /// End the poll the user sent: the confirmation dialog opens.
    EndPoll(Target),
    /// Edit the poll the user sent: the poll dialog opens in edit mode.
    EditPoll(Target),
}

/// What an action asks the app to do (the room view forwards these as its own intents).
#[derive(Debug, Clone, PartialEq)]
pub enum Intent {
    /// Reply to the event.
    Reply(EventKey),
    /// Open the thread rooted on this event.
    OpenThread(EventId),
    /// Edit the event.
    Edit(EventKey),
    /// Quote the text in the composer (the text is already quoted: `> ` per line).
    Quote(String),
    /// Forward the message (the forward dialog).
    Forward(MessageRef),
    /// Show the original JSON of the event (the source dialog).
    ViewSource(MessageRef),
    /// Show the earlier versions of the edited event (the edit history dialog).
    EditHistory(MessageRef),
    /// Save an image of the timeline under `name` (the save dialog is the app's).
    SaveMedia {
        /// The image file.
        source: MediaRef,
        /// The name it is saved under.
        name: String,
    },
    /// Copy an image of the timeline to the clipboard.
    CopyImage(MediaRef),
    /// Report the event, sent by `sender` (the report dialog).
    Report {
        /// The event reported.
        message: MessageRef,
        /// Who sent it.
        sender: UserId,
    },
    /// End the poll (the end poll dialog).
    EndPoll(MessageRef),
    /// Edit the poll (the create poll dialog in edit mode).
    EditPoll(MessageRef),
}

/// One button of the hover bar.
#[derive(Debug, Clone, Copy, PartialEq)]
enum BarAction {
    /// A quick reaction: the emoji, and the key of its tooltip.
    React {
        emoji: &'static str,
        label: &'static str,
    },
    /// Opens the reaction picker, after the quick reactions.
    ReactMore,
    Reply,
    /// Reply in a thread rooted on the event.
    ThreadReply,
    Edit,
    /// Opens the menu of the event from the bar.
    Options,
    Retry,
    Cancel,
}

/// One entry of the context menu. The copied payloads (body, link) are read from the event
/// when the menu is built, so a closed menu costs no copy.
#[derive(Debug, Clone, Copy, PartialEq)]
enum MenuEntry {
    Reply,
    ThreadReply,
    Edit,
    Retry,
    Cancel,
    /// Copies the body of a message.
    CopyText,
    /// Quotes the body of a message in the composer.
    Quote,
    /// Copies the image of an image message to the clipboard.
    CopyImage,
    /// Saves the image of an image message.
    SaveImage,
    /// Copies the `matrix.to` link of a remote event.
    CopyLink,
    /// Forwards the body of a message to another room.
    Forward,
    /// Pins a remote event in its room.
    Pin,
    /// Unpins a remote event that is pinned in its room (in place of `Pin`).
    Unpin,
    /// Shows the original JSON of a remote event.
    ViewSource,
    /// Shows the earlier versions of an edited remote event.
    ViewEditHistory,
    /// Reports a remote event sent by another user.
    Report,
    /// Ends a poll the user sent and that is still open.
    EndPoll,
    /// Edits a poll the user sent, open and without votes.
    EditPoll,
    Remove,
    /// A rule between two groups of entries.
    Separator,
}

/// The actions of one event: the bar, and the entries of the menu.
#[derive(Debug, Default, PartialEq)]
struct Actions {
    bar: Vec<BarAction>,
    menu: Vec<MenuEntry>,
}

impl State {}

/// Wraps an action message as an app message, the way the room view forwards it.
fn wrap(message: Message) -> room::Message {
    crate::screens::room::Message::Action(message)
}

/// The message of `target`: its room, its event and, in a thread, the thread root. `None` for
/// a local echo, which the server does not know yet.
fn message_ref(target: Target, surface: &Surface) -> Option<MessageRef> {
    let thread = match surface {
        Surface::Timeline => None,
        Surface::Thread(root) => Some(root.clone()),
    };
    match target.key {
        EventKey::Remote(event) => Some(MessageRef {
            room: target.room,
            event,
            thread,
        }),
        EventKey::Local(_) => None,
    }
}

/// The actions of an event in `surface`: see [`actions_for`]. A thread has the same actions as
/// the main timeline, except reply in thread (the thread is the surface itself).
fn actions_in(event: &EventItem, surface: &Surface) -> Actions {
    let mut actions = actions_for(event);
    if let Surface::Thread(_) = surface {
        actions
            .bar
            .retain(|action| *action != BarAction::ThreadReply);
        actions
            .menu
            .retain(|entry| *entry != MenuEntry::ThreadReply);
    }
    actions
}

/// Whether the content of an event has actions at all, and whether it is a message (copy
/// text). `None` for the contents without actions (state events, redacted, undecryptable,
/// other unsupported content).
fn action_kind(content: &TimelineContent) -> Option<bool> {
    match content {
        TimelineContent::Message(_) => Some(true),
        TimelineContent::Sticker { .. } => Some(false),
        TimelineContent::Poll(_) => Some(false),
        _ => None,
    }
}

/// The actions of an event on the main timeline. Only messages, stickers and polls have
/// actions. A remote one has the quick reactions, the React button, reply and edit when allowed,
/// and the options button; a local echo has retry and cancel when its send failed, and no bar while it is sent.
/// Reply in thread is offered on the remote events that are not thread replies themselves. Copy
/// text is offered for messages, copy link for remote events, forward for remote messages,
/// stickers and polls, view source for remote events, view edit history for the edited ones,
/// then remove for the own remote ones and report for the others'. An open poll the user sent has end poll after view source, and edit
/// poll before it while nobody has voted.
fn actions_for(event: &EventItem) -> Actions {
    let Some(is_message) = action_kind(&event.content) else {
        return Actions::default();
    };
    let mut actions = Actions::default();
    match &event.key {
        EventKey::Local(_) => {
            if matches!(event.send_state, Some(SendState::Failed { .. })) {
                actions.bar = vec![BarAction::Retry, BarAction::Cancel];
                actions.menu = vec![MenuEntry::Retry, MenuEntry::Cancel];
            }
        }
        EventKey::Remote(_) => {
            actions.bar = quick_reactions();
            actions.bar.push(BarAction::ReactMore);
            if event.can_reply {
                actions.bar.push(BarAction::Reply);
                actions.menu.push(MenuEntry::Reply);
            }
            if event.can_reply && event.thread_root.is_none() {
                actions.bar.push(BarAction::ThreadReply);
                actions.menu.push(MenuEntry::ThreadReply);
            }
            if event.can_edit {
                actions.bar.push(BarAction::Edit);
                actions.menu.push(MenuEntry::Edit);
            }
            actions.bar.push(BarAction::Options);
        }
    }
    if is_message {
        actions.menu.push(MenuEntry::CopyText);
        actions.menu.push(MenuEntry::Quote);
    }
    if let EventKey::Remote(_) = &event.key {
        if matches!(
            &event.content,
            TimelineContent::Message(message) if matches!(message.kind, MessageKind::Image(_))
        ) {
            actions.menu.push(MenuEntry::CopyImage);
            actions.menu.push(MenuEntry::SaveImage);
        }
        actions.menu.push(MenuEntry::CopyLink);
        actions.menu.push(MenuEntry::Forward);
        actions.menu.push(MenuEntry::Pin);
        actions.menu.push(MenuEntry::ViewSource);
        if event.edited {
            actions.menu.push(MenuEntry::ViewEditHistory);
        }
        if event.is_own && is_editable_poll(&event.content) {
            actions.menu.push(MenuEntry::EditPoll);
        }
        if event.is_own && is_open_poll(&event.content) {
            actions.menu.push(MenuEntry::EndPoll);
        }
        actions.menu.push(MenuEntry::Separator);
        if event.is_own {
            actions.menu.push(MenuEntry::Remove);
        } else {
            actions.menu.push(MenuEntry::Report);
        }
    }
    actions
}

/// Whether the content is a poll that is still open.
/// The quote of a text: each line behind `> `, then a blank line, so that the draft after it
/// starts a new paragraph.
fn quote_text(body: &str) -> String {
    let mut quoted: String = body.lines().map(|line| format!("> {line}\n")).collect();
    quoted.push('\n');
    quoted
}

fn is_open_poll(content: &TimelineContent) -> bool {
    matches!(content, TimelineContent::Poll(poll) if !poll.ended)
}

/// Whether the content is a poll that is still open and has no vote yet: only such a poll
/// can be edited.
fn is_editable_poll(content: &TimelineContent) -> bool {
    matches!(content, TimelineContent::Poll(poll) if !poll.ended && poll.total_votes == 0)
}

/// The quick reactions as bar actions.
fn quick_reactions() -> Vec<BarAction> {
    QUICK_REACTIONS
        .iter()
        .map(|&(emoji, label)| BarAction::React { emoji, label })
        .collect()
}

#[cfg(test)]
mod tests;
