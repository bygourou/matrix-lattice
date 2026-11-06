//! Timeline tiles (W6): one element per timeline item.
//!
//! Membership and profile events in a row are grouped under one summary line with an
//! Expand / Collapse button (`summary`). State events are one-line notices (`state`);
//! undecryptable and redacted events have their own notice (`notice`); messages get a
//! placeholder until 6.4b1 (`message`). Every event tile is followed by the W0.7 tile
//! overlays. The room view calls `regroup` after each diff and `view` for each visible row.

mod decorations;
mod message;
mod notice;
mod state;
mod summary;

use std::collections::HashSet;

use iced::widget::{Column, column, container, row, text};
use iced::{Element, Task};
use lattice_core::api::timeline::{
    EventItem, EventKey, TimelineContent, TimelineItem, TimelineItemId, TimelineItemKind,
    VirtualItem,
};
use lattice_core::api::{Command, Event, RoomId};

use crate::app;
use crate::extensions::{ExtCtx, Extensions, TileTarget};
use crate::screens::room;
use crate::t;
use crate::theme::{self, Tokens};
use crate::widgets::button;
use crate::widgets::time::{local_zone, now_ms};

/// Tile state: the membership groups and which of them are expanded.
#[derive(Debug, Default)]
pub struct State {
    groups: summary::Groups,
    /// Ids of every row of the expanded groups. A group is expanded when its rows are in
    /// this set, so it stays expanded when a diff changes its extent (rows prepended,
    /// appended, or split by a message).
    expanded: HashSet<TimelineItemId>,
    /// The room of the timeline, set by `sync`.
    room: Option<RoomId>,
    /// Commands to send to the core, taken by the room view after each update.
    outbox: Vec<Command>,
}

/// Tile messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// Expands or collapses the group whose first row has this id.
    ToggleGroup(TimelineItemId),
    /// A click on a decoration of a message tile (6.4c2).
    Decoration(decorations::Message),
}

impl State {
    /// Handles a message.
    pub fn update(&mut self, message: Message) {
        match message {
            Message::Decoration(m) => {
                if let Some(room) = &self.room {
                    self.outbox.push(decorations::command(m, room));
                }
            }
            Message::ToggleGroup(first) => {
                let Some(run) = self
                    .groups
                    .group_of(&first)
                    .filter(|run| run.first == first)
                else {
                    return;
                };
                if self.expanded.contains(&first) {
                    for id in &run.ids {
                        self.expanded.remove(id);
                    }
                } else {
                    self.expanded.extend(run.ids.iter().cloned());
                }
            }
        }
    }

    /// Updates the tiles after the timeline of `room` changed: the groups, and the work the
    /// new rows need. The room view calls it after each diff with the whole list.
    pub fn sync(&mut self, items: &[TimelineItem], room: &RoomId) -> Task<Message> {
        self.room = Some(room.clone());
        self.regroup(items);
        Task::none()
    }

    /// Applies a core event.
    pub fn on_event(&mut self, event: &Event) -> Task<Message> {
        let _ = event;
        Task::none()
    }

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Forgets everything of the previous room (the room view switched rooms).
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Recomputes the groups of consecutive membership / profile events from the whole list.
    /// The room view calls it after each diff. A group stays expanded when any of its rows
    /// was in an expanded group before; the expanded set is rebuilt from the groups found.
    pub fn regroup(&mut self, items: &[TimelineItem]) {
        let groups = summary::Groups::new(items);
        let previous = std::mem::take(&mut self.expanded);
        for run in groups.runs() {
            if run.ids.iter().any(|id| previous.contains(id)) {
                self.expanded.extend(run.ids.iter().cloned());
            }
        }
        self.groups = groups;
    }

    /// Whether the row is hidden: a row of a collapsed group other than its first row.
    fn is_hidden(&self, item: &TimelineItem) -> bool {
        match self.groups.group_of(&item.id) {
            Some(run) => run.first != item.id && !self.expanded.contains(&run.first),
            None => false,
        }
    }

    /// Renders the tile of `item` in `room`, with the W0.7 tile overlays. Returns an empty
    /// element for a row hidden in a collapsed group.
    pub fn view<'a>(
        &'a self,
        item: &'a TimelineItem,
        room: &'a RoomId,
        ext: &'a Extensions,
        ctx: &ExtCtx<'a>,
    ) -> Element<'a, app::Message> {
        if self.is_hidden(item) {
            return Column::new().into();
        }
        let tokens = theme::active();
        match &item.kind {
            TimelineItemKind::Virtual(separator) => virtual_row(separator, &tokens),
            TimelineItemKind::Event(event) => match self.groups.group_of(&item.id) {
                None => own_row(event, room, ext, ctx, &tokens),
                Some(run) if run.first == item.id => {
                    let open = self.expanded.contains(&item.id);
                    let header = header(&summary::text(run), &item.id, open, &tokens);
                    if open {
                        column![header, own_row(event, room, ext, ctx, &tokens)].into()
                    } else {
                        // Only the overlays of the first row are drawn under the header. The
                        // rows hidden by the collapsed group get no tile, so their overlays
                        // are not drawn either.
                        column![header, overlays_only(event, room, ext, ctx)].into()
                    }
                }
                Some(_) => own_row(event, room, ext, ctx, &tokens),
            },
        }
    }
}

/// Wraps a tile message as an app message, the way the room view forwards it.
fn wrap(message: Message) -> app::Message {
    app::Message::Room(room::Message::Tile(message))
}

/// The row of a timeline separator: a day, the read marker or the beginning of the room.
fn virtual_row<'a>(separator: &VirtualItem, tokens: &Tokens) -> Element<'a, app::Message> {
    match separator {
        VirtualItem::DayDivider { timestamp_ms } => notice::centred(
            notice::day_label(*timestamp_ms, now_ms(), &local_zone()),
            tokens,
        ),
        VirtualItem::ReadMarker => notice::centred(t!("w6-tile-read-marker"), tokens),
        VirtualItem::TimelineStart => notice::centred(t!("w6-tile-timeline-start"), tokens),
    }
}

/// The summary line of a group, with the button that expands or collapses it.
fn header<'a>(
    summary: &str,
    first: &TimelineItemId,
    open: bool,
    tokens: &Tokens,
) -> Element<'a, app::Message> {
    let label = if open {
        t!("w6-tile-collapse")
    } else {
        t!("w6-tile-expand")
    };
    let toggle = button::link(&label, Some(wrap(Message::ToggleGroup(first.clone()))));
    let line = row![
        text(summary.to_owned())
            .size(tokens.font.size_body_sm)
            .color(tokens.colors.text_secondary),
        toggle,
    ]
    .spacing(tokens.space.x2);
    container(line).padding(tokens.space.x1).into()
}

/// One event drawn on its own, followed by the tile overlays of its target.
fn own_row<'a>(
    event: &EventItem,
    room: &RoomId,
    ext: &'a Extensions,
    ctx: &ExtCtx<'a>,
    tokens: &Tokens,
) -> Element<'a, app::Message> {
    let main = match notice_text(event) {
        Some((line, detail)) => notice::view(line, detail, tokens),
        None => message::view(event, tokens),
    };
    with_overlays(main, event, room, ext, ctx, is_redacted(event))
}

/// The text of an event drawn as a notice: its line and its optional detail. `None` for the
/// messages, which `message` draws.
fn notice_text(event: &EventItem) -> Option<(String, Option<String>)> {
    let notice = match &event.content {
        TimelineContent::Message(_) | TimelineContent::Sticker { .. } => return None,
        TimelineContent::Redacted => (t!("w6-tile-redacted"), None),
        TimelineContent::UnableToDecrypt { reason, cause } => notice::utd(cause, reason),
        TimelineContent::Membership(_)
        | TimelineContent::ProfileChange(_)
        | TimelineContent::State(_) => (state::line(event), state::detail(event)),
        TimelineContent::Unsupported { description } => {
            (t!("w6-tile-unsupported"), notice::detail_of(description))
        }
        TimelineContent::Invalid { event_type, .. } => {
            (t!("w6-tile-unsupported"), notice::detail_of(event_type))
        }
    };
    Some(notice)
}

fn is_redacted(event: &EventItem) -> bool {
    matches!(event.content, TimelineContent::Redacted)
}

/// Adds the W0.7 tile overlays of the event below its tile. Local echoes have no event id yet
/// and get no overlays.
fn with_overlays<'a>(
    main: Element<'a, app::Message>,
    event: &EventItem,
    room: &RoomId,
    ext: &'a Extensions,
    ctx: &ExtCtx<'a>,
    redacted: bool,
) -> Element<'a, app::Message> {
    let EventKey::Remote(id) = &event.key else {
        return main;
    };
    let target = TileTarget {
        room: room.clone(),
        event: id.clone(),
        redacted,
    };
    let mut column = Column::new().push(main);
    for overlay in ext.tile_overlays.views(ctx, &target) {
        column = column.push(overlay);
    }
    column.into()
}

/// The tile overlays of an event, without its tile: the first row of a collapsed group.
fn overlays_only<'a>(
    event: &EventItem,
    room: &RoomId,
    ext: &'a Extensions,
    ctx: &ExtCtx<'a>,
) -> Element<'a, app::Message> {
    with_overlays(
        Column::new().into(),
        event,
        room,
        ext,
        ctx,
        is_redacted(event),
    )
}

#[cfg(test)]
pub(crate) mod testing {
    //! Timeline rows for the tests of the tiles.

    use std::sync::atomic::{AtomicUsize, Ordering};

    use lattice_core::api::timeline::{
        EventItem, EventKey, TimelineContent, TimelineItem, TimelineItemId, TimelineItemKind,
    };
    use lattice_core::api::{EventId, UserId};

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    /// A row of `sender` (display name `sender_name`) with a fresh id.
    pub fn item(sender: &str, sender_name: Option<&str>, content: TimelineContent) -> TimelineItem {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        item_with_id(&format!("item-{n}"), sender, sender_name, content)
    }

    /// A row of `sender` with the given id.
    pub fn item_with_id(
        id: &str,
        sender: &str,
        sender_name: Option<&str>,
        content: TimelineContent,
    ) -> TimelineItem {
        TimelineItem {
            id: TimelineItemId(id.to_owned()),
            kind: TimelineItemKind::Event(Box::new(EventItem {
                key: EventKey::Remote(EventId::from(format!("${id}"))),
                sender: UserId::from(sender),
                sender_name: sender_name.map(str::to_owned),
                sender_avatar: None,
                timestamp_ms: 0,
                is_own: false,
                content,
                reactions: Vec::new(),
                read_by: Vec::new(),
                send_state: None,
                edited: false,
                in_reply_to: None,
                thread_root: None,
                thread_summary: None,
                shield: None,
                can_edit: false,
                can_reply: false,
            })),
        }
    }
}

#[cfg(test)]
mod tests {
    use lattice_core::api::UserId;
    use lattice_core::api::timeline::{
        MembershipChange, MembershipKind, MessageContent, MessageKind, TimelineContent, VirtualItem,
    };

    use super::testing::item;
    use super::*;

    fn joined(user: &str) -> TimelineItem {
        item(
            "@actor:x",
            None,
            TimelineContent::Membership(MembershipChange {
                user: UserId::from(user),
                change: MembershipKind::Joined,
                reason: None,
                user_name: None,
            }),
        )
    }

    fn items() -> Vec<TimelineItem> {
        vec![joined("@a:x"), joined("@b:x"), joined("@c:x")]
    }

    fn message() -> TimelineItem {
        item("@carol:x", None, TimelineContent::Redacted)
    }

    fn event_of(item: &TimelineItem) -> &EventItem {
        match &item.kind {
            TimelineItemKind::Event(event) => event,
            TimelineItemKind::Virtual(_) => panic!("not an event"),
        }
    }

    #[test]
    fn toggle_expands_then_collapses() {
        let items = items();
        let mut state = State::default();
        state.regroup(&items);
        let first = items[0].id.clone();
        state.update(Message::ToggleGroup(first.clone()));
        assert!(state.expanded.contains(&first));
        state.update(Message::ToggleGroup(first.clone()));
        assert!(!state.expanded.contains(&first));
    }

    #[test]
    fn collapsed_group_hides_all_but_its_first_row() {
        let items = items();
        let mut state = State::default();
        state.regroup(&items);
        assert!(!state.is_hidden(&items[0]));
        assert!(state.is_hidden(&items[1]));
        assert!(state.is_hidden(&items[2]));
        state.update(Message::ToggleGroup(items[0].id.clone()));
        assert!(!state.is_hidden(&items[1]));
        assert!(!state.is_hidden(&items[2]));
    }

    #[test]
    fn regroup_drops_the_expanded_groups_that_are_gone() {
        let items = items();
        let mut state = State::default();
        state.regroup(&items);
        state.update(Message::ToggleGroup(items[0].id.clone()));
        // None of the rows is left: the group no longer exists.
        state.regroup(&[message()]);
        assert!(state.expanded.is_empty());
    }

    #[test]
    fn regroup_keeps_an_expanded_group_that_grew() {
        let items = items();
        let mut state = State::default();
        state.regroup(&items[..2]);
        state.update(Message::ToggleGroup(items[0].id.clone()));
        state.regroup(&items);
        assert!(state.expanded.contains(&items[0].id));
        assert!(state.expanded.contains(&items[2].id));
    }

    #[test]
    fn prepend_to_an_expanded_run_keeps_it_expanded() {
        // Back-pagination adds a row above the expanded run.
        let items = items();
        let mut state = State::default();
        state.regroup(&items[1..]);
        state.update(Message::ToggleGroup(items[1].id.clone()));
        state.regroup(&items);
        assert!(state.expanded.contains(&items[0].id));
        assert!(!state.is_hidden(&items[0]));
        assert!(!state.is_hidden(&items[1]));
        assert!(!state.is_hidden(&items[2]));
    }

    #[test]
    fn a_message_splitting_an_expanded_run_keeps_both_parts_expanded() {
        let items = vec![
            joined("@a:x"),
            joined("@b:x"),
            joined("@c:x"),
            joined("@d:x"),
        ];
        let mut state = State::default();
        state.regroup(&items);
        state.update(Message::ToggleGroup(items[0].id.clone()));
        let split = vec![
            items[0].clone(),
            items[1].clone(),
            message(),
            items[2].clone(),
            items[3].clone(),
        ];
        state.regroup(&split);
        for row in [&items[0], &items[1], &items[2], &items[3]] {
            assert!(!state.is_hidden(row), "{:?} hidden", row.id);
        }
    }

    #[test]
    fn notice_text_dispatches_the_non_message_contents() {
        let unsupported = item(
            "@a:x",
            None,
            TimelineContent::Unsupported {
                description: "m.custom".to_owned(),
            },
        );
        let invalid = item(
            "@a:x",
            None,
            TimelineContent::Invalid {
                event_type: "m.broken".to_owned(),
                error: "bad json".to_owned(),
            },
        );
        let utd = item(
            "@a:x",
            None,
            TimelineContent::UnableToDecrypt {
                reason: "no key".to_owned(),
                cause: lattice_core::api::crypto::UtdReason::Unknown,
            },
        );
        let text_message = item(
            "@a:x",
            None,
            TimelineContent::Message(MessageContent {
                body: "hi".to_owned(),
                formatted_html: None,
                kind: MessageKind::Text,
            }),
        );
        assert_eq!(
            notice_text(event_of(&unsupported)),
            Some((t!("w6-tile-unsupported"), Some("m.custom".to_owned())))
        );
        assert_eq!(
            notice_text(event_of(&invalid)),
            Some((t!("w6-tile-unsupported"), Some("m.broken".to_owned())))
        );
        assert_eq!(
            notice_text(event_of(&utd)),
            Some((t!("w6-tile-utd"), Some("no key".to_owned())))
        );
        assert_eq!(notice_text(event_of(&text_message)), None);
    }

    #[test]
    fn a_separator_is_not_grouped_and_not_hidden() {
        let separator = TimelineItem {
            id: TimelineItemId("start".to_owned()),
            kind: TimelineItemKind::Virtual(VirtualItem::TimelineStart),
        };
        let items = vec![joined("@a:x"), separator, joined("@b:x")];
        let mut state = State::default();
        state.regroup(&items);
        assert!(!state.is_hidden(&items[1]));
    }
}
