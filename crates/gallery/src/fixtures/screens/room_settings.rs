//! Fixtures for the room settings dialog (W6, task 6.11a): plain `lattice_core::api` data, no
//! network.

use lattice_core::api::rooms::{
    BannedMember, BridgeEntity, BridgeInfo, HistoryVisibilitySetting, JoinRuleSetting, Permissions,
    PowerDefaults, RoomAdvanced, RoomAliases, RoomModeration, RoomSettings, SecuritySettings,
    ServerAcl, UserPowerLevel,
};
use lattice_core::api::{MxcUri, RoomId, UserId};

/// ID of the room of the fixtures.
pub const ROOM_ID: &str = "!design:lattice.test";
/// ID of the earlier room that the upgraded room replaces.
pub const PREDECESSOR_ID: &str = "!design-v10:lattice.test";
/// Name of the room of the fixtures.
pub const ROOM_NAME: &str = "Design review";
/// Topic of the room.
pub const TOPIC: &str = "Weekly sync of the Lattice team, notes in the pinned messages";
/// Main address of the room.
pub const ALIAS: &str = "#design:lattice.test";

/// Alice, an admin. The own user of the admin fixtures.
pub const ALICE: &str = "@alice:lattice.test";
/// Bob, a moderator. The own user of the moderator fixtures.
pub const BOB: &str = "@bob:lattice.test";
/// Carol, a member without a power level.
pub const CAROL: &str = "@carol:lattice.test";

/// The ID of the room of the fixtures.
pub fn room_id() -> RoomId {
    RoomId::from(ROOM_ID)
}

/// A user ID of the fixtures.
pub fn user(id: &str) -> UserId {
    UserId::from(id)
}

/// The room settings: name, topic, URL previews on, no avatar.
pub fn settings() -> RoomSettings {
    RoomSettings {
        room: room_id(),
        name: Some(ROOM_NAME.to_owned()),
        topic: Some(TOPIC.to_owned()),
        avatar: None,
        url_previews: true,
    }
}

/// The room settings of a room with a long name and topic, the avatar set.
pub fn settings_long() -> RoomSettings {
    RoomSettings {
        room: room_id(),
        name: Some(
            "Design review and product planning for the Lattice client, Windows, macOS and Linux"
                .to_owned(),
        ),
        topic: Some(
            "Weekly sync of the Lattice team: roadmap, open design questions, the bugs that block \
             the next release, and the notes of the last user tests, kept in the pinned messages"
                .to_owned(),
        ),
        avatar: Some(MxcUri::from("mxc://lattice.test/design-avatar")),
        url_previews: false,
    }
}

/// The addresses of the room: one main address, one more local address, one published.
pub fn aliases() -> RoomAliases {
    RoomAliases {
        room: room_id(),
        canonical: Some(ALIAS.to_owned()),
        published: vec![ALIAS.to_owned()],
        local: vec![ALIAS.to_owned(), "#weekly:lattice.test".to_owned()],
    }
}

/// Eight addresses of the room: the main one, published, and seven more local ones.
pub fn aliases_long() -> RoomAliases {
    let local: Vec<String> = [
        ALIAS,
        "#weekly:lattice.test",
        "#design-team-planning:lattice.test",
        "#design-review-archive:lattice.test",
        "#ux-research:lattice.test",
        "#accessibility:lattice.test",
        "#release-notes:lattice.test",
        "#lattice-design-announcements:matrix.test",
    ]
    .iter()
    .map(|alias| (*alias).to_owned())
    .collect();
    RoomAliases {
        room: room_id(),
        canonical: Some(ALIAS.to_owned()),
        published: vec![ALIAS.to_owned(), "#release-notes:lattice.test".to_owned()],
        local,
    }
}

/// The security settings: invite only, encrypted, history shared with the members.
pub fn security() -> SecuritySettings {
    SecuritySettings {
        room: room_id(),
        join_rule: Some(JoinRuleSetting::Invite),
        guest_access: false,
        history_visibility: Some(HistoryVisibilitySetting::Shared),
        encrypted: true,
    }
}

/// The security settings of a space: public, with its history readable by anyone (the preview is
/// on), or invite only with the history shared with the members (the preview is off).
pub fn space_security(public: bool) -> SecuritySettings {
    SecuritySettings {
        room: room_id(),
        join_rule: Some(if public {
            JoinRuleSetting::Public
        } else {
            JoinRuleSetting::Invite
        }),
        guest_access: false,
        history_visibility: Some(if public {
            HistoryVisibilitySetting::WorldReadable
        } else {
            HistoryVisibilitySetting::Shared
        }),
        encrypted: false,
    }
}

/// The Advanced tab of a room on version 10, the recommended one being 11: it can be upgraded.
pub fn advanced_upgradable() -> RoomAdvanced {
    RoomAdvanced {
        room: room_id(),
        version: Some("10".to_owned()),
        recommended_version: Some("11".to_owned()),
        can_upgrade: true,
        predecessor: None,
        successor: None,
    }
}

/// The Advanced tab of a room on the recommended version 11: nothing to upgrade.
pub fn advanced_current() -> RoomAdvanced {
    RoomAdvanced {
        room: room_id(),
        version: Some("11".to_owned()),
        recommended_version: Some("11".to_owned()),
        can_upgrade: false,
        predecessor: None,
        successor: None,
    }
}

/// The Advanced tab of a room that replaces an earlier room (its predecessor).
pub fn advanced_replaced() -> RoomAdvanced {
    RoomAdvanced {
        predecessor: Some(RoomId::from(PREDECESSOR_ID)),
        ..advanced_current()
    }
}

/// The banned users of the room: one banned with a reason, one banned without one.
pub fn banned() -> Vec<BannedMember> {
    vec![
        BannedMember {
            user: user("@spam:matrix.test"),
            display_name: Some("Spam Bot".to_owned()),
            reason: Some("Posting invite links to unrelated rooms".to_owned()),
            banned_by: user(ALICE),
        },
        BannedMember {
            user: user("@troll:matrix.test"),
            display_name: None,
            reason: None,
            banned_by: user(BOB),
        },
    ]
}

/// The bridges of the room: one to a chat network with a workspace, a bridge bot and its creator,
/// and a minimal one with no names, no workspace, no bot and no creator.
pub fn bridges() -> Vec<BridgeInfo> {
    vec![
        BridgeInfo {
            state_key: "org.example.bridge://telegram/design".to_owned(),
            bridgebot: Some(user("@telegrambot:matrix.test")),
            creator: Some(user(BOB)),
            protocol: BridgeEntity {
                id: "telegram".to_owned(),
                name: Some("Telegram".to_owned()),
                avatar: None,
                url: None,
            },
            network: Some(BridgeEntity {
                id: "lattice-team".to_owned(),
                name: Some("Lattice team".to_owned()),
                avatar: None,
                url: None,
            }),
            channel: BridgeEntity {
                id: "-1001234".to_owned(),
                name: Some("#design".to_owned()),
                avatar: None,
                url: Some("https://t.me/design".to_owned()),
            },
        },
        BridgeInfo {
            state_key: "org.example.bridge://irc/beta".to_owned(),
            bridgebot: None,
            creator: None,
            protocol: BridgeEntity {
                id: "irc".to_owned(),
                name: None,
                avatar: None,
                url: None,
            },
            network: None,
            channel: BridgeEntity {
                id: "#lattice-design:irc.example".to_owned(),
                name: None,
                avatar: None,
                url: None,
            },
        },
    ]
}

/// The moderation data of a room with the two bridges of [`bridges`] and no server ACL.
pub fn moderation_bridges() -> RoomModeration {
    RoomModeration {
        room: room_id(),
        server_acl: None,
        bridges: bridges(),
    }
}

/// The moderation data of a room with no bridge and no server ACL.
pub fn moderation_empty() -> RoomModeration {
    RoomModeration {
        room: room_id(),
        server_acl: None,
        bridges: Vec::new(),
    }
}

/// The moderation data of a room with a server ACL and no bridge: every server allowed, two
/// patterns denied, servers given by IP address refused.
pub fn moderation_acl() -> RoomModeration {
    RoomModeration {
        room: room_id(),
        server_acl: Some(ServerAcl {
            allow: vec!["*".to_owned()],
            deny: vec!["evil.example".to_owned(), "*.spam.example".to_owned()],
            allow_ip_literals: false,
        }),
        bridges: Vec::new(),
    }
}

/// The power levels of [`permissions`] without the users: no one has a level of their own, so
/// the Roles tab shows its empty-list copy.
pub fn permissions_without_users(own_level: i64) -> Permissions {
    Permissions {
        users: Vec::new(),
        ..permissions(own_level)
    }
}

/// The power levels: Alice admin (100), Bob moderator (50), the defaults of a room. Our own
/// level is `own_level`.
pub fn permissions(own_level: i64) -> Permissions {
    Permissions {
        room: room_id(),
        defaults: PowerDefaults {
            users_default: 0,
            events_default: 0,
            state_default: 50,
            ban: 50,
            kick: 50,
            invite: 0,
            redact: 50,
        },
        events: Vec::new(),
        users: vec![
            UserPowerLevel {
                user: user(ALICE),
                level: 100,
            },
            UserPowerLevel {
                user: user(BOB),
                level: 50,
            },
        ],
        own_level,
    }
}
