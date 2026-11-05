//! Fixtures for the display widgets page (W5.3a): what each fixture shows (icons, icon
//! buttons, badge counts, the separator label). No network.

use ui::widgets::badge::Kind;
use ui::widgets::icon::Icon;

/// The fixture with a short row of icons: the default.
pub const LIGHT: &str = "light";

/// The fixture with the whole icon set and every state.
pub const ALL_STATES: &str = "all_states";

/// The fixture with the longest content: a long separator label, huge counts, and twenty
/// icon buttons that wrap.
pub const LONG: &str = "long";

/// An icon button of a fixture: enabled (it has a press) or disabled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Button {
    pub icon: Icon,
    pub enabled: bool,
}

/// What a fixture shows.
#[derive(Debug, Clone, Copy)]
pub struct Shape {
    /// Icons of the icon set section.
    pub icons: &'static [Icon],
    /// Icon buttons, in order.
    pub buttons: &'static [Button],
    /// Badge counts of each kind row, in order.
    pub badge_counts: &'static [u32],
    /// Label of the labelled separator.
    pub rule_label: &'static str,
}

/// Icons of the `light` fixture.
const LIGHT_ICONS: &[Icon] = &[
    Icon::Chat,
    Icon::Close,
    Icon::Check,
    Icon::Search,
    Icon::Settings,
    Icon::Notifications,
    Icon::Lock,
    Icon::Send,
];

/// The two buttons of the short fixtures: one enabled, one disabled.
const TWO_BUTTONS: &[Button] = &[
    Button {
        icon: Icon::Edit,
        enabled: true,
    },
    Button {
        icon: Icon::Close,
        enabled: false,
    },
];

/// Twenty buttons for `long`, every fourth disabled.
const TWENTY_BUTTONS: &[Button] = &[
    Button {
        icon: Icon::Edit,
        enabled: true,
    },
    Button {
        icon: Icon::Close,
        enabled: true,
    },
    Button {
        icon: Icon::Check,
        enabled: true,
    },
    Button {
        icon: Icon::Copy,
        enabled: false,
    },
    Button {
        icon: Icon::Delete,
        enabled: true,
    },
    Button {
        icon: Icon::Reply,
        enabled: true,
    },
    Button {
        icon: Icon::Share,
        enabled: true,
    },
    Button {
        icon: Icon::Pin,
        enabled: false,
    },
    Button {
        icon: Icon::Link,
        enabled: true,
    },
    Button {
        icon: Icon::Download,
        enabled: true,
    },
    Button {
        icon: Icon::Attachment,
        enabled: true,
    },
    Button {
        icon: Icon::Reaction,
        enabled: false,
    },
    Button {
        icon: Icon::MicOn,
        enabled: true,
    },
    Button {
        icon: Icon::VideoCall,
        enabled: true,
    },
    Button {
        icon: Icon::Favourite,
        enabled: true,
    },
    Button {
        icon: Icon::Warning,
        enabled: false,
    },
    Button {
        icon: Icon::Send,
        enabled: true,
    },
    Button {
        icon: Icon::History,
        enabled: true,
    },
    Button {
        icon: Icon::Devices,
        enabled: true,
    },
    Button {
        icon: Icon::SignOut,
        enabled: false,
    },
];

/// Badge counts of the short fixtures: nothing, one, a single digit, two digits, a capped
/// count.
const BADGE_COUNTS: &[u32] = &[0, 1, 9, 99, 1000];

/// Badge counts of `long`: the edges of the cap and the largest count.
const LONG_BADGE_COUNTS: &[u32] = &[0, 12, 999, 1000, 123_456, u32::MAX];

/// Label of the separator in the short fixtures.
const RULE_LABEL: &str = "Today";

/// A label far longer than the rule it sits on.
const LONG_RULE_LABEL: &str = "A very long separator label that keeps on going well past the \
    width of one line, so that the rule has to make room for the whole caption and the text \
    still wraps and stays readable at either side of the rule";

/// Badge kinds, in order.
pub const BADGE_KINDS: &[Kind] = &[Kind::Neutral, Kind::Highlight, Kind::Mention];

/// Spinner phases, in radians: the arc at the start, a third of a turn on, and two thirds.
pub const SPINNER_PHASES: &[f32] = &[0.0, 2.1, 4.2];

/// What `fixture` shows. An unknown name shows what `light` shows.
pub fn shape(fixture: &str) -> Shape {
    match fixture {
        ALL_STATES => Shape {
            icons: Icon::ALL,
            buttons: TWO_BUTTONS,
            badge_counts: BADGE_COUNTS,
            rule_label: RULE_LABEL,
        },
        LONG => Shape {
            icons: Icon::ALL,
            buttons: TWENTY_BUTTONS,
            badge_counts: LONG_BADGE_COUNTS,
            rule_label: LONG_RULE_LABEL,
        },
        _ => Shape {
            icons: LIGHT_ICONS,
            buttons: TWO_BUTTONS,
            badge_counts: BADGE_COUNTS,
            rule_label: RULE_LABEL,
        },
    }
}
