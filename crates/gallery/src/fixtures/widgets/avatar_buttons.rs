//! Fixtures for the avatar and buttons page (W5.3a): plain data, no network.

use iced::widget::image::Handle;
use ui::widgets::avatar::{self, Presence};
use ui::widgets::button::{Kind, Size};

/// One avatar of the page.
pub struct AvatarSpec {
    /// Matrix id: the colour and the initials fall back on it.
    pub id: &'static str,
    /// Display name, when there is one.
    pub name: Option<&'static str>,
    /// Width and height in pixels.
    pub size: f32,
    /// Presence dot, when shown.
    pub presence: Option<Presence>,
    /// Rounded square (room or space) instead of a circle (user).
    pub square: bool,
    /// Shows the fixture image instead of the initials.
    pub image: bool,
}

/// One button of the page.
pub struct ButtonSpec {
    /// The variant (filled, outlined, text, destructive).
    pub kind: Kind,
    /// The height: large, medium or small.
    pub size: Size,
    /// Enabled buttons have a message; disabled ones have none.
    pub enabled: bool,
    /// The text shown on the button, already in the fixtures' English (or the language of
    /// the sample, for the long fixture).
    pub label: String,
}

/// One content button of the page: an avatar and a name, with a line of text under it.
pub struct ContentSpec {
    /// Matrix id of the avatar.
    pub id: &'static str,
    /// Display name, shown next to the avatar and sent with the press.
    pub name: &'static str,
    /// The line of text under the name.
    pub body: &'static str,
    /// Enabled content buttons have a message; disabled ones have none.
    pub enabled: bool,
}

/// The content buttons of `fixture`. `content_buttons`: an enabled row, a disabled one, and a
/// row with a very long name and text. Other names: none.
pub fn content_buttons(fixture: &str) -> Vec<ContentSpec> {
    match fixture {
        "content_buttons" => vec![
            ContentSpec {
                id: "@alice:example.org",
                name: "Alice Martin",
                body: "See you at ten.",
                enabled: true,
            },
            ContentSpec {
                id: "@bob:example.org",
                name: "Bob",
                body: "Left the room",
                enabled: false,
            },
            ContentSpec {
                id: "@marguerite:example.org",
                name: "Marguerite-\u{00C9}l\u{00E9}onore de la Fontaine-Vasquez-Okonkwo-Abernathy",
                body: "A very long quoted message that keeps going well past the width of one \
                    line, so that the content button has to wrap its text and grow in height \
                    without moving the avatar away from the name it belongs to.",
                enabled: true,
            },
        ],
        _ => Vec::new(),
    }
}

/// The avatars of `fixture`. `light`: every size, presence, square, initials variants and an
/// image. `long`: very long and CJK display names. `all_states` and unknown names: none.
pub fn avatars(fixture: &str) -> Vec<AvatarSpec> {
    match fixture {
        "light" => light_avatars(),
        "long" => long_avatars(),
        _ => Vec::new(),
    }
}

fn light_avatars() -> Vec<AvatarSpec> {
    let sizes = [avatar::XS, avatar::SM, avatar::MD, avatar::LG, avatar::XL];
    let mut specs: Vec<AvatarSpec> = sizes
        .into_iter()
        .map(|size| AvatarSpec {
            id: "@alice:example.org",
            name: Some("Alice Martin"),
            size,
            presence: None,
            square: false,
            image: false,
        })
        .collect();
    specs.extend(
        [Presence::Online, Presence::Offline, Presence::Unavailable].map(|presence| AvatarSpec {
            id: "@bob:example.org",
            name: Some("Bob"),
            size: avatar::MD,
            presence: Some(presence),
            square: false,
            image: false,
        }),
    );
    specs.push(AvatarSpec {
        id: "!design:example.org",
        name: Some("Design team"),
        size: avatar::LG,
        presence: None,
        square: true,
        image: false,
    });
    specs.push(AvatarSpec {
        id: "!room:example.org",
        name: None,
        size: avatar::LG,
        presence: None,
        square: true,
        image: false,
    });
    for (id, name) in [
        ("@emile:example.org", Some("\u{00C9}mile Zola")),
        ("@fox:example.org", Some("\u{1F98A} Fox")),
        ("@li:example.org", Some("\u{674E}\u{96F7}")),
        ("@alice:example.org", None),
        ("", None),
    ] {
        specs.push(AvatarSpec {
            id,
            name,
            size: avatar::LG,
            presence: None,
            square: false,
            image: false,
        });
    }
    specs.push(AvatarSpec {
        id: "@picture:example.org",
        name: Some("Picture"),
        size: avatar::LG,
        presence: Some(Presence::Online),
        square: false,
        image: true,
    });
    specs
}

fn long_avatars() -> Vec<AvatarSpec> {
    vec![
        AvatarSpec {
            id: "@marguerite:example.org",
            name: Some(
                "Marguerite-\u{00C9}l\u{00E9}onore de la Fontaine-Vasquez-Okonkwo-Abernathy",
            ),
            size: avatar::LG,
            presence: Some(Presence::Unavailable),
            square: false,
            image: false,
        },
        AvatarSpec {
            id: "!a-room-with-a-very-long-identifier:example.org",
            name: Some(
                "\u{674E}\u{96F7}\u{306E}\u{3068}\u{3066}\u{3082}\u{9577}\u{3044}\u{8868}\u{793A}\u{540D}\u{306E}\u{30C6}\u{30B9}\u{30C8}\u{30E6}\u{30FC}\u{30B6}\u{30FC}\u{3067}\u{3059}",
            ),
            size: avatar::LG,
            presence: None,
            square: true,
            image: false,
        },
    ]
}

/// The buttons of `fixture`. `all_states`: every kind, size and enabled state. `long`: each
/// kind with a very long English label (large) and a CJK label (small). Other names: none.
pub fn buttons(fixture: &str) -> Vec<ButtonSpec> {
    match fixture {
        "all_states" => all_states_buttons(),
        "long" => long_buttons(),
        _ => Vec::new(),
    }
}

fn all_states_buttons() -> Vec<ButtonSpec> {
    let mut specs = Vec::new();
    for kind in KINDS {
        for enabled in [true, false] {
            for size in SIZES {
                specs.push(ButtonSpec {
                    kind,
                    size,
                    enabled,
                    label: format!("{} {}", kind_label(kind), size_label(size)),
                });
            }
        }
    }
    specs
}

fn long_buttons() -> Vec<ButtonSpec> {
    let mut specs = Vec::new();
    for kind in KINDS {
        specs.push(ButtonSpec {
            kind,
            size: Size::Large,
            enabled: true,
            label: "Leave the conversation and archive every message from this room".to_owned(),
        });
        specs.push(ButtonSpec {
            kind,
            size: Size::Small,
            enabled: true,
            label: "\u{53D6}\u{6D88}\u{3057}\u{3066}\u{3001}\u{3053}\u{306E}\u{30B9}\u{30DA}\u{30FC}\u{30B9}\u{306E}\u{3059}\u{3079}\u{3066}\u{306E}\u{901A}\u{77E5}\u{3092}\u{505C}\u{6B62}\u{3059}\u{308B}".to_owned(),
        });
    }
    specs
}

/// Every button kind, in display order.
pub const KINDS: [Kind; 5] = [
    Kind::Primary,
    Kind::Secondary,
    Kind::Tertiary,
    Kind::DestructivePrimary,
    Kind::DestructiveSecondary,
];

/// Every button size, in display order.
pub const SIZES: [Size; 3] = [Size::Large, Size::Medium, Size::Small];

/// The label of a kind, in the fixtures' English.
pub fn kind_label(kind: Kind) -> &'static str {
    match kind {
        Kind::Primary => "Primary",
        Kind::Secondary => "Secondary",
        Kind::Tertiary => "Tertiary",
        Kind::DestructivePrimary => "Destructive",
        Kind::DestructiveSecondary => "Destructive secondary",
    }
}

/// The label of a size, in the fixtures' English.
pub fn size_label(size: Size) -> &'static str {
    match size {
        Size::Large => "large",
        Size::Medium => "medium",
        Size::Small => "small",
    }
}

/// The fixture image: a generated 2 by 2 RGBA picture (red, green, blue, yellow).
pub fn image() -> Handle {
    let pixels: Vec<u8> = vec![
        255, 0, 0, 255, //
        0, 255, 0, 255, //
        0, 0, 255, 255, //
        255, 255, 0, 255, //
    ];
    Handle::from_rgba(2, 2, pixels)
}
