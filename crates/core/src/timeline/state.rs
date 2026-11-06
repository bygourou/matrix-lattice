//! State-event content → view-model (W3.9): membership, profile and other state changes
//! shown as a line in the timeline.

use matrix_sdk::ruma::events::room::member::RoomMemberEventContent;
use matrix_sdk::ruma::events::{RedactContent, StateEventContentChange, StaticStateEventContent};
use matrix_sdk_ui::timeline::{
    AnyOtherStateEventContentChange, MemberProfileChange, MembershipChange as SdkMembership,
    RoomMembershipChange, TimelineItemContent,
};

use crate::api::timeline::{
    MembershipChange, MembershipKind, ProfileChange, StateChange, TimelineContent,
};
use crate::api::{MxcUri, UserId};

/// Converts membership changes, profile changes and other state events; `None` for any
/// other content (the caller handles those).
pub(super) fn state_content(content: &TimelineItemContent) -> Option<TimelineContent> {
    match content {
        TimelineItemContent::MembershipChange(change) => Some(membership_to_vm(change)),
        TimelineItemContent::ProfileChange(change) => Some(profile_to_vm(change)),
        TimelineItemContent::OtherState(state) => Some(other_state_to_vm(state.content())),
        TimelineItemContent::MsgLike(_)
        | TimelineItemContent::FailedToParseMessageLike { .. }
        | TimelineItemContent::FailedToParseState { .. }
        | TimelineItemContent::CallInvite
        | TimelineItemContent::RtcNotification { .. } => None,
    }
}

/// Membership change → line. The SDK gives no change when it cannot compute one; such
/// events map to `NotImplemented`, which the UI hides.
fn membership_to_vm(change: &RoomMembershipChange) -> TimelineContent {
    let (reason, user_name) = member_fields(change.content());
    TimelineContent::Membership(MembershipChange {
        user: UserId::from(change.user_id().to_string()),
        change: membership_kind(change.change().unwrap_or(SdkMembership::None)),
        reason,
        user_name,
    })
}

/// The reason and the display name a membership event gives. Redaction drops both.
fn member_fields(
    content: &StateEventContentChange<RoomMemberEventContent>,
) -> (Option<String>, Option<String>) {
    match content {
        StateEventContentChange::Original { content, .. } => {
            (content.reason.clone(), content.displayname.clone())
        }
        StateEventContentChange::Redacted(_) => (None, None),
    }
}

/// Maps every SDK membership change. No `_` arm: a new SDK variant breaks the build.
fn membership_kind(change: SdkMembership) -> MembershipKind {
    match change {
        SdkMembership::Joined => MembershipKind::Joined,
        SdkMembership::Left => MembershipKind::Left,
        SdkMembership::Invited => MembershipKind::Invited,
        SdkMembership::InvitationAccepted => MembershipKind::InvitationAccepted,
        SdkMembership::InvitationRejected => MembershipKind::InvitationRejected,
        SdkMembership::InvitationRevoked => MembershipKind::InvitationRevoked,
        SdkMembership::Kicked => MembershipKind::Kicked,
        SdkMembership::Banned => MembershipKind::Banned,
        SdkMembership::Unbanned => MembershipKind::Unbanned,
        SdkMembership::KickedAndBanned => MembershipKind::KickedAndBanned,
        SdkMembership::Knocked => MembershipKind::Knocked,
        SdkMembership::KnockAccepted => MembershipKind::KnockAccepted,
        SdkMembership::KnockRetracted => MembershipKind::KnockRetracted,
        SdkMembership::KnockDenied => MembershipKind::KnockDenied,
        SdkMembership::None | SdkMembership::Error | SdkMembership::NotImplemented => {
            MembershipKind::NotImplemented
        }
    }
}

/// Profile change → line.
fn profile_to_vm(change: &MemberProfileChange) -> TimelineContent {
    profile_content(
        UserId::from(change.user_id().to_string()),
        change
            .displayname_change()
            .map(|c| (c.old.clone(), c.new.clone())),
        change
            .avatar_url_change()
            .map(|c| c.new.as_ref().map(|url| MxcUri::from(url.to_string()))),
    )
}

/// Builds the profile line from plain values. A change with neither field left means the
/// SDK dropped the content (redacted event).
fn profile_content(
    user: UserId,
    display_name: Option<(Option<String>, Option<String>)>,
    avatar: Option<Option<MxcUri>>,
) -> TimelineContent {
    if display_name.is_none() && avatar.is_none() {
        return TimelineContent::Redacted;
    }
    TimelineContent::ProfileChange(ProfileChange {
        user,
        display_name,
        avatar,
    })
}

/// Other state event → line. Unknown state types keep their event type as the line.
fn other_state_to_vm(state: &AnyOtherStateEventContentChange) -> TimelineContent {
    use AnyOtherStateEventContentChange as Any;
    match state {
        Any::RoomName(c) => with_original(c, |c| StateChange::Name(non_empty(&c.name))),
        Any::RoomTopic(c) => with_original(c, |c| StateChange::Topic(non_empty(&c.topic))),
        Any::RoomAvatar(c) => with_original(c, |c| {
            StateChange::Avatar(c.url.as_ref().map(|url| MxcUri::from(url.to_string())))
        }),
        Any::RoomCanonicalAlias(c) => with_original(c, |c| {
            StateChange::CanonicalAlias(c.alias.as_ref().map(|alias| alias.to_string()))
        }),
        Any::RoomCreate(c) => with_original(c, |_| StateChange::Created),
        Any::RoomEncryption(c) => with_original(c, |_| StateChange::Encryption),
        Any::RoomPowerLevels(c) => with_original(c, |_| StateChange::PowerLevels),
        Any::RoomServerAcl(c) => with_original(c, |_| StateChange::ServerAcl),
        Any::RoomJoinRules(c) => with_original(c, |_| StateChange::JoinRules),
        Any::RoomHistoryVisibility(c) => with_original(c, |_| StateChange::HistoryVisibility),
        Any::RoomGuestAccess(c) => with_original(c, |_| StateChange::GuestAccess),
        Any::RoomPinnedEvents(c) => with_original(c, |_| StateChange::PinnedEvents),
        Any::RoomTombstone(c) => with_original(c, |c| StateChange::Tombstone {
            body: c.body.clone(),
        }),
        Any::PolicyRuleRoom(_)
        | Any::PolicyRuleServer(_)
        | Any::PolicyRuleUser(_)
        | Any::RoomThirdPartyInvite(_)
        | Any::SpaceChild(_)
        | Any::SpaceParent(_)
        | Any::_Custom { .. } => {
            TimelineContent::State(StateChange::Other(state.event_type().to_string()))
        }
    }
}

/// A state line built from the new content. A redacted event has no content left.
fn with_original<C: StaticStateEventContent + RedactContent>(
    change: &StateEventContentChange<C>,
    line: impl FnOnce(&C) -> StateChange,
) -> TimelineContent {
    match change {
        StateEventContentChange::Original { content, .. } => TimelineContent::State(line(content)),
        StateEventContentChange::Redacted(_) => TimelineContent::Redacted,
    }
}

/// An empty name or topic means it was removed.
fn non_empty(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_owned())
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::events::StateEventContentChange;
    use matrix_sdk::ruma::events::room::{
        avatar::RoomAvatarEventContent, canonical_alias::RoomCanonicalAliasEventContent,
        create::RoomCreateEventContent, member::MembershipState, name::RoomNameEventContent,
        tombstone::RoomTombstoneEventContent, topic::RoomTopicEventContent,
    };
    use matrix_sdk::ruma::{owned_mxc_uri, owned_room_alias_id, owned_room_id};
    use matrix_sdk_ui::timeline::AnyOtherStateEventContentChange as Any;

    use super::*;

    fn alice() -> UserId {
        UserId::from("@alice:example.org")
    }

    fn original<C>(content: C) -> StateEventContentChange<C>
    where
        C: StaticStateEventContent + RedactContent,
    {
        StateEventContentChange::Original {
            content,
            prev_content: None,
        }
    }

    fn state(content: Any) -> TimelineContent {
        other_state_to_vm(&content)
    }

    #[test]
    fn join_keeps_the_display_name_of_the_event() {
        let mut member = RoomMemberEventContent::new(MembershipState::Join);
        member.displayname = Some("Alice".into());
        assert_eq!(
            member_fields(&original(member)),
            (None, Some("Alice".into()))
        );
    }

    #[test]
    fn join_without_display_name_has_none() {
        let member = RoomMemberEventContent::new(MembershipState::Join);
        assert_eq!(member_fields(&original(member)), (None, None));
    }

    #[test]
    fn kicked_and_banned_maps_to_kicked_and_banned() {
        assert_eq!(
            membership_kind(SdkMembership::KickedAndBanned),
            MembershipKind::KickedAndBanned
        );
    }

    #[test]
    fn membership_variants_map_one_to_one() {
        let pairs = [
            (SdkMembership::Joined, MembershipKind::Joined),
            (SdkMembership::Left, MembershipKind::Left),
            (SdkMembership::Invited, MembershipKind::Invited),
            (
                SdkMembership::InvitationAccepted,
                MembershipKind::InvitationAccepted,
            ),
            (
                SdkMembership::InvitationRejected,
                MembershipKind::InvitationRejected,
            ),
            (
                SdkMembership::InvitationRevoked,
                MembershipKind::InvitationRevoked,
            ),
            (SdkMembership::Kicked, MembershipKind::Kicked),
            (SdkMembership::Banned, MembershipKind::Banned),
            (SdkMembership::Unbanned, MembershipKind::Unbanned),
            (SdkMembership::Knocked, MembershipKind::Knocked),
            (SdkMembership::KnockAccepted, MembershipKind::KnockAccepted),
            (
                SdkMembership::KnockRetracted,
                MembershipKind::KnockRetracted,
            ),
            (SdkMembership::KnockDenied, MembershipKind::KnockDenied),
        ];
        for (sdk, kind) in pairs {
            assert_eq!(membership_kind(sdk), kind, "{sdk:?}");
        }
    }

    #[test]
    fn none_error_and_not_implemented_map_to_not_implemented() {
        for sdk in [
            SdkMembership::None,
            SdkMembership::Error,
            SdkMembership::NotImplemented,
        ] {
            assert_eq!(
                membership_kind(sdk),
                MembershipKind::NotImplemented,
                "{sdk:?}"
            );
        }
    }

    #[test]
    fn display_name_change_keeps_old_and_new() {
        let content = profile_content(
            alice(),
            Some((Some("Alice".into()), Some("Alice B.".into()))),
            None,
        );
        assert_eq!(
            content,
            TimelineContent::ProfileChange(ProfileChange {
                user: alice(),
                display_name: Some((Some("Alice".into()), Some("Alice B.".into()))),
                avatar: None,
            })
        );
    }

    #[test]
    fn avatar_removed_maps_to_none_inside() {
        let content = profile_content(alice(), None, Some(None));
        assert_eq!(
            content,
            TimelineContent::ProfileChange(ProfileChange {
                user: alice(),
                display_name: None,
                avatar: Some(None),
            })
        );
    }

    #[test]
    fn profile_without_change_is_redacted() {
        assert_eq!(
            profile_content(alice(), None, None),
            TimelineContent::Redacted
        );
    }

    #[test]
    fn room_name_maps_to_name() {
        let content = Any::RoomName(original(RoomNameEventContent::new("Lounge".into())));
        assert_eq!(
            state(content),
            TimelineContent::State(StateChange::Name(Some("Lounge".into())))
        );
    }

    #[test]
    fn empty_name_maps_to_no_name() {
        let content = Any::RoomName(original(RoomNameEventContent::new(String::new())));
        assert_eq!(
            state(content),
            TimelineContent::State(StateChange::Name(None))
        );
    }

    #[test]
    fn room_topic_maps_to_topic() {
        let content = Any::RoomTopic(original(RoomTopicEventContent::new("Rust".into())));
        assert_eq!(
            state(content),
            TimelineContent::State(StateChange::Topic(Some("Rust".into())))
        );
    }

    #[test]
    fn room_avatar_maps_to_avatar_uri() {
        let mut avatar = RoomAvatarEventContent::new();
        avatar.url = Some(owned_mxc_uri!("mxc://example.org/abc"));
        assert_eq!(
            state(Any::RoomAvatar(original(avatar))),
            TimelineContent::State(StateChange::Avatar(Some(MxcUri::from(
                "mxc://example.org/abc"
            ))))
        );
    }

    #[test]
    fn canonical_alias_maps_to_alias_text() {
        let mut content = RoomCanonicalAliasEventContent::new();
        content.alias = Some(owned_room_alias_id!("#lounge:example.org"));
        assert_eq!(
            state(Any::RoomCanonicalAlias(original(content))),
            TimelineContent::State(StateChange::CanonicalAlias(Some(
                "#lounge:example.org".into()
            )))
        );
    }

    #[test]
    fn room_create_maps_to_created() {
        let content = RoomCreateEventContent::new_v11();
        assert_eq!(
            state(Any::RoomCreate(original(content))),
            TimelineContent::State(StateChange::Created)
        );
    }

    #[test]
    fn tombstone_maps_to_body() {
        let content =
            RoomTombstoneEventContent::new("Moved".into(), owned_room_id!("!new:example.org"));
        assert_eq!(
            state(Any::RoomTombstone(original(content))),
            TimelineContent::State(StateChange::Tombstone {
                body: "Moved".into()
            })
        );
    }

    #[test]
    fn unknown_state_type_maps_to_other() {
        let content = Any::_Custom {
            event_type: "com.example.custom".into(),
        };
        assert_eq!(
            state(content),
            TimelineContent::State(StateChange::Other("com.example.custom".into()))
        );
    }
}
