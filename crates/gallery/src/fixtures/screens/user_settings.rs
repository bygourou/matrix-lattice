//! Fixtures for the user settings dialog (W6, task 6.12a): plain `lattice_core::api` data, no
//! network.

use std::collections::BTreeMap;

use lattice_core::api::crypto::{
    BackupStatus, CrossSigningStatus, CryptoStatus, DehydrationState, DeviceVerification,
    RecoveryStatus,
};
use lattice_core::api::rooms::{AccountNotificationSettings, NotifyMode};
use lattice_core::api::search::IndexStats;
use lattice_core::api::session::{Account, OwnDevice, OwnDevices, Threepid, ThreepidMedium};
use lattice_core::api::settings::{
    ALL_ROOMS_IN_HOME, ALWAYS_SHOW_TIMESTAMPS, AUTOPLAY_GIFS, AUTOPLAY_VIDEO, SEND_READ_RECEIPTS,
    SHOW_JOIN_LEAVES, TWELVE_HOUR_TIMESTAMPS, URL_PREVIEWS, URL_PREVIEWS_E2EE,
};
use lattice_core::api::{DeviceId, MxcUri, RoomId, UserId};
use serde_json::{Value, json};
use ui::screens::user_settings::appearance::{
    FONT_SCALE_KEY, HIGH_CONTRAST_KEY, SYSTEM_FONT_KEY, THEME_KEY, USE_SYSTEM_FONT_KEY,
};
use ui::widgets::time::now_ms;

/// The own user of the fixtures.
pub const USER_ID: &str = "@alice:example.org";

/// The display name of the own user of the fixtures.
pub const DISPLAY_NAME: &str = "Alice";

/// The email address of the own user of the fixtures.
pub const EMAIL: &str = "alice@example.org";

/// A display name long enough to wrap in the tab (`account_long`).
pub const LONG_DISPLAY_NAME: &str = "Alice Marguerite Wilhelmina Featherstonehaugh-Montgomery";

/// The picture of the own user of the fixtures.
pub fn avatar() -> MxcUri {
    MxcUri::from("mxc://example.org/alice")
}

/// The third-party IDs of the own user of the fixtures: an address and a phone number.
pub fn threepids() -> Vec<Threepid> {
    vec![
        Threepid {
            medium: ThreepidMedium::Email,
            address: EMAIL.to_owned(),
        },
        Threepid {
            medium: ThreepidMedium::Msisdn,
            address: "33612345678".to_owned(),
        },
    ]
}

/// Twelve email addresses of the own user, for the long list of `account_long`.
pub fn many_threepids() -> Vec<Threepid> {
    (1..=12)
        .map(|index| Threepid {
            medium: ThreepidMedium::Email,
            address: format!("alice{index}@example.org"),
        })
        .collect()
}

/// The stored appearance settings of the fixtures, by key: the defaults, or with `dark` the dark
/// look of `appearance_dark` (dark theme, high contrast, text at 125 %). With `system_font` the
/// system font switch is on and the font named (`appearance_system_font`).
pub fn appearance_values(dark: bool, system_font: bool) -> Vec<(&'static str, Value)> {
    let mut values = if dark {
        vec![
            (THEME_KEY, json!("dark")),
            (HIGH_CONTRAST_KEY, json!(true)),
            (FONT_SCALE_KEY, json!(1.25)),
        ]
    } else {
        vec![
            (THEME_KEY, json!("system")),
            (HIGH_CONTRAST_KEY, json!(false)),
            (FONT_SCALE_KEY, json!(1.0)),
        ]
    };
    if system_font {
        values.push((USE_SYSTEM_FONT_KEY, json!(true)));
        values.push((SYSTEM_FONT_KEY, json!("Atkinson Hyperlegible")));
    }
    values
}

/// The stored Account settings of the Preferences and Sidebar fixtures: the keys that differ from
/// the defaults. `all_rooms_in_home` sets the Home switch; `switched` turns the other stored
/// choices the other way round, for `preferences_switched`. Absent keys read as their defaults.
pub fn account_settings(all_rooms_in_home: bool, switched: bool) -> BTreeMap<String, Value> {
    [
        (ALL_ROOMS_IN_HOME.key, json!(all_rooms_in_home)),
        (SEND_READ_RECEIPTS.key, json!(switched)),
        (TWELVE_HOUR_TIMESTAMPS.key, json!(!switched)),
        (ALWAYS_SHOW_TIMESTAMPS.key, json!(switched)),
        (AUTOPLAY_GIFS.key, json!(true)),
        (AUTOPLAY_VIDEO.key, json!(switched)),
        (SHOW_JOIN_LEAVES.key, json!(false)),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value))
    .collect()
}

/// The stored Device settings of the Preferences fixtures: the link previews, on and with the
/// encrypted rooms off by default. `switched` turns the previews off, which hides the encrypted
/// switch, and turns the encrypted one on.
pub fn device_settings(switched: bool) -> BTreeMap<String, Value> {
    [
        (URL_PREVIEWS.key, json!(!switched)),
        (URL_PREVIEWS_E2EE.key, json!(switched)),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value))
    .collect()
}

/// The own user of the fixtures.
pub fn own_user() -> UserId {
    UserId::from(USER_ID)
}

/// The homeserver the account of the fixtures lives on (the Help tab's Advanced section).
pub const HOMESERVER: &str = "https://matrix.example.org";

/// A homeserver URL too long for one line (`help_long_homeserver`).
pub const LONG_HOMESERVER: &str = "https://matrix-synapse-eu-west.homeservers.lattice-test.example.org/_matrix/regional/alice-and-friends/session/7f3c9d2e";

/// The account of the own user on `homeserver_url`: the session the Help tab reads its homeserver
/// from.
pub fn account(homeserver_url: &str) -> Account {
    Account {
        user_id: own_user(),
        device_id: DeviceId::from("LATTICE01"),
        homeserver_url: homeserver_url.to_owned(),
    }
}

/// The account notification settings of the fixtures: every kind of setting, two keywords and
/// one address that gets email notifications.
pub fn notification_settings() -> AccountNotificationSettings {
    AccountNotificationSettings {
        direct_messages: NotifyMode::AllMessages,
        group_chats: NotifyMode::MentionsOnly,
        user_mentions: true,
        room_mentions: false,
        invites: true,
        calls: false,
        keywords: vec!["lattice".to_owned(), "release".to_owned()],
        email_addresses: vec!["alice@example.org".to_owned()],
    }
}

/// The settings of [`notification_settings`], with no address that gets email notifications.
pub fn notification_settings_no_email() -> AccountNotificationSettings {
    AccountNotificationSettings {
        email_addresses: Vec::new(),
        ..notification_settings()
    }
}

/// The settings of [`notification_settings`], with twelve keywords and twelve addresses that get
/// email notifications, for `notifications_long`.
pub fn notification_settings_long() -> AccountNotificationSettings {
    AccountNotificationSettings {
        keywords: (1..=12).map(|index| format!("keyword{index}")).collect(),
        email_addresses: (1..=12)
            .map(|index| format!("alice{index}@example.org"))
            .collect(),
        ..notification_settings()
    }
}

/// The crypto state of the own user: cross-signing set up, with the given device verification,
/// key backup and recovery.
pub fn crypto(
    device: DeviceVerification,
    recovery: RecoveryStatus,
    backup: BackupStatus,
) -> CryptoStatus {
    CryptoStatus {
        cross_signing: CrossSigningStatus::SetUp,
        device,
        backup,
        recovery,
    }
}

/// The crypto state of an account without cross-signing: the device is not verified, and recovery
/// and key backup are off.
pub fn crypto_not_set_up() -> CryptoStatus {
    CryptoStatus {
        cross_signing: CrossSigningStatus::NotSetUp,
        device: DeviceVerification::Unverified,
        backup: BackupStatus::Disabled,
        recovery: RecoveryStatus::Disabled,
    }
}

/// The state the core reports for the dehydrated device after the key entry, for the Labs fixtures
/// that show one: `labs_dehydrated_on` (started), `labs_dehydrated_unsupported` (the server does not
/// support it) and `labs_dehydrated_failed` (the start was refused). `None` for the others.
pub fn dehydration_state(fixture: &str) -> Option<DehydrationState> {
    match fixture {
        "labs_dehydrated_on" => Some(DehydrationState::Started {
            device_id: Some("DEHYDRATED01".to_owned()),
        }),
        "labs_dehydrated_unsupported" => Some(DehydrationState::Unsupported),
        "labs_dehydrated_failed" => Some(DehydrationState::Failed),
        _ => None,
    }
}

/// The users the own user ignores, sorted by user ID, for the Security & Privacy tab.
pub fn ignored_users() -> Vec<UserId> {
    vec![
        UserId::from("@bob:example.org"),
        UserId::from("@carol:example.org"),
        UserId::from("@spam-bot:matrix.example"),
    ]
}

/// Twelve ignored users, for the long list of `security_long`.
pub fn many_ignored_users() -> Vec<UserId> {
    (1..=12)
        .map(|index| UserId::from(format!("@user{index}:example.org")))
        .collect()
}

/// The size of the local search index of the Security & Privacy fixtures: four rooms, 3 MB.
pub fn search_stats() -> IndexStats {
    IndexStats {
        rooms: 4,
        size_bytes: 3 * 1024 * 1024,
    }
}

/// The two invites the bulk options of the Security & Privacy fixtures answer.
pub fn invites() -> Vec<RoomId> {
    vec![
        RoomId::from("!party:example.org"),
        RoomId::from("!book-club:example.org"),
    ]
}

/// The device the fixtures use: the current one of the Sessions tab.
pub const CURRENT_DEVICE: &str = "CURRENTDEV";

/// The other device of the Sessions fixtures that has a name: Bob's phone.
pub const BOB_DEVICE: &str = "BOBPHONE";

/// A device name long enough to wrap in the Sessions tab, for `sessions_long`.
pub const LONG_DEVICE_NAME: &str =
    "Alice's workstation running a very long operating system build name for wrapping";

/// The sessions page of the account provider, for the OIDC fixture.
pub const MANAGE_URL: &str = "https://auth.example.org/account/sessions";

/// The approval page of the new device's sign-in, for the Link new device fixtures.
pub const LINK_APPROVAL_URI: &str = "https://auth.example.org/device/approve";

/// The data of the QR code this device shows for a new device to scan, for the Link new device
/// fixtures.
pub fn link_qr() -> Vec<u8> {
    b"https://rendezvous.example.org/session/7f3a".to_vec()
}

/// One device of the Sessions fixtures.
fn own_device(
    id: &str,
    name: Option<&str>,
    ip: Option<&str>,
    verification: DeviceVerification,
) -> OwnDevice {
    OwnDevice {
        id: DeviceId::from(id),
        name: name.map(str::to_owned),
        last_seen_ip: ip.map(str::to_owned),
        last_seen_ms: None,
        verification,
    }
}

/// The devices of the own user: the current one, Bob's phone, last seen two hours ago, and a
/// device without a name.
pub fn devices() -> OwnDevices {
    let mut bob = own_device(
        BOB_DEVICE,
        Some("Bob's phone"),
        Some("198.51.100.7"),
        DeviceVerification::Unverified,
    );
    bob.last_seen_ms = Some(now_ms().saturating_sub(2 * 3_600_000));
    OwnDevices {
        current: DeviceId::from(CURRENT_DEVICE),
        devices: vec![
            own_device(
                CURRENT_DEVICE,
                Some("Lattice on Linux"),
                Some("192.0.2.1"),
                DeviceVerification::Verified,
            ),
            bob,
            own_device("OLDTAB", None, None, DeviceVerification::Unknown),
        ],
        manage_url: None,
    }
}

/// Only the current device: no other device to sign out, for `sessions_empty`.
pub fn devices_empty() -> OwnDevices {
    OwnDevices {
        devices: vec![own_device(
            CURRENT_DEVICE,
            Some("Lattice on Linux"),
            Some("192.0.2.1"),
            DeviceVerification::Verified,
        )],
        ..devices()
    }
}

/// The current device and twelve others, the first one with a long name, for `sessions_long`.
pub fn devices_long() -> OwnDevices {
    let mut list = devices();
    list.devices.extend((1..=12).map(|index| {
        let name = if index == 1 {
            LONG_DEVICE_NAME.to_owned()
        } else {
            format!("Session {index}")
        };
        own_device(
            &format!("SESSION{index}"),
            Some(&name),
            None,
            DeviceVerification::Unverified,
        )
    }));
    list
}

/// The devices of an OIDC account: the provider manages them, for `sessions_oidc`.
pub fn devices_oidc() -> OwnDevices {
    OwnDevices {
        manage_url: Some(MANAGE_URL.to_owned()),
        ..devices()
    }
}
