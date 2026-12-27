//! Runs of consecutive membership and profile events, runs of the room creation, and the
//! one-line summary of each run.
//!
//! A membership run is at least two membership or profile events in a row, with no other row
//! between them (virtual rows included). A creation run (element-web's CreationGrouper) starts
//! at the `State(Created)` event of a room and goes on over the state events its creator sends,
//! and over the creator's own join and profile changes. Another user's events end it, as do
//! messages and virtual rows. Its first row shows the summary and the Expand / Collapse button;
//! the others are hidden while the run is collapsed.
//!
//! `Groups::new` runs on every timeline diff and stores no formatted text: per run it keeps
//! the ids of its rows and, per row, the kind of change and the user. `text` builds the
//! summary, and it is only called for the header on screen.

use std::collections::HashMap;

use core_api::timeline::{
    MembershipKind, StateChange, TimelineContent, TimelineItem, TimelineItemId, TimelineItemKind,
};
use core_api::{MxcUri, UserId};
use iced::widget::{Row, container, row};
use iced::{Element, alignment::Vertical};

use super::state;
use crate::screens::extras::streamer;
use crate::screens::room;
use crate::t;
use crate::theme::Tokens;
use crate::widgets::avatar::Avatar;
use crate::widgets::button;
use crate::widgets::ellipsis::ellipsis;

/// Most users a membership summary shows an avatar of.
const AVATARS: usize = 5;
/// Side of the avatars of a membership summary (logical px).
const AVATAR: f32 = 14.0;

/// A run of grouped rows.
#[derive(Debug, Clone)]
pub struct Run {
    /// Id of the first row of the run.
    pub first: TimelineItemId,
    /// Ids of all the rows of the run, in order.
    pub ids: Vec<TimelineItemId>,
    /// What the run is about.
    kind: Kind,
    /// One change per row, in order. Empty for a creation run.
    changes: Vec<Change>,
}

/// What a run is about.
#[derive(Debug, Clone)]
enum Kind {
    /// Membership and profile changes.
    Membership,
    /// The creation of the room, summarised with the name of its creator.
    Creation { name: String },
}

/// The creator of a room, from its `State(Created)` event.
#[derive(Debug, Clone)]
struct Creator {
    user: UserId,
    /// The name shown for `user` in the summary.
    name: String,
}

/// What one row of a run did, and to whom.
#[derive(Debug, Clone)]
struct Change {
    bucket: Bucket,
    user: UserId,
    /// The name the row itself gives `user`, when it gives one. Else the summary uses the
    /// names the tiles know when it is drawn (see [`state::resolve_name`]), then the user id.
    name: Option<String>,
}

/// The runs of a timeline, and the run each grouped row belongs to.
#[derive(Debug, Default)]
pub struct Groups {
    runs: Vec<Run>,
    member_of: HashMap<TimelineItemId, usize>,
    /// The run being read at the end of the rows given so far; more rows can extend it.
    open: Open,
    /// Whether `open` is stored as the last of `runs` (it has two rows or more).
    published: bool,
}

/// A run being read.
#[derive(Debug, Default)]
struct Open {
    ids: Vec<TimelineItemId>,
    /// One change per row; empty for a creation run.
    changes: Vec<Change>,
    /// The creator, when it is a creation run.
    creator: Option<Creator>,
}

impl Groups {
    /// Finds the runs of `items`, in order (the tiles pass the rows they show).
    pub fn new<'a>(items: impl IntoIterator<Item = &'a TimelineItem>) -> Self {
        let mut groups = Self::default();
        groups.extend(items);
        groups
    }

    /// Reads `items` as the rows that follow the ones read before: the open run at the end goes
    /// on over them when they continue it. The result is that of [`Groups::new`] over all the
    /// rows, at the cost of the new rows.
    pub fn extend<'a>(&mut self, items: impl IntoIterator<Item = &'a TimelineItem>) {
        self.unpublish();
        for item in items {
            let continues = match (&self.open.creator, self.open.ids.is_empty()) {
                (Some(open), _) => continues_creation(item, &open.user),
                (None, false) => is_grouped(item),
                (None, true) => false,
            };
            if continues {
                self.push(item);
                continue;
            }
            self.close();
            if let Some(found) = created_by(item) {
                self.open.creator = Some(found);
                self.push(item);
            } else if is_grouped(item) {
                self.push(item);
            }
        }
        self.publish();
    }

    /// The runs, in timeline order.
    pub fn runs(&self) -> &[Run] {
        &self.runs
    }

    /// The run `id` belongs to, if it is grouped.
    pub fn group_of(&self, id: &TimelineItemId) -> Option<&Run> {
        self.member_of
            .get(id)
            .and_then(|&index| self.runs.get(index))
    }

    /// Adds a row to the open run.
    fn push(&mut self, item: &TimelineItem) {
        self.open.ids.push(item.id.clone());
        if self.open.creator.is_none()
            && let Some(change) = change_of(item)
        {
            self.open.changes.push(change);
        }
    }

    /// The open run as a stored run, when it has at least two rows.
    fn to_run(&self) -> Option<Run> {
        let open = &self.open;
        if open.ids.len() < 2 {
            return None;
        }
        let (kind, changes) = match &open.creator {
            Some(creator) => (
                Kind::Creation {
                    name: creator.name.clone(),
                },
                Vec::new(),
            ),
            None => (Kind::Membership, open.changes.clone()),
        };
        Some(Run {
            first: open.ids[0].clone(),
            ids: open.ids.clone(),
            kind,
            changes,
        })
    }

    /// Stores the open run, which stays open for more rows.
    fn publish(&mut self) {
        if let Some(run) = self.to_run() {
            let index = self.runs.len();
            for id in &run.ids {
                self.member_of.insert(id.clone(), index);
            }
            self.runs.push(run);
            self.published = true;
        }
    }

    /// Takes the open run back out of the stored runs.
    fn unpublish(&mut self) {
        if self.published {
            if let Some(run) = self.runs.pop() {
                for id in &run.ids {
                    self.member_of.remove(id);
                }
            }
            self.published = false;
        }
    }

    /// Ends the open run: stored as a group when it has at least two rows.
    fn close(&mut self) {
        self.publish();
        self.published = false;
        self.open = Open::default();
    }
}

/// Whether the row can be part of a membership run.
fn is_grouped(item: &TimelineItem) -> bool {
    matches!(
        &item.kind,
        TimelineItemKind::Event(event)
            if matches!(
                event.content,
                TimelineContent::Membership(_) | TimelineContent::ProfileChange(_)
            )
    )
}

/// The creator of the room, when the row is its `State(Created)` event. The row starts a
/// creation run.
fn created_by(item: &TimelineItem) -> Option<Creator> {
    let TimelineItemKind::Event(event) = &item.kind else {
        return None;
    };
    matches!(event.content, TimelineContent::State(StateChange::Created)).then(|| Creator {
        user: event.sender.clone(),
        name: state::name(event, &event.sender),
    })
}

/// Whether the row can be part of the creation run of `creator`: a state event the creator
/// sends, or the creator's own join or profile change (the other members end the run, as do
/// the messages).
fn continues_creation(item: &TimelineItem, creator: &UserId) -> bool {
    let TimelineItemKind::Event(event) = &item.kind else {
        return false;
    };
    if event.sender != *creator {
        return false;
    }
    match &event.content {
        TimelineContent::State(_) => true,
        TimelineContent::Membership(change) => {
            change.change == MembershipKind::Joined && change.user == *creator
        }
        TimelineContent::ProfileChange(change) => change.user == *creator,
        _ => false,
    }
}

/// The change a grouped row made. `None` for the other rows.
fn change_of(item: &TimelineItem) -> Option<Change> {
    let TimelineItemKind::Event(event) = &item.kind else {
        return None;
    };
    let sender_name = |user: &UserId| {
        event
            .sender_name
            .as_ref()
            .filter(|name| *user == event.sender && !name.trim().is_empty())
    };
    let (bucket, user, name) = match &event.content {
        TimelineContent::Membership(change) => (
            bucket_of(change.change),
            &change.user,
            change
                .user_name
                .as_ref()
                .filter(|name| !name.trim().is_empty())
                .or_else(|| sender_name(&change.user)),
        ),
        TimelineContent::ProfileChange(change) => {
            (Bucket::Profile, &change.user, sender_name(&change.user))
        }
        _ => return None,
    };
    Some(Change {
        bucket,
        user: user.clone(),
        name: name.cloned(),
    })
}

/// The kinds of change a summary counts apart, in the order they are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Bucket {
    Joined,
    Left,
    Invited,
    Accepted,
    Rejected,
    Revoked,
    Removed,
    Banned,
    KickedAndBanned,
    Unbanned,
    Knocked,
    KnockWithdrawn,
    KnockAccepted,
    KnockDenied,
    Membership,
    Profile,
}

fn bucket_of(kind: MembershipKind) -> Bucket {
    match kind {
        MembershipKind::Joined => Bucket::Joined,
        MembershipKind::Left => Bucket::Left,
        MembershipKind::Invited => Bucket::Invited,
        MembershipKind::InvitationAccepted => Bucket::Accepted,
        MembershipKind::InvitationRejected => Bucket::Rejected,
        MembershipKind::InvitationRevoked => Bucket::Revoked,
        MembershipKind::Kicked => Bucket::Removed,
        MembershipKind::Banned => Bucket::Banned,
        MembershipKind::Unbanned => Bucket::Unbanned,
        MembershipKind::KickedAndBanned => Bucket::KickedAndBanned,
        MembershipKind::Knocked => Bucket::Knocked,
        MembershipKind::KnockRetracted => Bucket::KnockWithdrawn,
        MembershipKind::KnockAccepted => Bucket::KnockAccepted,
        MembershipKind::KnockDenied => Bucket::KnockDenied,
        MembershipKind::NotImplemented => Bucket::Membership,
    }
}

/// The longest name the summary shows, in characters; a longer one is cut with an ellipsis. The
/// summary is one line, so a long name would push the row past its edge.
const NAME_MAX_CHARS: usize = 40;

/// The name shown for the user of `change`: the row's own, else a known display name, else the
/// user id, cut to [`NAME_MAX_CHARS`] characters.
fn shown_name(change: &Change, known: &HashMap<String, String>) -> String {
    let name = state::resolve_name(change.name.as_deref(), &change.user, known);
    if name.chars().count() <= NAME_MAX_CHARS {
        return name;
    }
    let mut cut: String = name.chars().take(NAME_MAX_CHARS - 1).collect();
    cut.push('…');
    cut
}

/// The summary of a run. A creation run: "Alice created and configured the room." A membership
/// run: "5 membership changes: Bob and 2 others joined, Erin left", each user named once per
/// kind of change.
pub fn text(run: &Run, names: &HashMap<String, String>) -> String {
    if let Kind::Creation { name } = &run.kind {
        return t!(
            "w11-timeline-created-and-configured",
            name = streamer::name(name).as_ref()
        );
    }
    let mut buckets: Vec<(Bucket, Vec<&Change>)> = Vec::new();
    for change in &run.changes {
        match buckets
            .iter_mut()
            .find(|(bucket, _)| *bucket == change.bucket)
        {
            Some((_, changes)) => {
                if !changes.iter().any(|known| known.user == change.user) {
                    changes.push(change);
                }
            }
            None => buckets.push((change.bucket, vec![change])),
        }
    }
    buckets.sort_by_key(|(bucket, _)| *bucket);
    let clauses: Vec<String> = buckets
        .iter()
        .map(|(bucket, changes)| clause(*bucket, changes, names))
        .collect();
    let separator = t!("w6-tile-summary-separator");
    t!(
        "w6-tile-summary",
        count = run.ids.len(),
        details = clauses.join(separator.as_str())
    )
}

/// "Bob and 2 others joined", "Erin was removed", "Bob and Carol were invited". One message
/// per kind of change: the names are its arguments, and its plural forms follow the count.
fn clause(bucket: Bucket, changes: &[&Change], known: &HashMap<String, String>) -> String {
    let shown: Vec<String> = changes
        .iter()
        .map(|change| shown_name(change, known))
        .collect();
    let names: Vec<&str> = shown.iter().map(String::as_str).collect();
    let count = names.len();
    let first = names.first().copied().unwrap_or_default();
    let second = names.get(1).copied().unwrap_or_default();
    let others = count.saturating_sub(1);
    match bucket {
        Bucket::Joined => t!(
            "w6-tile-summary-joined",
            count = count,
            first = first,
            second = second,
            others = others
        ),
        Bucket::Left => t!(
            "w6-tile-summary-left",
            count = count,
            first = first,
            second = second,
            others = others
        ),
        Bucket::Invited => t!(
            "w6-tile-summary-invited",
            count = count,
            first = first,
            second = second,
            others = others
        ),
        Bucket::Accepted => t!(
            "w6-tile-summary-accepted",
            count = count,
            first = first,
            second = second,
            others = others
        ),
        Bucket::Rejected => t!(
            "w6-tile-summary-rejected",
            count = count,
            first = first,
            second = second,
            others = others
        ),
        Bucket::Revoked => t!(
            "w6-tile-summary-revoked",
            count = count,
            first = first,
            second = second,
            others = others
        ),
        Bucket::Removed => t!(
            "w6-tile-summary-removed",
            count = count,
            first = first,
            second = second,
            others = others
        ),
        Bucket::Banned => t!(
            "w6-tile-summary-banned",
            count = count,
            first = first,
            second = second,
            others = others
        ),
        Bucket::KickedAndBanned => t!(
            "w6-tile-summary-removed-and-banned",
            count = count,
            first = first,
            second = second,
            others = others
        ),
        Bucket::Unbanned => t!(
            "w6-tile-summary-unbanned",
            count = count,
            first = first,
            second = second,
            others = others
        ),
        Bucket::Knocked => t!(
            "w6-tile-summary-knocked",
            count = count,
            first = first,
            second = second,
            others = others
        ),
        Bucket::KnockWithdrawn => t!(
            "w6-tile-summary-knock-withdrawn",
            count = count,
            first = first,
            second = second,
            others = others
        ),
        Bucket::KnockAccepted => t!(
            "w6-tile-summary-knock-accepted",
            count = count,
            first = first,
            second = second,
            others = others
        ),
        Bucket::KnockDenied => t!(
            "w6-tile-summary-knock-denied",
            count = count,
            first = first,
            second = second,
            others = others
        ),
        Bucket::Membership => t!(
            "w6-tile-summary-membership",
            count = count,
            first = first,
            second = second,
            others = others
        ),
        Bucket::Profile => t!(
            "w6-tile-summary-profile",
            count = count,
            first = first,
            second = second,
            others = others
        ),
    }
}

/// The summary line of a run, with the button that expands or collapses it. The line is
/// indented to the text column of the messages. A membership run shows the avatars of up to
/// five of its users before the text.
pub fn header<'a>(
    run: &Run,
    open: bool,
    names: &HashMap<String, String>,
    avatars: &HashMap<String, MxcUri>,
    tokens: &Tokens,
) -> Element<'a, room::Message> {
    let label = if open {
        t!("w6-tile-collapse")
    } else {
        t!("w6-tile-expand")
    };
    let toggle = button::link(
        &label,
        Some(super::wrap(super::Message::ToggleGroup(run.first.clone()))),
    );
    let mut line = Row::new()
        .spacing(tokens.space.x2)
        .align_y(Vertical::Center);
    let mut users: Vec<&Change> = Vec::new();
    for change in &run.changes {
        if users.len() == AVATARS {
            break;
        }
        if !users.iter().any(|known| known.user == change.user) {
            users.push(change);
        }
    }
    if !users.is_empty() {
        let avatars: Vec<Element<'a, room::Message>> = users
            .iter()
            .map(|change| {
                Avatar::new(
                    change.user.as_str(),
                    Some(shown_name(change, names).as_str()),
                )
                .mxc(avatars.get(change.user.as_str()))
                .size(AVATAR)
                .view()
            })
            .collect();
        line = line.push(
            row(avatars)
                .spacing(tokens.space.x1)
                .align_y(Vertical::Center),
        );
    }
    // One line, cut with an ellipsis when long: the Expand button is laid out first and keeps its
    // place at the end of the row, whatever the names hold.
    line = line
        .push(
            ellipsis(text(run, names))
                .font(crate::theme::fonts::text_font())
                .size(tokens.font.size_body_sm)
                .color(tokens.colors.text_secondary),
        )
        .push(toggle);
    let indent: Element<'a, room::Message> = super::indent(tokens);
    container(row![indent, line])
        .padding([tokens.space.x1, 0.0])
        .into()
}

#[cfg(test)]
mod tests {
    use core_api::UserId;
    use core_api::timeline::{MembershipChange, ProfileChange, StateChange, VirtualItem};

    use super::*;
    use crate::screens::room::tiles::testing::item;

    /// The room creation of `@alice:x`, named Alice.
    fn created() -> TimelineItem {
        state_of("@alice:x", StateChange::Created)
    }

    /// A state event of `sender`, named Alice when it is alice.
    fn state_of(sender: &str, change: StateChange) -> TimelineItem {
        let name = (sender == "@alice:x").then_some("Alice");
        item(sender, name, TimelineContent::State(change))
    }

    /// The join of `user`, made by `user` itself.
    fn joined_by_self(user: &str) -> TimelineItem {
        item(
            user,
            None,
            TimelineContent::Membership(MembershipChange {
                user: UserId::from(user),
                change: MembershipKind::Joined,
                reason: None,
                user_name: None,
            }),
        )
    }

    #[test]
    fn creation_run_takes_the_creators_state_events_and_join() {
        let items = vec![
            created(),
            state_of("@alice:x", StateChange::Encryption),
            joined_by_self("@alice:x"),
            state_of("@alice:x", StateChange::Name(Some("Team".to_owned()))),
            state_of("@alice:x", StateChange::JoinRules),
        ];
        let groups = Groups::new(&items);
        for item in &items {
            let run = groups.group_of(&item.id).expect("grouped");
            assert_eq!(run.first, items[0].id);
        }
        assert_eq!(summary_of(&items), "Alice created and configured the room.");
    }

    #[test]
    fn another_users_join_ends_the_creation_run() {
        let items = vec![
            created(),
            state_of("@alice:x", StateChange::Name(Some("Team".to_owned()))),
            joined_by_self("@bob:x"),
            joined_by_self("@carol:x"),
        ];
        let groups = Groups::new(&items);
        let run = groups.group_of(&items[0].id).expect("creation run");
        assert_eq!(run.ids.len(), 2);
        assert_eq!(
            text(run, &HashMap::new()),
            "Alice created and configured the room."
        );
        // Bob and Carol start a membership run of their own.
        let joins = groups.group_of(&items[2].id).expect("membership run");
        assert_eq!(joins.first, items[2].id);
        assert_eq!(joins.ids.len(), 2);
    }

    #[test]
    fn a_message_ends_the_creation_run() {
        let items = vec![
            created(),
            state_of("@alice:x", StateChange::Encryption),
            message(),
            state_of("@alice:x", StateChange::Topic(Some("Hi".to_owned()))),
        ];
        let groups = Groups::new(&items);
        assert_eq!(
            groups.group_of(&items[0].id).map(|run| run.ids.len()),
            Some(2)
        );
        assert!(groups.group_of(&items[3].id).is_none());
    }

    #[test]
    fn a_state_event_of_another_user_ends_the_creation_run() {
        let items = vec![
            created(),
            state_of("@alice:x", StateChange::Name(Some("Team".to_owned()))),
            state_of("@bob:x", StateChange::Topic(Some("Hi".to_owned()))),
            state_of("@alice:x", StateChange::JoinRules),
        ];
        let groups = Groups::new(&items);
        assert_eq!(
            groups.group_of(&items[0].id).map(|run| run.ids.len()),
            Some(2)
        );
        assert!(groups.group_of(&items[3].id).is_none());
    }

    #[test]
    fn a_lone_creation_is_not_a_run() {
        let items = vec![created(), message()];
        let groups = Groups::new(&items);
        assert!(groups.group_of(&items[0].id).is_none());
        let alone = vec![created()];
        assert!(Groups::new(&alone).group_of(&alone[0].id).is_none());
    }

    #[test]
    fn creation_summary_names_the_creator() {
        let items = vec![created(), state_of("@alice:x", StateChange::Encryption)];
        assert_eq!(summary_of(&items), "Alice created and configured the room.");
    }

    #[test]
    fn creation_summary_is_masked_in_streamer_mode() {
        let items = vec![created(), state_of("@alice:x", StateChange::Encryption)];
        crate::widgets::avatar::set_streamer_mode(true);
        let line = summary_of(&items);
        crate::widgets::avatar::set_streamer_mode(false);
        assert_eq!(
            line,
            format!("{} created and configured the room.", streamer::MASK)
        );
    }

    #[test]
    fn creators_own_join_is_part_of_the_creation_run() {
        let items = vec![created(), joined_by_self("@alice:x")];
        assert_eq!(summary_of(&items), "Alice created and configured the room.");
    }

    #[test]
    fn membership_run_before_a_creation_is_kept() {
        let items = vec![
            joined("@b:x"),
            joined("@c:x"),
            created(),
            state_of("@alice:x", StateChange::Encryption),
        ];
        let groups = Groups::new(&items);
        assert_eq!(
            groups.group_of(&items[0].id).map(|run| run.ids.len()),
            Some(2)
        );
        assert_eq!(
            groups.group_of(&items[2].id).map(|run| &run.first),
            Some(&items[2].id)
        );
    }

    fn joined(user: &str) -> TimelineItem {
        membership(user, MembershipKind::Joined)
    }

    /// A membership event of `user`, sent by someone else: the names are the user ids.
    fn membership(user: &str, kind: MembershipKind) -> TimelineItem {
        item(
            "@actor:x",
            None,
            TimelineContent::Membership(MembershipChange {
                user: UserId::from(user),
                change: kind,
                reason: None,
                user_name: None,
            }),
        )
    }

    fn message() -> TimelineItem {
        item("@carol:x", None, TimelineContent::Redacted)
    }

    fn separator(id: &str, separator: VirtualItem) -> TimelineItem {
        TimelineItem {
            id: TimelineItemId(id.to_owned()),
            kind: TimelineItemKind::Virtual(separator),
        }
    }

    fn divider() -> TimelineItem {
        separator("day", VirtualItem::DayDivider { timestamp_ms: 0 })
    }

    /// The summary of the run that starts with the first row of `items`.
    fn summary_of(items: &[TimelineItem]) -> String {
        let groups = Groups::new(items);
        groups
            .group_of(&items[0].id)
            .map(|run| text(run, &HashMap::new()))
            .unwrap_or_default()
    }

    #[test]
    fn two_membership_events_form_a_group() {
        let items = vec![joined("@a:x"), joined("@b:x")];
        let groups = Groups::new(&items);
        assert_eq!(
            groups.group_of(&items[0].id).map(|run| &run.first),
            Some(&items[0].id)
        );
        assert!(groups.group_of(&items[1].id).is_some());
    }

    #[test]
    fn single_event_is_not_grouped() {
        let items = vec![joined("@a:x"), message()];
        let groups = Groups::new(&items);
        assert!(groups.group_of(&items[0].id).is_none());
    }

    #[test]
    fn message_and_divider_break_the_run() {
        let items = vec![
            joined("@a:x"),
            message(),
            joined("@b:x"),
            divider(),
            joined("@c:x"),
        ];
        let groups = Groups::new(&items);
        for item in &items {
            assert!(groups.group_of(&item.id).is_none(), "{:?} grouped", item.id);
        }
    }

    #[test]
    fn read_marker_and_timeline_start_break_the_run() {
        let items = vec![
            joined("@a:x"),
            separator("read", VirtualItem::ReadMarker),
            joined("@b:x"),
            separator("start", VirtualItem::TimelineStart),
            joined("@c:x"),
        ];
        let groups = Groups::new(&items);
        for item in &items {
            assert!(groups.group_of(&item.id).is_none(), "{:?} grouped", item.id);
        }
    }

    #[test]
    fn summary_counts_the_events_and_names_the_members() {
        let items = vec![
            joined("@b:x"),
            joined("@c:x"),
            joined("@d:x"),
            membership("@e:x", MembershipKind::Left),
            membership("@f:x", MembershipKind::Left),
        ];
        assert_eq!(
            summary_of(&items),
            "5 membership changes: @b:x and 2 others joined, @e:x and @f:x left"
        );
    }

    #[test]
    fn plural_verb_for_several_users() {
        let items = vec![
            membership("@b:x", MembershipKind::Invited),
            membership("@c:x", MembershipKind::Invited),
        ];
        assert_eq!(
            summary_of(&items),
            "2 membership changes: @b:x and @c:x were invited"
        );
    }

    #[test]
    fn a_user_is_named_once_per_kind_of_change() {
        let items = vec![joined("@b:x"), joined("@b:x")];
        assert_eq!(summary_of(&items), "2 membership changes: @b:x joined");
    }

    #[test]
    fn kicked_and_banned_has_its_own_verb() {
        let items = vec![
            membership("@b:x", MembershipKind::KickedAndBanned),
            membership("@c:x", MembershipKind::Kicked),
        ];
        assert_eq!(
            summary_of(&items),
            "2 membership changes: @c:x was removed, @b:x was removed and banned"
        );
    }

    #[test]
    fn summary_uses_the_known_names_before_the_user_id() {
        let items = vec![
            membership("@b:x", MembershipKind::Kicked),
            membership("@c:x", MembershipKind::Kicked),
        ];
        let groups = Groups::new(&items);
        let run = groups.group_of(&items[0].id).expect("grouped");
        let names = HashMap::from([("@b:x".to_owned(), "Bobby".to_owned())]);
        assert_eq!(
            text(run, &names),
            "2 membership changes: Bobby and @c:x were removed"
        );
    }

    #[test]
    fn invitation_and_knock_changes_have_their_own_verbs() {
        let items = vec![
            membership("@b:x", MembershipKind::InvitationAccepted),
            membership("@c:x", MembershipKind::KnockDenied),
        ];
        assert_eq!(
            summary_of(&items),
            "2 membership changes: @b:x accepted the invitation, @c:x had their request to join denied"
        );
    }

    #[test]
    fn profile_changes_join_the_run() {
        let profile = item(
            "@b:x",
            Some("Bob"),
            TimelineContent::ProfileChange(ProfileChange {
                user: UserId::from("@b:x"),
                display_name: None,
                avatar: Some(None),
            }),
        );
        let items = vec![joined("@a:x"), profile];
        let groups = Groups::new(&items);
        let run = groups.group_of(&items[0].id).expect("grouped");
        let line = text(run, &HashMap::new());
        assert!(line.ends_with("changed their profile"), "{line}");
    }

    #[test]
    fn first_row_is_kept_when_the_run_grows() {
        let mut items = vec![joined("@a:x"), joined("@b:x")];
        let first = items[0].id.clone();
        items.push(joined("@c:x"));
        let groups = Groups::new(&items);
        assert_eq!(
            groups.group_of(&items[2].id).map(|run| &run.first),
            Some(&first)
        );
    }

    #[test]
    fn summary_plural_uses_others_count() {
        // Four users: the first is named, the other three are counted.
        let four = vec![
            joined("@b:x"),
            joined("@c:x"),
            joined("@d:x"),
            joined("@e:x"),
        ];
        assert_eq!(
            summary_of(&four),
            "4 membership changes: @b:x and 3 others joined"
        );
        // Three users invited: the plural verb, two others.
        let three = vec![
            membership("@b:x", MembershipKind::Invited),
            membership("@c:x", MembershipKind::Invited),
            membership("@d:x", MembershipKind::Invited),
        ];
        assert_eq!(
            summary_of(&three),
            "3 membership changes: @b:x and 2 others were invited"
        );
        // Two users are both named, with no count.
        let two = vec![joined("@b:x"), joined("@c:x")];
        assert_eq!(
            summary_of(&two),
            "2 membership changes: @b:x and @c:x joined"
        );
    }

    /// A join of `user` whose row carries the display name `name`.
    fn named_join(user: &str, name: &str) -> TimelineItem {
        item(
            "@actor:x",
            None,
            TimelineContent::Membership(MembershipChange {
                user: UserId::from(user),
                change: MembershipKind::Joined,
                reason: None,
                user_name: Some(name.to_owned()),
            }),
        )
    }

    #[test]
    fn a_long_display_name_is_cut_in_the_summary() {
        let long = "x".repeat(200);
        let items = vec![named_join("@b:x", &long), joined("@c:x")];
        let cut = format!("{}…", "x".repeat(39));
        assert_eq!(
            summary_of(&items),
            format!("2 membership changes: {cut} and @c:x joined")
        );
    }

    /// A 200-character name is cut to 40 characters, but the summary line must still be one line
    /// and the Expand button must keep its place inside the 400 px column.
    #[test]
    fn a_long_summary_keeps_expand_visible_on_one_line() {
        let long = "x".repeat(200);
        let items = vec![named_join("@b:x", &long), joined("@c:x")];
        let groups = Groups::new(&items);
        let run = groups.runs().first().expect("the two joins are a run");
        let tokens = Tokens::light();
        let names = HashMap::new();
        let tile: Element<'_, room::Message> =
            container(header(run, false, &names, &HashMap::new(), &tokens))
                .width(iced::Length::Fixed(400.0))
                .into();
        let mut sim = iced_test::simulator(tile);
        let summary = summary_of(&items);
        let line = sim
            .find(summary.as_str())
            .expect("the summary is shown")
            .bounds();
        let expand = sim.find("Expand").expect("the toggle is shown").bounds();
        assert!(
            expand.x + expand.width <= 400.5,
            "Expand runs to {} px, past the 400 px column",
            expand.x + expand.width
        );
        assert!(
            line.height < tokens.font.size_body_sm * 2.0,
            "the summary wraps: {} px tall",
            line.height
        );
    }
}
