//! Fixtures (plain data) of the menu and tooltip page (W5.3c): the entries of the menu, and
//! whether the menu or the context menu starts open. No network.

/// One entry of the menu, as plain data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    /// An action. `enabled: false` draws it disabled.
    Action {
        label: &'static str,
        destructive: bool,
        enabled: bool,
    },
    /// A rule between groups.
    Separator,
    /// A heading above a group.
    Header(&'static str),
}

/// What the page starts with.
#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    /// Whether the menu button's list starts open.
    pub menu_open: bool,
    /// Where the context menu starts open, in window coordinates. `None` when closed.
    pub context_at: Option<(f32, f32)>,
    pub entries: Vec<Entry>,
    /// Whether the menu is opened by an icon-only trigger instead of a labelled button.
    pub icon_only_trigger: bool,
}

/// The entries of the default menu.
const SHORT: &[Entry] = &[
    Entry::Header("Room"),
    Entry::Action {
        label: "Rename",
        destructive: false,
        enabled: true,
    },
    Entry::Action {
        label: "Copy link",
        destructive: false,
        enabled: true,
    },
    Entry::Action {
        label: "Mute notifications",
        destructive: false,
        enabled: false,
    },
    Entry::Separator,
    Entry::Action {
        label: "Leave room",
        destructive: true,
        enabled: true,
    },
    Entry::Action {
        label: "Delete room",
        destructive: true,
        enabled: true,
    },
];

/// Many entries with long labels: the list scrolls and the labels wrap.
const LONG: &[Entry] = &[
    Entry::Header("Conversations with a very long heading that wraps across the menu width"),
    Entry::Action {
        label: "A conversation whose title is long enough to need more than one line in the list",
        destructive: false,
        enabled: true,
    },
    Entry::Action {
        label: "Another conversation with an equally long title, to fill the menu",
        destructive: false,
        enabled: true,
    },
    Entry::Action {
        label: "Third conversation title, also long, so the list must scroll",
        destructive: false,
        enabled: true,
    },
    Entry::Action {
        label: "Fourth conversation title, long again",
        destructive: false,
        enabled: true,
    },
    Entry::Action {
        label: "Fifth conversation title",
        destructive: false,
        enabled: true,
    },
    Entry::Action {
        label: "Sixth conversation title",
        destructive: false,
        enabled: true,
    },
    Entry::Action {
        label: "Seventh conversation title",
        destructive: false,
        enabled: true,
    },
    Entry::Action {
        label: "Eighth conversation title",
        destructive: false,
        enabled: true,
    },
    Entry::Action {
        label: "Ninth conversation title",
        destructive: false,
        enabled: true,
    },
    Entry::Separator,
    Entry::Action {
        label: "Delete every conversation in this list",
        destructive: true,
        enabled: true,
    },
];

/// The scene of the named fixture: `closed` (default), `menu_open`, `context_open`, `long`,
/// `icon_trigger` (the menu opened by an icon-only button). Unknown names fall back to `closed`.
pub fn scene(fixture: &str) -> Scene {
    match fixture {
        "menu_open" => Scene {
            menu_open: true,
            context_at: None,
            entries: SHORT.to_vec(),
            icon_only_trigger: false,
        },
        "context_open" => Scene {
            menu_open: false,
            context_at: Some((160.0, 260.0)),
            entries: SHORT.to_vec(),
            icon_only_trigger: false,
        },
        "long" => Scene {
            menu_open: true,
            context_at: None,
            entries: LONG.to_vec(),
            icon_only_trigger: false,
        },
        "icon_trigger" => Scene {
            menu_open: false,
            context_at: None,
            entries: SHORT.to_vec(),
            icon_only_trigger: true,
        },
        _ => Scene {
            menu_open: false,
            context_at: None,
            entries: SHORT.to_vec(),
            icon_only_trigger: false,
        },
    }
}
