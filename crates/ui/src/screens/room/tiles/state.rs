//! One-line text of the membership, profile and room state events.
//!
//! The text is "{who} {what}": the actor first, then the target. Names come from the event
//! only: the sender's display name when the sender is the subject, the user id otherwise.

use lattice_core::api::UserId;
use lattice_core::api::timeline::{
    EventItem, MembershipChange, MembershipKind, ProfileChange, StateChange, TimelineContent,
};

use crate::t;

/// Name shown for `user` in `event`: the display name of the sender when `user` is the sender
/// (the only display name the event carries), the user id otherwise.
pub fn name(event: &EventItem, user: &UserId) -> String {
    match &event.sender_name {
        Some(name) if *user == event.sender => name.clone(),
        _ => user.as_str().to_owned(),
    }
}

/// The one-line text of a membership, profile or state event. Other contents give an empty
/// string (they are drawn by their own tile).
pub fn line(event: &EventItem) -> String {
    match &event.content {
        TimelineContent::Membership(change) => membership(event, change),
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
        }) if !reason.is_empty() => Some(format!("{} {reason}", t!("w6-tile-reason"))),
        TimelineContent::State(StateChange::Tombstone { body }) if !body.is_empty() => {
            Some(body.clone())
        }
        _ => None,
    }
}

fn membership(event: &EventItem, change: &MembershipChange) -> String {
    let user = name(event, &change.user);
    let actor = name(event, &event.sender);
    let fragment = match change.change {
        MembershipKind::Joined => return format!("{user} {}", t!("w6-tile-joined-room")),
        MembershipKind::Left => return format!("{user} {}", t!("w6-tile-left-room")),
        MembershipKind::InvitationAccepted => {
            return format!("{user} {}", t!("w6-tile-accepted-invite"));
        }
        MembershipKind::InvitationRejected => {
            return format!("{user} {}", t!("w6-tile-rejected-invite"));
        }
        MembershipKind::Knocked => return format!("{user} {}", t!("w6-tile-knocked")),
        MembershipKind::KnockRetracted => {
            return format!("{user} {}", t!("w6-tile-knock-withdrawn"));
        }
        MembershipKind::Invited => t!("w6-tile-invited"),
        MembershipKind::InvitationRevoked => t!("w6-tile-withdrew-invite"),
        MembershipKind::Kicked => t!("w6-tile-removed"),
        MembershipKind::Banned => t!("w6-tile-banned"),
        MembershipKind::Unbanned => t!("w6-tile-unbanned"),
        MembershipKind::KickedAndBanned => t!("w6-tile-removed-and-banned"),
        MembershipKind::KnockAccepted => t!("w6-tile-knock-accepted"),
        MembershipKind::KnockDenied => t!("w6-tile-knock-denied"),
        MembershipKind::NotImplemented => t!("w6-tile-membership-changed"),
    };
    format!("{actor} {fragment} {user}")
}

/// "Alice changed their display name to Alice", "Alice removed their profile picture". When
/// both changed, both are said: "Alice changed their display name to Al and removed their
/// profile picture".
fn profile(event: &EventItem, change: &ProfileChange) -> String {
    let user = name(event, &change.user);
    let display = match &change.display_name {
        Some((_, Some(new))) => Some(format!("{} {new}", t!("w6-tile-display-name-changed"))),
        Some((_, None)) => Some(t!("w6-tile-display-name-removed")),
        None => None,
    };
    let avatar = match &change.avatar {
        Some(Some(_)) => Some(t!("w6-tile-avatar-changed")),
        Some(None) => Some(t!("w6-tile-avatar-removed")),
        None => None,
    };
    let fragment = match (display, avatar) {
        (Some(display), Some(avatar)) => {
            format!("{display} {} {avatar}", t!("w6-tile-and"))
        }
        (Some(only), None) | (None, Some(only)) => only,
        (None, None) => t!("w6-tile-verb-profile"),
    };
    format!("{user} {fragment}")
}

fn state(event: &EventItem, change: &StateChange) -> String {
    let who = name(event, &event.sender);
    let fragment = match change {
        StateChange::Name(Some(name)) => format!("{} {name}", t!("w6-tile-name-changed")),
        StateChange::Name(None) => t!("w6-tile-name-removed"),
        StateChange::Topic(Some(topic)) => format!("{} {topic}", t!("w6-tile-topic-changed")),
        StateChange::Topic(None) => t!("w6-tile-topic-removed"),
        StateChange::Avatar(Some(_)) => t!("w6-tile-room-avatar-changed"),
        StateChange::Avatar(None) => t!("w6-tile-room-avatar-removed"),
        StateChange::CanonicalAlias(Some(alias)) => {
            format!("{} {alias}", t!("w6-tile-alias-changed"))
        }
        StateChange::CanonicalAlias(None) => t!("w6-tile-alias-removed"),
        StateChange::Created => t!("w6-tile-created"),
        StateChange::Encryption => t!("w6-tile-encryption-enabled"),
        StateChange::Tombstone { .. } => t!("w6-tile-upgraded"),
        StateChange::PowerLevels
        | StateChange::ServerAcl
        | StateChange::JoinRules
        | StateChange::HistoryVisibility
        | StateChange::GuestAccess
        | StateChange::PinnedEvents
        | StateChange::Other(_) => t!("w6-tile-settings-changed"),
    };
    format!("{who} {fragment}")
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
        }
    }

    fn membership_event(sender: &str, user: &str, kind: MembershipKind) -> EventItem {
        event(
            sender,
            Some("Alice"),
            TimelineContent::Membership(MembershipChange {
                user: UserId::from(user),
                change: kind,
                reason: None,
            }),
        )
    }

    #[test]
    fn name_uses_display_name_only_for_the_sender() {
        let e = event("@alice:x", Some("Alice"), TimelineContent::Redacted);
        assert_eq!(name(&e, &UserId::from("@alice:x")), "Alice");
        assert_eq!(name(&e, &UserId::from("@bob:x")), "@bob:x");
    }

    #[test]
    fn joined_line_names_the_user() {
        let e = membership_event("@alice:x", "@alice:x", MembershipKind::Joined);
        assert_eq!(line(&e), "Alice joined the room");
    }

    #[test]
    fn invite_names_the_sender_then_the_target() {
        let e = membership_event("@alice:x", "@bob:x", MembershipKind::Invited);
        assert_eq!(line(&e), "Alice invited @bob:x");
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
            }),
        );
        assert_eq!(line(&e), "Alice removed @bob:x");
        assert_eq!(detail(&e).as_deref(), Some("Reason: spam"));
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
        assert_eq!(line(&e), "Alice changed their display name to Alice");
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
        assert_eq!(line(&e), "Alice removed their profile picture");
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
            line(&e),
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
        assert_eq!(line(&e), "Alice changed the room name to Team");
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
}
