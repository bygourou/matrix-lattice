//! Fixtures for the room settings dialog (W6, task 6.11a): plain `lattice_core::api` data, no
//! network.

use lattice_core::api::rooms::{
    HistoryVisibilitySetting, JoinRuleSetting, Permissions, PowerDefaults, RoomAliases,
    RoomSettings, SecuritySettings, UserPowerLevel,
};
use lattice_core::api::{MxcUri, RoomId, UserId};

/// ID of the room of the fixtures.
pub const ROOM_ID: &str = "!design:lattice.test";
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
