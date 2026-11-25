//! Tile actions (W6): the hover action bar and the context menu of a timeline event.
//!
//! Interface stub written by the W6 orchestrator for wave 2: task 6.4c1 fills it in. The room
//! view (6.4a) wraps each event tile with `decorate`, shows `overlay` over the room, and
//! merges `take_outbox` / `take_intents` into its own: keep these signatures.
//!
//! The copy of a text or a link is a clipboard [`Task`], which only the app can run: the room
//! view returns [`State::take_task`] from its `update`, after `update` of this module.

use std::collections::HashSet;

use iced::widget::text::{LineHeight, Shaping};
use iced::widget::{Space, column, container, row, text};
use iced::{Border, Element, Length, Point, Task};
use lattice_core::api::rooms::RoomsCmd;
use lattice_core::api::timeline::{EventItem, EventKey, SendState, TimelineCmd, TimelineContent};
use lattice_core::api::{Command, EventId, RequestId, RoomId, UserId};

use crate::app;
use crate::extensions::{ExtCtx, Extensions, MenuItem, MessageTarget};
use crate::i18n::tr;
use crate::permalink::event_link;
use crate::screens::message_dialogs::MessageRef;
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

impl State {
    /// Handles a message.
    pub fn update(&mut self, message: Message) {
        match message {
            Message::React { target, reaction } => {
                self.outbox
                    .push(Command::Timeline(TimelineCmd::ToggleReaction {
                        request: RequestId::next(),
                        room: target.room,
                        key: target.key,
                        reaction,
                    }));
            }
            Message::ReactMore(_) => self.close_menus(),
            Message::Reply(target) => {
                self.intents.push(Intent::Reply(target.key));
                self.close_menus();
            }
            Message::ReplyInThread(target) => {
                if let EventKey::Remote(root) = target.key {
                    self.intents.push(Intent::OpenThread(root));
                }
                self.close_menus();
            }
            Message::Edit(target) => {
                self.intents.push(Intent::Edit(target.key));
                self.close_menus();
            }
            Message::Quote(text) => {
                self.intents.push(Intent::Quote(text));
                self.close_menus();
            }
            Message::Retry(target) => {
                self.outbox.push(Command::Timeline(TimelineCmd::RetrySend {
                    request: RequestId::next(),
                    room: target.room,
                    key: target.key,
                }));
            }
            Message::Cancel(target) => {
                self.outbox.push(Command::Timeline(TimelineCmd::CancelSend {
                    request: RequestId::next(),
                    room: target.room,
                    key: target.key,
                }));
            }
            Message::OpenMenu { target, at } => {
                self.menu.open(at);
                self.menu_for = Some(target);
                self.options_for = None;
            }
            Message::CloseMenu => self.close_menus(),
            Message::Options { target, open } => {
                if open {
                    self.menu.close();
                    self.menu_for = None;
                    self.options_for = Some(target);
                } else if self.options_for.as_ref() == Some(&target) {
                    self.options_for = None;
                }
            }
            Message::Copy(text) => {
                self.task = Some(iced::clipboard::write(text));
            }
            Message::AskRemove(target) => {
                self.pending_remove = Some(target);
                self.remove_reason.clear();
                self.close_menus();
            }
            Message::ConfirmRemove => {
                let reason = std::mem::take(&mut self.remove_reason);
                let reason = Some(reason.trim().to_owned()).filter(|reason| !reason.is_empty());
                if let Some(target) = self.pending_remove.take() {
                    self.outbox.push(Command::Timeline(TimelineCmd::Redact {
                        request: RequestId::next(),
                        room: target.room,
                        key: target.key,
                        reason,
                    }));
                }
            }
            Message::CancelRemove => {
                self.pending_remove = None;
                self.remove_reason.clear();
            }
            Message::RemoveReason(reason) => self.remove_reason = reason,
            Message::Forward(target) => {
                if let Some(message) = message_ref(target, &self.surface) {
                    self.intents.push(Intent::Forward(message));
                }
                self.close_menus();
            }
            Message::Pin(target) => {
                if let EventKey::Remote(event) = target.key {
                    self.outbox.push(Command::Rooms(RoomsCmd::PinEvent {
                        request: RequestId::next(),
                        room: target.room,
                        event,
                    }));
                }
                self.close_menus();
            }
            Message::Unpin(target) => {
                if let EventKey::Remote(event) = target.key {
                    self.outbox.push(Command::Rooms(RoomsCmd::UnpinEvent {
                        request: RequestId::next(),
                        room: target.room,
                        event,
                    }));
                }
                self.close_menus();
            }
            Message::ViewSource(target) => {
                if let Some(message) = message_ref(target, &self.surface) {
                    self.intents.push(Intent::ViewSource(message));
                }
                self.close_menus();
            }
            Message::ViewEditHistory(target) => {
                if let Some(message) = message_ref(target, &self.surface) {
                    self.intents.push(Intent::EditHistory(message));
                }
                self.close_menus();
            }
            Message::Report { target, sender } => {
                if let Some(message) = message_ref(target, &self.surface) {
                    self.intents.push(Intent::Report { message, sender });
                }
                self.close_menus();
            }
            Message::EndPoll(target) => {
                if let Some(message) = message_ref(target, &self.surface) {
                    self.intents.push(Intent::EndPoll(message));
                }
                self.close_menus();
            }
            Message::EditPoll(target) => {
                if let Some(message) = message_ref(target, &self.surface) {
                    self.intents.push(Intent::EditPoll(message));
                }
                self.close_menus();
            }
        }
    }

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Takes what the actions ask the app to do.
    pub fn take_intents(&mut self) -> Vec<Intent> {
        std::mem::take(&mut self.intents)
    }

    /// Takes the clipboard task of the last copy, if any. The room view returns it from its
    /// `update`, so the app runs it.
    pub fn take_task(&mut self) -> Option<Task<Message>> {
        self.task.take()
    }

    /// Forgets the room the view leaves: no context menu, options menu or removal
    /// confirmation stays open for its events.
    pub fn forget_room(&mut self) {
        self.close_menus();
        self.pending_remove = None;
    }

    /// Offers the actions of a thread rooted on `root`: its messages carry the root.
    pub fn set_thread(&mut self, root: EventId) {
        self.surface = Surface::Thread(root);
    }

    /// Sets the events pinned in the open room: their menu offers Unpin instead of Pin. The room
    /// view calls it when its pinned list changes.
    pub fn set_pinned(&mut self, pinned: HashSet<EventId>) {
        self.pinned = pinned;
    }

    /// The actions of `event` in this surface, with Unpin in place of Pin when the event is
    /// pinned in the room.
    fn actions_of(&self, event: &EventItem) -> Actions {
        let mut actions = actions_in(event, &self.surface);
        let pinned = match &event.key {
            EventKey::Remote(id) => self.pinned.contains(id),
            EventKey::Local(_) => false,
        };
        if pinned {
            for entry in &mut actions.menu {
                if *entry == MenuEntry::Pin {
                    *entry = MenuEntry::Unpin;
                }
            }
        }
        actions
    }

    /// Wraps the tile of `event` in `room` with the hover action bar and the context menu.
    /// Events without actions (state events, redacted, undecryptable) get the tile as it is.
    pub fn decorate<'a>(
        &'a self,
        room: &'a RoomId,
        event: &'a EventItem,
        tile: Element<'a, app::Message>,
        ext: &'a Extensions,
        ctx: &ExtCtx<'a>,
    ) -> Element<'a, app::Message> {
        self.decorate_with_picker(room, event, tile, ext, ctx, None)
    }

    /// [`decorate`](Self::decorate) with the reaction `picker` of the event, if its picker is
    /// open. The picker hangs from the bar's React button, and the bar stays shown while it is
    /// open.
    pub fn decorate_with_picker<'a>(
        &'a self,
        room: &'a RoomId,
        event: &'a EventItem,
        tile: Element<'a, app::Message>,
        ext: &'a Extensions,
        ctx: &ExtCtx<'a>,
        picker: Option<Element<'a, app::Message>>,
    ) -> Element<'a, app::Message> {
        let target = Target {
            room: room.clone(),
            key: event.key.clone(),
        };
        let actions = self.actions_of(event);
        let options_open = self.options_for.as_ref() == Some(&target);
        let picker_open = picker.is_some();
        let menu_open = self.menu_for.as_ref() == Some(&target);
        // The extension entries are built only for the menu that is open (the bar's options
        // menu or the context menu), since they share one list.
        let extra = if options_open || menu_open {
            extension_items(ext, ctx, &target)
        } else {
            Vec::new()
        };
        let base = if actions.bar.is_empty() {
            tile
        } else {
            overhang(
                tile,
                bar_content(&target, event, &actions, options_open, &extra, picker),
                options_open || picker_open,
            )
        };
        if actions.menu.is_empty() {
            return base;
        }
        // Only the menu of the event it is open for is built (its payloads are copied then).
        let (state, items) = if menu_open {
            (
                self.menu,
                Menu::new(with_extensions(
                    menu_items(&target, &actions.menu, event),
                    extra,
                )),
            )
        } else {
            (ContextMenuState::default(), Menu::new(Vec::new()))
        };
        let opened = target.clone();
        menu::context_menu(
            base,
            items,
            &state,
            move |at| {
                wrap(Message::OpenMenu {
                    target: opened.clone(),
                    at,
                })
            },
            wrap(Message::CloseMenu),
        )
    }

    /// The hover bar of `event` on its own, for the gallery: the caller draws the tile.
    /// `None` for events without a bar.
    pub fn bar_preview<'a>(
        &self,
        room: &RoomId,
        event: &EventItem,
    ) -> Option<Element<'a, app::Message>> {
        let target = Target {
            room: room.clone(),
            key: event.key.clone(),
        };
        let actions = self.actions_of(event);
        if actions.bar.is_empty() {
            return None;
        }
        let options_open = self.options_for.as_ref() == Some(&target);
        Some(bar_content(
            &target,
            event,
            &actions,
            options_open,
            &[],
            None,
        ))
    }

    /// A dialog to show over the room (the remove confirmation), if any.
    pub fn overlay(&self) -> Option<Element<'_, app::Message>> {
        self.pending_remove.as_ref()?;
        let tokens = theme::active();
        let placeholder = t!("w11-actions-remove-reason");
        let reason = Element::from(text_field(
            None,
            &self.remove_reason,
            &placeholder,
            |reason| wrap(Message::RemoveReason(reason)),
        ));
        let body = column![text(t!("w6-actions-remove-body")), reason].spacing(tokens.space.x2);
        let dialog = Dialog::new(t!("w6-actions-remove-title"), body)
            .primary(t!("w6-actions-remove"), Some(wrap(Message::ConfirmRemove)))
            .secondary(t!("w6-actions-cancel"), Some(wrap(Message::CancelRemove)))
            .destructive_primary(true);
        let base: Element<'_, app::Message> =
            Space::new().width(Length::Fill).height(Length::Fill).into();
        Some(modal::modal(
            base,
            dialog,
            Some(wrap(Message::CancelRemove)),
        ))
    }

    /// Closes the right-click menu and the options menu.
    fn close_menus(&mut self) {
        self.menu.close();
        self.menu_for = None;
        self.options_for = None;
    }
}

/// Wraps an action message as an app message, the way the room view forwards it.
fn wrap(message: Message) -> app::Message {
    app::Message::Room(crate::screens::room::Message::Action(message))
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

/// The hover action bar at its own size; `overhang` hangs it over the tile's top right corner.
/// `extra` is the extension entries of the options menu (see [`bar_button`]). `picker` is the
/// reaction picker, shown from the React button.
fn bar_content<'a>(
    target: &Target,
    event: &EventItem,
    actions: &Actions,
    options_open: bool,
    extra: &[MenuItem],
    mut picker: Option<Element<'a, app::Message>>,
) -> Element<'a, app::Message> {
    let tokens = theme::active();
    let padding = tokens.space.x1;
    let radius = tokens.radius.md;
    let background = tokens.colors.bg_canvas_default;
    let text_color = tokens.colors.text_primary;
    let border_color = tokens.colors.border_disabled;
    let buttons: Vec<Element<'a, app::Message>> = actions
        .bar
        .iter()
        .map(|action| {
            // Only the React button has a picker: it is taken there, once.
            let picker = match action {
                BarAction::ReactMore => picker.take(),
                _ => None,
            };
            bar_button(
                target,
                event,
                *action,
                &actions.menu,
                options_open,
                extra,
                picker,
            )
        })
        .collect();
    container(row(buttons).spacing(tokens.space.x0_5))
        .padding(padding)
        .style(move |_| container::Style {
            background: Some(background.into()),
            text_color: Some(text_color),
            border: Border {
                color: border_color,
                width: 1.0,
                radius: radius.into(),
            },
            ..container::Style::default()
        })
        .into()
}

/// One button of the bar. `menu` is the entry list of the options menu, built only while
/// that menu is open; `extra` are the extension entries appended to it. `picker` is the
/// reaction picker, used by the React button only: it opens from that button while set.
fn bar_button<'a>(
    target: &Target,
    event: &EventItem,
    action: BarAction,
    menu: &[MenuEntry],
    options_open: bool,
    extra: &[MenuItem],
    picker: Option<Element<'a, app::Message>>,
) -> Element<'a, app::Message> {
    match action {
        BarAction::React { emoji, label } => {
            let message = Message::React {
                target: target.clone(),
                reaction: emoji.to_owned(),
            };
            // The emoji font, in a square the size of the icons, so the quick reactions line up
            // with the icon buttons of the bar.
            let glyph = container(
                text(emoji)
                    .font(fonts::EMOJI)
                    .shaping(Shaping::Advanced)
                    .size(ICON_SIZE)
                    .line_height(LineHeight::Absolute(ICON_SIZE.into())),
            )
            .center_x(ICON_SIZE)
            .center_y(ICON_SIZE);
            let colour = theme::active().colors.icon_primary;
            tooltip::tooltip(
                accessible::labelled(
                    icon::trigger_around(glyph, colour, Some(wrap(message))),
                    &tr(label),
                ),
                &tr(label),
                Position::Top,
            )
        }
        BarAction::ReactMore => {
            // The picker opens as a popover beside this button: its trigger is the button, and
            // the press toggles the picker (a second press closes it).
            let label = t!("w11-actions-react");
            let trigger = accessible::labelled(
                icon::icon_trigger(
                    Icon::Reaction,
                    ICON_SIZE,
                    Some(wrap(Message::ReactMore(target.clone()))),
                ),
                &label,
            );
            let open = picker.is_some();
            let content = picker.unwrap_or_else(|| Space::new().into());
            tooltip::tooltip(
                menu::popover(
                    trigger,
                    content,
                    open,
                    app::Message::Room(crate::screens::room::Message::CloseReactionPicker),
                ),
                &label,
                Position::Top,
            )
        }
        BarAction::Reply => icon::icon_button_labelled_at(
            Icon::Reply,
            ICON_SIZE,
            Some(wrap(Message::Reply(target.clone()))),
            &t!("w6-actions-reply"),
            Position::Top,
        ),
        BarAction::ThreadReply => icon::icon_button_labelled_at(
            Icon::Threads,
            ICON_SIZE,
            Some(wrap(Message::ReplyInThread(target.clone()))),
            &t!("w6-action-thread"),
            Position::Top,
        ),
        BarAction::Edit => icon::icon_button_labelled_at(
            Icon::Edit,
            ICON_SIZE,
            Some(wrap(Message::Edit(target.clone()))),
            &t!("w6-actions-edit"),
            Position::Top,
        ),
        BarAction::Options => {
            let opened = target.clone();
            let items = if options_open {
                Menu::new(with_extensions(
                    menu_items(target, menu, event),
                    extra.to_vec(),
                ))
            } else {
                Menu::new(Vec::new())
            };
            tooltip::tooltip(
                options_button(items, options_open, move |open| {
                    wrap(Message::Options {
                        target: opened.clone(),
                        open,
                    })
                }),
                &t!("w6-actions-options"),
                Position::Top,
            )
        }
        BarAction::Retry => button::secondary(
            &t!("w6-actions-retry"),
            Some(wrap(Message::Retry(target.clone()))),
        )
        .into(),
        BarAction::Cancel => button::tertiary(
            &t!("w6-actions-cancel"),
            Some(wrap(Message::Cancel(target.clone()))),
        )
        .into(),
    }
}

/// The options button: its menu opens anchored to the button. The trigger is an icon trigger
/// (the look of the icon buttons); it is enabled, so its press is the menu's toggle.
fn options_button<'a>(
    items: Menu<app::Message>,
    open: bool,
    on_toggle: impl Fn(bool) -> app::Message + 'a,
) -> Element<'a, app::Message> {
    // The press is replaced by `menu_button`; it is set only for the enabled glyph colour.
    let trigger = icon::icon_trigger(Icon::OverflowHorizontal, ICON_SIZE, Some(on_toggle(!open)));
    menu::menu_button(trigger, items, open, true, on_toggle)
}

/// The menu of `entries` for `event`: the entries as items, in order.
fn menu_items(target: &Target, entries: &[MenuEntry], event: &EventItem) -> Vec<MenuItem> {
    entries
        .iter()
        .filter_map(|entry| menu_item(target, *entry, event))
        .collect()
}

/// The entries the message menu extensions add for `target`. A local echo has none: the
/// registry is keyed by remote event.
fn extension_items(ext: &Extensions, ctx: &ExtCtx<'_>, target: &Target) -> Vec<MenuItem> {
    match &target.key {
        EventKey::Remote(event) => ext.message_menu.menu_items(
            ctx,
            &MessageTarget {
                room: target.room.clone(),
                event: event.clone(),
            },
        ),
        EventKey::Local(_) => Vec::new(),
    }
}

/// The entries `own` of a menu, then `extra` after a separator when there are some.
fn with_extensions(mut own: Vec<MenuItem>, extra: Vec<MenuItem>) -> Vec<MenuItem> {
    if !extra.is_empty() {
        own.push(Item::Separator);
        own.extend(extra);
    }
    own
}

/// One entry of the menu. `None` when the event does not carry the payload the entry copies
/// (not reachable for the entries `actions_for` gives).
fn menu_item(target: &Target, entry: MenuEntry, event: &EventItem) -> Option<Item<app::Message>> {
    let item =
        |label: String, icon: Option<Icon>, message: Message, destructive: bool| Item::Action {
            label,
            icon,
            on_select: Some(wrap(message)),
            destructive,
        };
    Some(match entry {
        MenuEntry::Reply => item(
            t!("w6-actions-reply"),
            Some(Icon::Reply),
            Message::Reply(target.clone()),
            false,
        ),
        MenuEntry::ThreadReply => item(
            t!("w6-action-thread"),
            Some(Icon::Threads),
            Message::ReplyInThread(target.clone()),
            false,
        ),
        MenuEntry::Edit => item(
            t!("w6-actions-edit"),
            Some(Icon::Edit),
            Message::Edit(target.clone()),
            false,
        ),
        MenuEntry::CopyText => match &event.content {
            TimelineContent::Message(message) => item(
                t!("w6-actions-copy-text"),
                Some(Icon::Copy),
                Message::Copy(message.body.clone()),
                false,
            ),
            _ => return None,
        },
        MenuEntry::Quote => match &event.content {
            TimelineContent::Message(message) => item(
                t!("w11-actions-quote"),
                Some(Icon::Quote),
                Message::Quote(quote_text(&message.body)),
                false,
            ),
            _ => return None,
        },
        MenuEntry::CopyLink => match &event.key {
            EventKey::Remote(id) => item(
                t!("w6-actions-copy-link"),
                Some(Icon::Link),
                Message::Copy(event_link(&target.room, id)),
                false,
            ),
            EventKey::Local(_) => return None,
        },
        MenuEntry::Forward => item(
            t!("w11-action-forward"),
            Some(Icon::Share),
            Message::Forward(target.clone()),
            false,
        ),
        MenuEntry::Pin => item(
            t!("w11-action-pin"),
            Some(Icon::Pin),
            Message::Pin(target.clone()),
            false,
        ),
        MenuEntry::Unpin => item(
            t!("w11-action-unpin"),
            Some(Icon::Unpin),
            Message::Unpin(target.clone()),
            false,
        ),
        MenuEntry::ViewSource => item(
            t!("w11-action-view-source"),
            Some(Icon::Document),
            Message::ViewSource(target.clone()),
            false,
        ),
        MenuEntry::ViewEditHistory => item(
            t!("w11-action-edit-history"),
            None,
            Message::ViewEditHistory(target.clone()),
            false,
        ),
        MenuEntry::Report => item(
            t!("w11-action-report"),
            None,
            Message::Report {
                target: target.clone(),
                sender: event.sender.clone(),
            },
            false,
        ),
        MenuEntry::EditPoll => item(
            t!("w11-action-edit-poll"),
            Some(Icon::Edit),
            Message::EditPoll(target.clone()),
            false,
        ),
        MenuEntry::EndPoll => item(
            t!("w11-action-end-poll"),
            None,
            Message::EndPoll(target.clone()),
            false,
        ),
        MenuEntry::Remove => item(
            t!("w6-actions-remove"),
            Some(Icon::Delete),
            Message::AskRemove(target.clone()),
            true,
        ),
        MenuEntry::Retry => item(
            t!("w6-actions-retry"),
            None,
            Message::Retry(target.clone()),
            false,
        ),
        MenuEntry::Cancel => item(
            t!("w6-actions-cancel"),
            None,
            Message::Cancel(target.clone()),
            false,
        ),
        MenuEntry::Separator => return Some(Item::Separator),
    })
}

#[cfg(test)]
mod tests {
    use lattice_core::api::media::MediaRef;
    use lattice_core::api::timeline::{
        EventItem, EventKey, ImageInfo, MessageContent, MessageKind, Poll, PollAnswer, PollKind,
        SendState, StateChange, TimelineContent,
    };
    use lattice_core::api::{MxcUri, UserId};

    use super::*;
    use crate::extensions::Extension;
    use crate::screens::{call, extras};

    const ROOM: &str = "!room:example.org";

    fn room() -> RoomId {
        RoomId::from(ROOM)
    }

    /// A poll of two answers, open or ended.
    fn poll_of(ended: bool) -> Poll {
        let answer = |id: &str| PollAnswer {
            id: id.to_owned(),
            text: id.to_owned(),
            votes: 0,
        };
        Poll {
            question: "Lunch?".to_owned(),
            kind: PollKind::Disclosed,
            max_selections: 1,
            answers: vec![answer("a"), answer("b")],
            total_votes: 0,
            own_votes: Vec::new(),
            ended,
            edited: false,
        }
    }

    fn remote(id: &str, content: TimelineContent, own: bool) -> EventItem {
        EventItem {
            key: EventKey::Remote(EventId::from(id)),
            sender: UserId::from("@alice:example.org"),
            sender_name: None,
            sender_avatar: None,
            timestamp_ms: 0,
            is_own: own,
            content,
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
            redaction_pending: false,
        }
    }

    fn text_content(body: &str) -> TimelineContent {
        TimelineContent::Message(MessageContent {
            body: body.to_owned(),
            formatted_html: None,
            kind: MessageKind::Text,
        })
    }

    fn local_failed() -> EventItem {
        EventItem {
            key: EventKey::Local("txn-1".to_owned()),
            send_state: Some(SendState::Failed {
                recoverable: true,
                reason: "Network error".to_owned(),
            }),
            can_edit: false,
            can_reply: false,
            redaction_pending: false,
            ..remote("$unused", text_content("Lost message"), true)
        }
    }

    fn sticker() -> EventItem {
        remote(
            "$sticker",
            TimelineContent::Sticker {
                body: "wave".to_owned(),
                source: MediaRef {
                    uri: MxcUri::from("mxc://example.org/wave"),
                    source_json: "{}".to_owned(),
                },
            },
            true,
        )
    }

    fn target(event: &EventItem) -> Target {
        Target {
            room: room(),
            key: event.key.clone(),
        }
    }

    fn own_message() -> EventItem {
        remote("$own", text_content("Hello"), true)
    }

    fn other_message() -> EventItem {
        remote("$other", text_content("Hi"), false)
    }

    /// The labels of the items of a menu, separators as `---`.
    fn labels(menu: &[MenuItem]) -> Vec<String> {
        menu.iter()
            .map(|item| match item {
                Item::Action { label, .. } => label.clone(),
                Item::Separator => "---".to_owned(),
                #[allow(unreachable_patterns)]
                _ => String::new(),
            })
            .collect()
    }

    #[test]
    fn reply_queues_reply_intent() {
        let event = own_message();
        let mut state = State::default();
        state.update(Message::Reply(target(&event)));
        assert_eq!(state.take_intents(), vec![Intent::Reply(event.key.clone())]);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn quote_queues_quote_intent_with_the_quoted_text() {
        let mut state = State::default();
        let quote = quote_text("a\nb");
        state.update(Message::Quote(quote.clone()));
        assert_eq!(state.take_intents(), vec![Intent::Quote(quote)]);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn quote_prefixes_each_line_and_adds_a_blank_line() {
        assert_eq!(quote_text("a\nb"), "> a\n> b\n\n");
    }

    #[test]
    fn quote_is_in_the_menu_after_copy_text() {
        let event = own_message();
        let actions = actions_for(&event);
        let copy = actions
            .menu
            .iter()
            .position(|entry| *entry == MenuEntry::CopyText);
        let quote = actions
            .menu
            .iter()
            .position(|entry| *entry == MenuEntry::Quote);
        assert_eq!(quote, copy.map(|index| index + 1));
        let menu = menu_items(&target(&event), &actions.menu, &event);
        assert!(labels(&menu).contains(&"Quote".to_owned()));
    }

    #[test]
    fn reply_in_thread_action_queues_open_thread() {
        let event = own_message();
        let mut state = State::default();
        state.update(Message::ReplyInThread(target(&event)));
        assert_eq!(
            state.take_intents(),
            vec![Intent::OpenThread(EventId::from("$own"))]
        );
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn reply_in_thread_hidden_for_thread_replies() {
        let reply = EventItem {
            thread_root: Some(EventId::from("$root")),
            ..own_message()
        };
        let actions = actions_for(&reply);
        assert!(!actions.bar.contains(&BarAction::ThreadReply));
        assert!(!actions.menu.contains(&MenuEntry::ThreadReply));

        let actions = actions_for(&own_message());
        assert!(actions.bar.contains(&BarAction::ThreadReply));
        assert!(actions.menu.contains(&MenuEntry::ThreadReply));
    }

    #[test]
    fn edit_hidden_when_cannot_edit() {
        let other = EventItem {
            can_edit: false,
            ..other_message()
        };
        let actions = actions_for(&other);
        assert!(!actions.bar.contains(&BarAction::Edit));
        assert!(!actions.menu.contains(&MenuEntry::Edit));

        let actions = actions_for(&own_message());
        assert!(actions.bar.contains(&BarAction::Edit));
        assert!(actions.menu.contains(&MenuEntry::Edit));
    }

    #[test]
    fn bar_has_react_more_after_quick_reactions() {
        let actions = actions_for(&own_message());
        assert_eq!(actions.bar.len(), 3 + 1 + 4);
        assert!(matches!(actions.bar[0], BarAction::React { .. }));
        assert!(matches!(actions.bar[1], BarAction::React { .. }));
        assert!(matches!(actions.bar[2], BarAction::React { .. }));
        assert_eq!(actions.bar[3], BarAction::ReactMore);
        assert_eq!(actions.bar[4], BarAction::Reply);

        // A thread's replies have the same bar: quick reactions, then the React button.
        let reply = EventItem {
            thread_root: Some(EventId::from("$root")),
            ..own_message()
        };
        let thread = actions_in(&reply, &Surface::Thread(EventId::from("$root")));
        assert!(matches!(thread.bar[0], BarAction::React { .. }));
        assert!(thread.bar.contains(&BarAction::ReactMore));

        // Local echoes have no reactions at all.
        let local = local_failed();
        assert!(!actions_for(&local).bar.contains(&BarAction::ReactMore));
    }

    #[test]
    fn quick_reaction_queues_toggle() {
        let event = own_message();
        let mut state = State::default();
        state.update(Message::React {
            target: target(&event),
            reaction: "👍".to_owned(),
        });
        let outbox = state.take_outbox();
        assert_eq!(outbox.len(), 1);
        match &outbox[0] {
            Command::Timeline(TimelineCmd::ToggleReaction {
                room,
                key,
                reaction,
                ..
            }) => {
                assert_eq!(room, &self::room());
                assert_eq!(key, &event.key);
                assert_eq!(reaction, "👍");
            }
            other => panic!("unexpected command {other:?}"),
        }
    }

    #[test]
    fn remove_asks_confirmation() {
        let event = own_message();
        let mut state = State::default();
        state.update(Message::AskRemove(target(&event)));
        assert!(state.overlay().is_some());
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn confirm_remove_queues_redact() {
        let event = own_message();
        let mut state = State::default();
        state.update(Message::AskRemove(target(&event)));
        state.update(Message::ConfirmRemove);
        let outbox = state.take_outbox();
        assert_eq!(outbox.len(), 1);
        match &outbox[0] {
            Command::Timeline(TimelineCmd::Redact { key, reason, .. }) => {
                assert_eq!(key, &event.key);
                assert_eq!(reason, &None);
            }
            other => panic!("unexpected command {other:?}"),
        }
        assert!(state.overlay().is_none());
    }

    #[test]
    fn cancel_remove_queues_nothing() {
        let event = own_message();
        let mut state = State::default();
        state.update(Message::AskRemove(target(&event)));
        state.update(Message::CancelRemove);
        assert!(state.take_outbox().is_empty());
        assert!(state.overlay().is_none());
    }

    #[test]
    fn failed_local_echo_offers_retry() {
        let echo = local_failed();
        let actions = actions_for(&echo);
        assert_eq!(actions.bar, vec![BarAction::Retry, BarAction::Cancel]);
        assert!(actions.menu.contains(&MenuEntry::Retry));
        assert!(actions.menu.contains(&MenuEntry::Cancel));
        assert!(!actions.bar.contains(&BarAction::Options));
    }

    #[test]
    fn retry_and_cancel_queue_their_commands() {
        let echo = local_failed();
        let mut state = State::default();
        state.update(Message::Retry(target(&echo)));
        state.update(Message::Cancel(target(&echo)));
        let outbox = state.take_outbox();
        assert_eq!(outbox.len(), 2);
        match &outbox[0] {
            Command::Timeline(TimelineCmd::RetrySend { key, .. }) => assert_eq!(key, &echo.key),
            other => panic!("unexpected command {other:?}"),
        }
        match &outbox[1] {
            Command::Timeline(TimelineCmd::CancelSend { key, .. }) => assert_eq!(key, &echo.key),
            other => panic!("unexpected command {other:?}"),
        }
    }

    #[test]
    fn state_event_has_no_actions() {
        let state_event = remote(
            "$state",
            TimelineContent::State(StateChange::Topic(None)),
            true,
        );
        assert_eq!(actions_for(&state_event), Actions::default());
    }

    #[test]
    fn redacted_and_undecryptable_have_no_actions() {
        let redacted = remote("$redacted", TimelineContent::Redacted, false);
        let utd = remote(
            "$utd",
            TimelineContent::UnableToDecrypt {
                reason: "missing key".to_owned(),
                cause: lattice_core::api::crypto::UtdReason::Unknown,
            },
            false,
        );
        assert_eq!(actions_for(&redacted), Actions::default());
        assert_eq!(actions_for(&utd), Actions::default());
    }

    #[test]
    fn remove_is_hidden_on_others_events() {
        let actions = actions_for(&other_message());
        assert!(!actions.menu.contains(&MenuEntry::Remove));
        assert!(
            actions_for(&own_message())
                .menu
                .contains(&MenuEntry::Remove)
        );
    }

    #[test]
    fn copy_link_is_absent_for_local_echoes() {
        let actions = actions_for(&local_failed());
        assert!(!actions.menu.contains(&MenuEntry::CopyLink));
    }

    #[test]
    fn copy_link_uses_matrix_to() {
        assert_eq!(
            event_link(&room(), &EventId::from("$event")),
            "https://matrix.to/#/!room:example.org/$event"
        );
        let event = own_message();
        let actions = actions_for(&event);
        assert!(actions.menu.contains(&MenuEntry::CopyLink));
        let menu = menu_items(&target(&event), &actions.menu, &event);
        assert!(labels(&menu).contains(&"Copy link".to_owned()));
    }

    #[test]
    fn copy_gives_a_task() {
        let mut state = State::default();
        state.update(Message::Copy("text".to_owned()));
        assert!(state.take_task().is_some());
        assert!(state.take_task().is_none());
    }

    #[test]
    fn sticker_gets_the_bar_but_no_copy_text() {
        let event = sticker();
        let actions = actions_for(&event);
        assert!(!actions.bar.is_empty());
        assert!(!actions.menu.contains(&MenuEntry::CopyText));
        assert!(actions.menu.contains(&MenuEntry::CopyLink));
    }

    #[test]
    fn open_menu_clears_the_options_menu() {
        let event = own_message();
        let mut state = State::default();
        state.update(Message::Options {
            target: target(&event),
            open: true,
        });
        assert!(state.options_for.is_some());
        state.update(Message::OpenMenu {
            target: target(&event),
            at: Point::new(1.0, 2.0),
        });
        assert!(state.options_for.is_none());
        assert_eq!(state.menu_for, Some(target(&event)));
    }

    #[test]
    fn options_open_closes_the_context_menu() {
        let event = own_message();
        let mut state = State::default();
        state.update(Message::OpenMenu {
            target: target(&event),
            at: Point::new(1.0, 2.0),
        });
        state.update(Message::Options {
            target: target(&event),
            open: true,
        });
        assert!(state.menu_for.is_none());
        assert!(!state.menu.is_open());
        assert!(state.options_for.is_some());
    }

    #[test]
    fn options_close_only_clears_its_own_event() {
        let event = own_message();
        let other = other_message();
        let mut state = State::default();
        state.update(Message::Options {
            target: target(&event),
            open: true,
        });
        state.update(Message::Options {
            target: target(&other),
            open: false,
        });
        assert_eq!(state.options_for, Some(target(&event)));
        state.update(Message::Options {
            target: target(&event),
            open: false,
        });
        assert!(state.options_for.is_none());
    }

    /// A message menu extension with one entry, as a host registers it.
    struct TestMessageMenu;

    impl Extension<MessageTarget> for TestMessageMenu {
        fn key(&self) -> &'static str {
            "test.message_menu"
        }

        fn menu_items(&self, _ctx: &ExtCtx<'_>, _target: &MessageTarget) -> Vec<MenuItem> {
            vec![Item::Action {
                label: "Extra".to_owned(),
                icon: None,
                on_select: None,
                destructive: false,
            }]
        }
    }

    #[test]
    fn message_menu_appends_extension_items() {
        let event = own_message();
        let mut ext = Extensions::default();
        ext.message_menu.register(Box::new(TestMessageMenu));
        let extras = extras::State::default();
        let call = call::State;
        let ctx = ExtCtx {
            extras: &extras,
            call: &call,
        };
        let target = target(&event);
        let own = menu_items(&target, &actions_for(&event).menu, &event);
        let extra = extension_items(&ext, &ctx, &target);
        let items = with_extensions(
            menu_items(&target, &actions_for(&event).menu, &event),
            extra,
        );
        let mut expected = labels(&own);
        expected.extend(["---".to_owned(), "Extra".to_owned()]);
        assert_eq!(labels(&items), expected);
    }

    #[test]
    fn local_echo_menu_has_no_extension_items() {
        let echo = local_failed();
        let mut ext = Extensions::default();
        ext.message_menu.register(Box::new(TestMessageMenu));
        let extras = extras::State::default();
        let call = call::State;
        let ctx = ExtCtx {
            extras: &extras,
            call: &call,
        };
        assert!(extension_items(&ext, &ctx, &target(&echo)).is_empty());
    }

    #[test]
    fn forget_room_closes_every_menu_and_confirmation() {
        let event = own_message();
        let mut state = State::default();
        state.update(Message::AskRemove(target(&event)));
        state.update(Message::OpenMenu {
            target: target(&other_message()),
            at: Point::new(1.0, 2.0),
        });
        state.forget_room();
        assert!(state.overlay().is_none());
        assert!(state.menu_for.is_none());
        assert!(state.options_for.is_none());
        assert!(!state.menu.is_open());
    }

    #[test]
    fn menu_offers_forward_source_report_for_others() {
        let event = other_message();
        let actions = actions_for(&event);
        assert!(actions.menu.contains(&MenuEntry::Forward));
        assert!(actions.menu.contains(&MenuEntry::ViewSource));
        assert!(actions.menu.contains(&MenuEntry::Report));
        assert!(actions.menu.contains(&MenuEntry::Pin));
        assert!(!actions.menu.contains(&MenuEntry::Remove));
        let menu = menu_items(&target(&event), &actions.menu, &event);
        assert_eq!(
            labels(&menu),
            vec![
                "Reply".to_owned(),
                "Reply in thread".to_owned(),
                "Copy text".to_owned(),
                "Quote".to_owned(),
                "Copy link".to_owned(),
                "Forward".to_owned(),
                "Pin".to_owned(),
                "View source".to_owned(),
                "---".to_owned(),
                "Report".to_owned(),
            ]
        );
    }

    #[test]
    fn own_message_has_no_report() {
        let actions = actions_for(&own_message());
        assert!(actions.menu.contains(&MenuEntry::Forward));
        assert!(actions.menu.contains(&MenuEntry::ViewSource));
        assert!(actions.menu.contains(&MenuEntry::Remove));
        assert!(!actions.menu.contains(&MenuEntry::Report));
    }

    #[test]
    fn local_echo_has_none() {
        let actions = actions_for(&local_failed());
        assert!(!actions.menu.contains(&MenuEntry::Forward));
        assert!(!actions.menu.contains(&MenuEntry::ViewSource));
        assert!(!actions.menu.contains(&MenuEntry::Report));
    }

    #[test]
    fn forward_and_report_queue_message_intents() {
        let event = other_message();
        let mut state = State::default();
        state.update(Message::Forward(target(&event)));
        state.update(Message::Report {
            target: target(&event),
            sender: UserId::from("@alice:example.org"),
        });
        assert_eq!(
            state.take_intents(),
            vec![
                Intent::Forward(MessageRef {
                    room: room(),
                    event: EventId::from("$other"),
                    thread: None,
                }),
                Intent::Report {
                    message: MessageRef {
                        room: room(),
                        event: EventId::from("$other"),
                        thread: None,
                    },
                    sender: UserId::from("@alice:example.org"),
                },
            ]
        );
    }

    #[test]
    fn local_echo_forward_queues_nothing() {
        let mut state = State::default();
        state.update(Message::Forward(target(&local_failed())));
        assert!(state.take_intents().is_empty());
    }

    #[test]
    fn forward_offered_for_media_sticker_poll() {
        let image = remote(
            "$image",
            TimelineContent::Message(MessageContent {
                body: "photo.png".to_owned(),
                formatted_html: None,
                kind: MessageKind::Image(ImageInfo {
                    source: MediaRef {
                        uri: MxcUri::from("mxc://example.org/photo"),
                        source_json: "{}".to_owned(),
                    },
                    thumbnail: None,
                    width: None,
                    height: None,
                    blurhash: None,
                    mimetype: None,
                }),
            }),
            false,
        );
        let poll = remote("$poll", TimelineContent::Poll(poll_of(false)), false);
        for event in [&image, &sticker(), &poll] {
            let actions = actions_for(event);
            assert!(
                actions.menu.contains(&MenuEntry::Forward),
                "forward expected on {:?}",
                event.key
            );
        }
        let other = remote(
            "$other_unsupported",
            TimelineContent::Unsupported {
                description: "m.call.invite".to_owned(),
            },
            false,
        );
        assert!(actions_for(&other).menu.is_empty());
    }

    #[test]
    fn own_open_poll_offers_end_poll_before_the_separator() {
        let event = remote("$poll", TimelineContent::Poll(poll_of(false)), true);
        let actions = actions_for(&event);
        assert!(actions.menu.contains(&MenuEntry::EndPoll));
        let end = actions.menu.iter().position(|e| *e == MenuEntry::EndPoll);
        let rule = actions.menu.iter().position(|e| *e == MenuEntry::Separator);
        assert!(end < rule);
    }

    #[test]
    fn ended_or_others_poll_has_no_end_poll() {
        let ended = remote("$poll", TimelineContent::Poll(poll_of(true)), true);
        assert!(!actions_for(&ended).menu.contains(&MenuEntry::EndPoll));
        let others = remote("$poll", TimelineContent::Poll(poll_of(false)), false);
        assert!(!actions_for(&others).menu.contains(&MenuEntry::EndPoll));
    }

    /// A poll of two answers, open, with the given number of votes, sent by the user.
    fn own_poll_with_votes(total_votes: u64) -> EventItem {
        let mut poll = poll_of(false);
        poll.total_votes = total_votes;
        remote("$poll", TimelineContent::Poll(poll), true)
    }

    #[test]
    fn own_poll_without_votes_offers_edit_poll_before_end_poll() {
        let event = own_poll_with_votes(0);
        let actions = actions_for(&event);
        let edit = actions.menu.iter().position(|e| *e == MenuEntry::EditPoll);
        let end = actions.menu.iter().position(|e| *e == MenuEntry::EndPoll);
        assert!(edit.is_some());
        assert!(edit < end, "{:?}", actions.menu);
    }

    #[test]
    fn edit_poll_is_hidden_once_voted_ended_or_not_own() {
        let voted = own_poll_with_votes(3);
        assert!(!actions_for(&voted).menu.contains(&MenuEntry::EditPoll));
        let ended = remote("$poll", TimelineContent::Poll(poll_of(true)), true);
        assert!(!actions_for(&ended).menu.contains(&MenuEntry::EditPoll));
        let others = remote("$poll", TimelineContent::Poll(poll_of(false)), false);
        assert!(!actions_for(&others).menu.contains(&MenuEntry::EditPoll));
    }

    #[test]
    fn edit_poll_is_offered_in_a_thread_only_without_votes() {
        let root = Surface::Thread(EventId::from("$root"));
        let event = own_poll_with_votes(0);
        assert!(
            actions_in(&event, &root)
                .menu
                .contains(&MenuEntry::EditPoll)
        );
        let voted = own_poll_with_votes(1);
        assert!(
            !actions_in(&voted, &root)
                .menu
                .contains(&MenuEntry::EditPoll)
        );
    }

    #[test]
    fn edit_poll_queues_the_edit_poll_intent() {
        let event = own_poll_with_votes(0);
        let mut state = State::default();
        state.update(Message::EditPoll(target(&event)));
        assert_eq!(
            state.take_intents(),
            vec![Intent::EditPoll(MessageRef {
                room: room(),
                event: EventId::from("$poll"),
                thread: None,
            })]
        );
    }

    #[test]
    fn end_poll_is_offered_in_a_thread() {
        let root = EventId::from("$root");
        let event = remote("$poll", TimelineContent::Poll(poll_of(false)), true);
        let actions = actions_in(&event, &Surface::Thread(root));
        let source = actions
            .menu
            .iter()
            .position(|e| *e == MenuEntry::ViewSource);
        let edit = actions.menu.iter().position(|e| *e == MenuEntry::EditPoll);
        let end = actions.menu.iter().position(|e| *e == MenuEntry::EndPoll);
        assert_eq!(edit, source.map(|at| at + 1), "{:?}", actions.menu);
        assert_eq!(end, edit.map(|at| at + 1), "{:?}", actions.menu);
    }

    #[test]
    fn end_poll_is_not_offered_on_others_or_ended_polls_in_a_thread() {
        let root = Surface::Thread(EventId::from("$root"));
        let others = remote("$poll", TimelineContent::Poll(poll_of(false)), false);
        assert!(
            !actions_in(&others, &root)
                .menu
                .contains(&MenuEntry::EndPoll)
        );
        let ended = remote("$poll", TimelineContent::Poll(poll_of(true)), true);
        assert!(!actions_in(&ended, &root).menu.contains(&MenuEntry::EndPoll));
    }

    #[test]
    fn end_poll_in_a_thread_queues_the_intent_with_the_root() {
        let root = EventId::from("$root");
        let event = remote("$poll", TimelineContent::Poll(poll_of(false)), true);
        let mut state = State::default();
        state.set_thread(root.clone());
        state.update(Message::EndPoll(target(&event)));
        assert_eq!(
            state.take_intents(),
            vec![Intent::EndPoll(MessageRef {
                room: room(),
                event: EventId::from("$poll"),
                thread: Some(root),
            })]
        );
    }

    #[test]
    fn end_poll_queues_the_end_poll_intent() {
        let event = remote("$poll", TimelineContent::Poll(poll_of(false)), true);
        let mut state = State::default();
        state.update(Message::EndPoll(target(&event)));
        assert_eq!(
            state.take_intents(),
            vec![Intent::EndPoll(MessageRef {
                room: room(),
                event: EventId::from("$poll"),
                thread: None,
            })]
        );
    }

    #[test]
    fn menu_offers_forward_source_report_in_thread() {
        let root = EventId::from("$root");
        let surface = Surface::Thread(root.clone());
        let event = other_message();
        let actions = actions_in(&event, &surface);
        assert!(actions.menu.contains(&MenuEntry::Forward));
        assert!(actions.menu.contains(&MenuEntry::ViewSource));
        assert!(actions.menu.contains(&MenuEntry::Report));
        assert!(actions.menu.contains(&MenuEntry::Reply));
        assert!(!actions.menu.contains(&MenuEntry::ThreadReply));
        assert!(!actions.menu.contains(&MenuEntry::Remove));
        let menu = menu_items(&target(&event), &actions.menu, &event);
        assert_eq!(
            labels(&menu),
            vec![
                "Reply".to_owned(),
                "Copy text".to_owned(),
                "Quote".to_owned(),
                "Copy link".to_owned(),
                "Forward".to_owned(),
                "Pin".to_owned(),
                "View source".to_owned(),
                "---".to_owned(),
                "Report".to_owned(),
            ]
        );

        let mut state = State::default();
        state.set_thread(root.clone());
        state.update(Message::Forward(target(&event)));
        state.update(Message::ViewSource(target(&event)));
        assert_eq!(
            state.take_intents(),
            vec![
                Intent::Forward(MessageRef {
                    room: room(),
                    event: EventId::from("$other"),
                    thread: Some(root.clone()),
                }),
                Intent::ViewSource(MessageRef {
                    room: room(),
                    event: EventId::from("$other"),
                    thread: Some(root),
                }),
            ]
        );
    }

    /// A message of alice, edited or not.
    fn edited_message(edited: bool) -> EventItem {
        EventItem {
            edited,
            ..other_message()
        }
    }

    #[test]
    fn edit_history_offered_only_for_edited_remote_events() {
        let edited = edited_message(true);
        let actions = actions_for(&edited);
        assert!(actions.menu.contains(&MenuEntry::ViewEditHistory));
        let menu = menu_items(&target(&edited), &actions.menu, &edited);
        assert_eq!(
            labels(&menu),
            vec![
                "Reply".to_owned(),
                "Reply in thread".to_owned(),
                "Copy text".to_owned(),
                "Quote".to_owned(),
                "Copy link".to_owned(),
                "Forward".to_owned(),
                "Pin".to_owned(),
                "View source".to_owned(),
                "View edit history".to_owned(),
                "---".to_owned(),
                "Report".to_owned(),
            ]
        );

        let plain = edited_message(false);
        assert!(
            !actions_for(&plain)
                .menu
                .contains(&MenuEntry::ViewEditHistory)
        );
        let local = EventItem {
            key: EventKey::Local("txn-1".to_owned()),
            edited: true,
            ..local_failed()
        };
        assert!(
            !actions_for(&local)
                .menu
                .contains(&MenuEntry::ViewEditHistory)
        );
    }

    #[test]
    fn edit_history_offered_in_a_thread_only_for_edited_replies() {
        let surface = Surface::Thread(EventId::from("$root"));
        let actions = actions_in(&edited_message(true), &surface);
        let source = actions
            .menu
            .iter()
            .position(|e| *e == MenuEntry::ViewSource);
        let history = actions
            .menu
            .iter()
            .position(|e| *e == MenuEntry::ViewEditHistory);
        assert_eq!(history, source.map(|at| at + 1), "{:?}", actions.menu);
        assert!(
            !actions_in(&edited_message(false), &surface)
                .menu
                .contains(&MenuEntry::ViewEditHistory)
        );
    }

    #[test]
    fn view_edit_history_queues_the_intent_with_the_thread_root() {
        let event = edited_message(true);
        let mut state = State::default();
        state.update(Message::ViewEditHistory(target(&event)));
        assert_eq!(
            state.take_intents(),
            vec![Intent::EditHistory(MessageRef {
                room: room(),
                event: EventId::from("$other"),
                thread: None,
            })]
        );

        let root = EventId::from("$root");
        state.set_thread(root.clone());
        state.update(Message::ViewEditHistory(target(&event)));
        assert_eq!(
            state.take_intents(),
            vec![Intent::EditHistory(MessageRef {
                room: room(),
                event: EventId::from("$other"),
                thread: Some(root),
            })]
        );
    }

    #[test]
    fn own_thread_reply_has_no_report_in_thread() {
        let actions = actions_in(&own_message(), &Surface::Thread(EventId::from("$root")));
        assert!(actions.menu.contains(&MenuEntry::Forward));
        assert!(!actions.menu.contains(&MenuEntry::Report));
        assert!(actions.menu.contains(&MenuEntry::Remove));
    }

    #[test]
    fn thread_hover_bar_has_quick_reactions_react_more_and_edit() {
        let root = EventId::from("$root");
        let surface = Surface::Thread(root);
        let event = own_message();
        let actions = actions_in(&event, &surface);
        assert!(matches!(actions.bar[0], BarAction::React { .. }));
        assert!(actions.bar.contains(&BarAction::ReactMore));
        assert!(actions.bar.contains(&BarAction::Edit));
        assert!(actions.bar.contains(&BarAction::Options));
        assert!(!actions.bar.contains(&BarAction::ThreadReply));
        assert!(!actions.menu.contains(&MenuEntry::ThreadReply));

        // Others' replies can be reacted to, but not edited.
        let other = actions_in(&other_message(), &surface);
        assert!(other.bar.contains(&BarAction::ReactMore));
        assert!(!other.bar.contains(&BarAction::Edit));
    }

    #[test]
    fn pin_is_offered_on_remote_events_only() {
        assert!(actions_for(&other_message()).menu.contains(&MenuEntry::Pin));
        assert!(actions_for(&own_message()).menu.contains(&MenuEntry::Pin));
        assert!(!actions_for(&local_failed()).menu.contains(&MenuEntry::Pin));
    }

    #[test]
    fn pin_queues_the_pin_command() {
        let event = other_message();
        let mut state = State::default();
        state.update(Message::Pin(target(&event)));
        let commands = state.take_outbox();
        assert_eq!(commands.len(), 1, "{commands:?}");
        assert!(matches!(
            &commands[0],
            Command::Rooms(RoomsCmd::PinEvent { room: pinned, event, .. })
                if *pinned == room() && *event == EventId::from("$other")
        ));
        assert!(state.take_intents().is_empty());
    }

    #[test]
    fn pinned_event_offers_unpin_instead_of_pin() {
        let event = other_message();
        let mut state = State::default();
        state.set_pinned(HashSet::from([EventId::from("$other")]));
        let menu = state.actions_of(&event).menu;
        assert!(menu.contains(&MenuEntry::Unpin));
        assert!(!menu.contains(&MenuEntry::Pin));

        // Another event in the same room keeps Pin.
        let other = own_message();
        let menu = state.actions_of(&other).menu;
        assert!(menu.contains(&MenuEntry::Pin));
        assert!(!menu.contains(&MenuEntry::Unpin));
    }

    #[test]
    fn unpin_queues_the_unpin_command() {
        let event = other_message();
        let mut state = State::default();
        state.set_pinned(HashSet::from([EventId::from("$other")]));
        state.update(Message::Unpin(target(&event)));
        let commands = state.take_outbox();
        assert_eq!(commands.len(), 1, "{commands:?}");
        assert!(matches!(
            &commands[0],
            Command::Rooms(RoomsCmd::UnpinEvent { room: unpinned, event, .. })
                if *unpinned == room() && *event == EventId::from("$other")
        ));
        assert!(state.take_intents().is_empty());
    }

    /// The reason of the redaction the confirmation queued, after `reason` was typed.
    fn redaction_reason(reason: &str) -> Option<String> {
        let event = own_message();
        let mut state = State::default();
        state.update(Message::AskRemove(target(&event)));
        state.update(Message::RemoveReason(reason.to_owned()));
        state.update(Message::ConfirmRemove);
        match state.take_outbox().as_slice() {
            [Command::Timeline(TimelineCmd::Redact { reason, .. })] => reason.clone(),
            other => panic!("unexpected commands {other:?}"),
        }
    }

    #[test]
    fn remove_with_a_reason_redacts_with_it() {
        assert_eq!(
            redaction_reason("  spam  "),
            Some("spam".to_owned()),
            "trimmed"
        );
    }

    #[test]
    fn remove_without_a_reason_redacts_with_none() {
        assert_eq!(redaction_reason(""), None);
        assert_eq!(redaction_reason("   "), None);
    }

    #[test]
    fn cancel_and_a_new_ask_clear_the_typed_reason() {
        let event = own_message();
        let mut state = State::default();
        state.update(Message::AskRemove(target(&event)));
        state.update(Message::RemoveReason("spam".to_owned()));
        state.update(Message::CancelRemove);
        assert_eq!(state.remove_reason, "");
        state.update(Message::RemoveReason("spam".to_owned()));
        state.update(Message::AskRemove(target(&event)));
        assert_eq!(state.remove_reason, "");
        assert!(state.take_outbox().is_empty());
    }
}
