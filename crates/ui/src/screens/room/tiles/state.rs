//! One-line text of the membership, profile and room state events.
//!
//! Each sentence is one Fluent message with the names as arguments (`$actor` first, then
//! `$user`). Names come from the event only: the target's display name from the membership
//! event when it has one, else the sender's display name when the sender is the subject, else
//! the display name the tiles know for the user (room members, names seen on earlier events:
//! a user who left or was removed is no longer a member), else the user id.

use crate::theme::fonts;
use std::collections::HashMap;

use iced::widget::{column, container, row};
use iced::{Element, Length};
use lattice_core::api::UserId;
use lattice_core::api::timeline::{
    EventItem, MembershipChange, MembershipKind, ProfileChange, StateChange, TimelineContent,
};

use crate::app;
use crate::screens::extras::streamer;
use crate::t;
use crate::theme::Tokens;
use crate::widgets::ellipsis::ellipsis;

/// Name shown for `user` in `event`: the display name of the sender when `user` is the sender
/// (the only display name the event carries), the user id otherwise.
pub fn name(event: &EventItem, user: &UserId) -> String {
    name_in(event, user, &HashMap::new())
}

/// Like [`name`], with the known display names (by user ID) tried before the user id.
pub fn name_in(event: &EventItem, user: &UserId, names: &HashMap<String, String>) -> String {
    let own = event
        .sender_name
        .as_deref()
        .filter(|_| *user == event.sender);
    resolve_name(own, user, names)
}

/// The name shown for `user`: `own` (what the row gives), else the known display name, else the
/// user id.
pub fn resolve_name(own: Option<&str>, user: &UserId, names: &HashMap<String, String>) -> String {
    let shown = match own {
        Some(name) => name,
        None => names
            .get(user.as_str())
            .filter(|name| !name.trim().is_empty())
            .map_or(user.as_str(), String::as_str),
    };
    streamer::name(shown).into_owned()
}

/// The one-line text of a membership, profile or state event. Other contents give an empty
/// string (they are drawn by their own tile).
pub fn line(event: &EventItem, names: &HashMap<String, String>) -> String {
    match &event.content {
        TimelineContent::Membership(change) => membership(event, change, names),
        TimelineContent::ProfileChange(change) => profile(event, change),
        TimelineContent::State(change) => state(event, change),
        _ => String::new(),
    }
}

/// The second line of a state tile: the reason of a kick or ban, the body of a tombstone.
pub fn detail(event: &EventItem) -> Option<String> {
    match &event.content {
        TimelineContent::Membership(MembershipChange {
            reason: Some(reason),
            ..
        }) if !reason.is_empty() => Some(t!("w6-tile-reason", reason = reason.as_str())),
        TimelineContent::State(StateChange::Tombstone { body }) if !body.is_empty() => {
            Some(body.clone())
        }
        _ => None,
    }
}

/// Name shown for the target of a membership change: its display name from the event when
/// that is set and not blank, else the known display names, else the user id.
fn target_name_in(
    event: &EventItem,
    change: &MembershipChange,
    names: &HashMap<String, String>,
) -> String {
    match &change.user_name {
        Some(name) if !name.trim().is_empty() => streamer::name(name).into_owned(),
        _ => name_in(event, &change.user, names),
    }
}

/// A membership, profile or state row drawn as one line of secondary text, with its detail
/// line under it, indented to the text column of the messages.
pub fn view<'a>(
    main: String,
    detail: Option<String>,
    tokens: &Tokens,
) -> Element<'a, app::Message> {
    let colour = tokens.colors.text_secondary;
    // Each line is cut with an ellipsis at the text column's edge: a long name (up to 200 characters)
    // would otherwise run past the window edge, as an iced text does not wrap or cut here.
    let main = ellipsis(main)
        .size(tokens.font.size_body_sm)
        .font(fonts::text_font())
        .color(colour);
    let mut lines = column![main].width(Length::Fill);
    if let Some(detail) = detail {
        let detail = ellipsis(detail)
            .size(tokens.font.size_body_xs)
            .font(fonts::text_font())
            .color(colour);
        lines = lines.push(detail);
    }
    let indent: Element<'a, app::Message> = super::indent(tokens);
    // No horizontal padding: the indent alone puts the text in the text column of the messages.
    container(row![indent, lines].width(Length::Fill))
        .padding([tokens.space.x1, 0.0])
        .width(Length::Fill)
        .into()
}

fn membership(
    event: &EventItem,
    change: &MembershipChange,
    names: &HashMap<String, String>,
) -> String {
    let user = target_name_in(event, change, names);
    let actor = name_in(event, &event.sender, names);
    match change.change {
        MembershipKind::Joined => t!("w6-tile-joined-room", user = user),
        MembershipKind::Left => t!("w6-tile-left-room", user = user),
        MembershipKind::InvitationAccepted => t!("w6-tile-accepted-invite", user = user),
        MembershipKind::InvitationRejected => t!("w6-tile-rejected-invite", user = user),
        MembershipKind::Knocked => t!("w6-tile-knocked", user = user),
        MembershipKind::KnockRetracted => t!("w6-tile-knock-withdrawn", user = user),
        MembershipKind::Invited => t!("w6-tile-invited", actor = actor, user = user),
        MembershipKind::InvitationRevoked => {
            t!("w6-tile-withdrew-invite", actor = actor, user = user)
        }
        MembershipKind::Kicked => t!("w6-tile-removed", actor = actor, user = user),
        MembershipKind::Banned => t!("w6-tile-banned", actor = actor, user = user),
        MembershipKind::Unbanned => t!("w6-tile-unbanned", actor = actor, user = user),
        MembershipKind::KickedAndBanned => {
            t!("w6-tile-removed-and-banned", actor = actor, user = user)
        }
        MembershipKind::KnockAccepted => t!("w6-tile-knock-accepted", actor = actor, user = user),
        MembershipKind::KnockDenied => t!("w6-tile-knock-denied", actor = actor, user = user),
        MembershipKind::NotImplemented => {
            t!("w6-tile-membership-changed", actor = actor, user = user)
        }
    }
}

/// "Alice changed their display name to Alice", "Alice removed their profile picture". When
/// both changed, both are said: "Alice changed their display name to Al and removed their
/// profile picture".
fn profile(event: &EventItem, change: &ProfileChange) -> String {
    let user = name(event, &change.user);
    match (&change.display_name, &change.avatar) {
        (Some((_, Some(new))), Some(Some(_))) => {
            t!(
                "w6-tile-name-and-avatar-changed",
                user = user,
                name = streamer::name(new).into_owned()
            )
        }
        (Some((_, Some(new))), Some(None)) => {
            t!(
                "w6-tile-name-and-avatar-removed",
                user = user,
                name = streamer::name(new).into_owned()
            )
        }
        (Some((_, None)), Some(Some(_))) => {
            t!("w6-tile-name-removed-and-avatar-changed", user = user)
        }
        (Some((_, None)), Some(None)) => {
            t!("w6-tile-name-removed-and-avatar-removed", user = user)
        }
        (Some((_, Some(new))), None) => {
            t!(
                "w6-tile-display-name-changed",
                user = user,
                name = streamer::name(new).into_owned()
            )
        }
        (Some((_, None)), None) => t!("w6-tile-display-name-removed", user = user),
        (None, Some(Some(_))) => t!("w6-tile-avatar-changed", user = user),
        (None, Some(None)) => t!("w6-tile-avatar-removed", user = user),
        (None, None) => t!("w6-tile-profile-changed", user = user),
    }
}

fn state(event: &EventItem, change: &StateChange) -> String {
    let actor = name(event, &event.sender);
    match change {
        StateChange::Name(Some(name)) => {
            t!(
                "w6-tile-name-changed",
                actor = actor,
                name = streamer::name(name).into_owned()
            )
        }
        StateChange::Name(None) => t!("w6-tile-name-removed", actor = actor),
        StateChange::Topic(Some(topic)) => {
            t!(
                "w6-tile-topic-changed",
                actor = actor,
                topic = topic.as_str()
            )
        }
        StateChange::Topic(None) => t!("w6-tile-topic-removed", actor = actor),
        StateChange::Avatar(Some(_)) => t!("w6-tile-room-avatar-changed", actor = actor),
        StateChange::Avatar(None) => t!("w6-tile-room-avatar-removed", actor = actor),
        StateChange::CanonicalAlias(Some(alias)) => {
            t!(
                "w6-tile-alias-changed",
                actor = actor,
                alias = streamer::name(alias.as_str()).into_owned()
            )
        }
        StateChange::CanonicalAlias(None) => t!("w6-tile-alias-removed", actor = actor),
        StateChange::Created => t!("w6-tile-created", actor = actor),
        StateChange::Encryption => t!("w6-tile-encryption-enabled", actor = actor),
        StateChange::Tombstone { .. } => t!("w6-tile-upgraded", actor = actor),
        StateChange::PowerLevels
        | StateChange::ServerAcl
        | StateChange::JoinRules
        | StateChange::HistoryVisibility
        | StateChange::GuestAccess
        | StateChange::PinnedEvents
        | StateChange::Other(_) => t!("w6-tile-settings-changed", actor = actor),
    }
}

#[cfg(test)]
mod tests {
    use lattice_core::api::EventId;
    use lattice_core::api::timeline::EventKey;

    use super::*;

    fn event(sender: &str, sender_name: Option<&str>, content: TimelineContent) -> EventItem {
        EventItem {
            key: EventKey::Remote(EventId::from("$event")),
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
            redaction_pending: false,
            redaction: None,
        }
    }

    /// The line of `event` when no display name is known beyond the event's own.
    fn line_of(event: &EventItem) -> String {
        line(event, &HashMap::new())
    }

    fn membership_event(sender: &str, user: &str, kind: MembershipKind) -> EventItem {
        event(
            sender,
            Some("Alice"),
            TimelineContent::Membership(MembershipChange {
                user: UserId::from(user),
                change: kind,
                reason: None,
                user_name: None,
            }),
        )
    }

    #[test]
    fn membership_uses_user_name_then_id() {
        let invite = |user_name: Option<&str>| {
            event(
                "@alice:x",
                Some("Alice"),
                TimelineContent::Membership(MembershipChange {
                    user: UserId::from("@bob:x"),
                    change: MembershipKind::Invited,
                    reason: None,
                    user_name: user_name.map(str::to_owned),
                }),
            )
        };
        assert_eq!(line_of(&invite(Some("Bobby"))), "Alice invited Bobby");
        assert_eq!(line_of(&invite(None)), "Alice invited @bob:x");
        assert_eq!(line_of(&invite(Some("  "))), "Alice invited @bob:x");
    }

    #[test]
    fn name_uses_display_name_only_for_the_sender() {
        let e = event("@alice:x", Some("Alice"), TimelineContent::Redacted);
        assert_eq!(name(&e, &UserId::from("@alice:x")), "Alice");
        assert_eq!(name(&e, &UserId::from("@bob:x")), "@bob:x");
    }

    #[test]
    fn name_is_masked_in_streamer_mode() {
        let e = event("@alice:x", Some("Alice"), TimelineContent::Redacted);
        crate::widgets::avatar::set_streamer_mode(true);
        assert_eq!(name(&e, &UserId::from("@alice:x")), streamer::MASK);
        assert_eq!(name(&e, &UserId::from("@bob:x")), streamer::MASK);
        crate::widgets::avatar::set_streamer_mode(false);
        assert_eq!(name(&e, &UserId::from("@alice:x")), "Alice");
    }

    #[test]
    fn joined_line_names_the_user() {
        let e = membership_event("@alice:x", "@alice:x", MembershipKind::Joined);
        assert_eq!(line_of(&e), "Alice joined the room");
    }

    #[test]
    fn invite_names_the_sender_then_the_target() {
        let e = membership_event("@alice:x", "@bob:x", MembershipKind::Invited);
        assert_eq!(line_of(&e), "Alice invited @bob:x");
    }

    #[test]
    fn kick_line_and_reason_detail() {
        let e = event(
            "@alice:x",
            Some("Alice"),
            TimelineContent::Membership(MembershipChange {
                user: UserId::from("@bob:x"),
                change: MembershipKind::Kicked,
                reason: Some("spam".to_owned()),
                user_name: None,
            }),
        );
        assert_eq!(line_of(&e), "Alice removed @bob:x");
        assert_eq!(detail(&e).as_deref(), Some("Reason: spam"));
    }

    #[test]
    fn kick_line_uses_the_known_name_of_the_removed_user() {
        let e = membership_event("@alice:x", "@bob:x", MembershipKind::Kicked);
        let names = HashMap::from([("@bob:x".to_owned(), "Bobby".to_owned())]);
        assert_eq!(line(&e, &names), "Alice removed Bobby");
        // A blank known name is no name.
        let blank = HashMap::from([("@bob:x".to_owned(), " ".to_owned())]);
        assert_eq!(line(&e, &blank), "Alice removed @bob:x");
    }

    #[test]
    fn name_change_shows_the_new_name() {
        let e = event(
            "@alice:x",
            Some("Alice"),
            TimelineContent::ProfileChange(ProfileChange {
                user: UserId::from("@alice:x"),
                display_name: Some((Some("Al".to_owned()), Some("Alice".to_owned()))),
                avatar: None,
            }),
        );
        assert_eq!(line_of(&e), "Alice changed their display name to Alice");
    }

    #[test]
    fn avatar_removed_is_its_own_line() {
        let e = event(
            "@alice:x",
            Some("Alice"),
            TimelineContent::ProfileChange(ProfileChange {
                user: UserId::from("@alice:x"),
                display_name: None,
                avatar: Some(None),
            }),
        );
        assert_eq!(line_of(&e), "Alice removed their profile picture");
    }

    #[test]
    fn name_and_avatar_changes_are_both_said() {
        let e = event(
            "@alice:x",
            Some("Alice"),
            TimelineContent::ProfileChange(ProfileChange {
                user: UserId::from("@alice:x"),
                display_name: Some((Some("Al".to_owned()), Some("Alice".to_owned()))),
                avatar: Some(None),
            }),
        );
        assert_eq!(
            line_of(&e),
            "Alice changed their display name to Alice and removed their profile picture"
        );
    }

    #[test]
    fn empty_reason_gives_no_detail() {
        let e = event(
            "@alice:x",
            Some("Alice"),
            TimelineContent::Membership(MembershipChange {
                user: UserId::from("@bob:x"),
                change: MembershipKind::Banned,
                reason: Some(String::new()),
                user_name: None,
            }),
        );
        assert_eq!(detail(&e), None);
    }

    #[test]
    fn room_name_change_names_the_sender() {
        let e = event(
            "@alice:x",
            Some("Alice"),
            TimelineContent::State(StateChange::Name(Some("Team".to_owned()))),
        );
        assert_eq!(line_of(&e), "Alice changed the room name to Team");
    }

    #[test]
    fn tombstone_body_is_the_detail() {
        let e = event(
            "@alice:x",
            None,
            TimelineContent::State(StateChange::Tombstone {
                body: "Moved".to_owned(),
            }),
        );
        assert_eq!(detail(&e).as_deref(), Some("Moved"));
    }

    /// A 200-character display name has no space to wrap at, so an iced text would run past the
    /// column. The row is cut with an ellipsis inside the 400 px it is given.
    #[test]
    fn a_long_membership_row_stays_inside_its_column() {
        let name = "n".repeat(200);
        let main = format!("{name} joined the room");
        let tokens = Tokens::light();
        let tile: Element<'_, app::Message> = container(view(
            main.clone(),
            Some("a long reason".to_owned()),
            &tokens,
        ))
        .width(Length::Fixed(400.0))
        .into();
        let mut sim = iced_test::simulator(tile);
        let bounds = sim.find(main.as_str()).expect("the row is shown").bounds();
        assert!(
            bounds.x + bounds.width <= 400.0 + 0.5,
            "the row runs to {} px, past the 400 px column",
            bounds.x + bounds.width
        );
    }
}
