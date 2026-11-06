//! Fixtures of the overlays page (W5.3c): the dialog, the toasts and the tabs of each fixture.
//! Plain data, no network.

use ui::widgets::icon::Icon;
use ui::widgets::toast::Kind;

/// A dialog to open: its texts, and whether its primary action is destructive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogSpec {
    pub title: &'static str,
    pub body: &'static str,
    pub primary: &'static str,
    pub secondary: &'static str,
    pub destructive: bool,
    /// Whether a click on the scrim or the close button dismisses the dialog. `false` blocks.
    pub dismissable: bool,
}

/// A toast to show: its kind, text and action labels, in order (at most two are drawn).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastSpec {
    pub kind: Kind,
    pub text: &'static str,
    pub actions: &'static [&'static str],
}

/// A tab to show: its label, its icon, and whether it can be chosen.
#[derive(Debug, Clone, PartialEq)]
pub struct TabSpec {
    pub label: &'static str,
    pub icon: Option<Icon>,
    pub enabled: bool,
}

/// What the page shows: an open dialog (if any), the toasts in order, and the tabs.
#[derive(Debug, Clone, PartialEq)]
pub struct Overlays {
    pub dialog: Option<DialogSpec>,
    pub toasts: Vec<ToastSpec>,
    pub tabs: Vec<TabSpec>,
}

/// A title far longer than the box, to check that it wraps.
const LONG_TITLE: &str = "Permanently remove the encrypted messages, files and reactions you sent in this conversation from every device on which this account is signed in";

/// A body far longer than the box, to check that it wraps.
const LONG_BODY: &str = "This removes the message for everyone in the room, including the people who joined after it was sent. Their copies of the message, its attachments, its thread replies and every reaction on it are removed too, on all of their devices, and this cannot be undone once it is done. Do you want to continue?";

/// The overlays of the named fixture: `dialog` (default), `dialog_destructive`, `blocking`,
/// `toasts`, `tabs`, `long`.
pub fn overlays(fixture: &str) -> Overlays {
    match fixture {
        "dialog_destructive" => Overlays {
            dialog: Some(DialogSpec {
                title: "Delete message?",
                body: "This removes the message for everyone in the room. It cannot be undone.",
                primary: "Delete",
                secondary: "Cancel",
                destructive: true,
                dismissable: true,
            }),
            ..plain()
        },
        "blocking" => Overlays {
            dialog: Some(DialogSpec {
                title: "Verify this device?",
                body: "Verification is needed before you can read older messages. It cannot be closed until you choose an answer.",
                primary: "Verify",
                secondary: "Later",
                destructive: false,
                dismissable: false,
            }),
            tabs: short_tabs(),
            ..plain()
        },
        "toasts" => Overlays {
            toasts: five_toasts(),
            ..plain()
        },
        "tabs" => Overlays {
            tabs: short_tabs(),
            ..plain()
        },
        "long" => Overlays {
            dialog: Some(DialogSpec {
                title: LONG_TITLE,
                body: LONG_BODY,
                primary: "Leave",
                secondary: "Cancel",
                destructive: true,
                dismissable: true,
            }),
            toasts: six_toasts(),
            tabs: long_tabs(),
        },
        _ => Overlays {
            dialog: Some(DialogSpec {
                title: "Leave room?",
                body: "You will no longer receive messages from this room. You can be invited back later.",
                primary: "Leave",
                secondary: "Cancel",
                destructive: false,
                dismissable: true,
            }),
            ..plain()
        },
    }
}

/// Nothing open, no toasts, no tabs.
fn plain() -> Overlays {
    Overlays {
        dialog: None,
        toasts: Vec::new(),
        tabs: Vec::new(),
    }
}

/// Five toasts: the fifth waits in the queue, so it is not drawn. The fourth has two actions.
fn five_toasts() -> Vec<ToastSpec> {
    vec![
        ToastSpec {
            kind: Kind::Info,
            text: "Invitation sent",
            actions: &[],
        },
        ToastSpec {
            kind: Kind::Success,
            text: "Room created",
            actions: &["View"],
        },
        ToastSpec {
            kind: Kind::Error,
            text: "Could not reach the server",
            actions: &["Retry"],
        },
        ToastSpec {
            kind: Kind::Info,
            text: "Verification requested from another device",
            actions: &["Verify", "Decline"],
        },
        ToastSpec {
            kind: Kind::Success,
            text: "Settings saved",
            actions: &[],
        },
    ]
}

/// Six toasts, two of them with a long text.
fn six_toasts() -> Vec<ToastSpec> {
    let mut toasts = five_toasts();
    toasts.truncate(4);
    toasts.push(ToastSpec {
        kind: Kind::Error,
        text: "The message could not be decrypted because the key backup it needs is not available on this device, so it stays hidden until the backup is restored",
        actions: &["Restore"],
    });
    toasts.push(ToastSpec {
        kind: Kind::Info,
        text: "Two rooms were hidden by the filter you set last week and are now listed again",
        actions: &[],
    });
    toasts
}

/// Three tabs, the first with an icon; the last one is disabled.
fn short_tabs() -> Vec<TabSpec> {
    vec![
        tab("Account", Some(Icon::User), true),
        tab("Notifications", None, true),
        tab("Security", None, false),
    ]
}

/// Twelve tabs, too many for the window's width.
fn long_tabs() -> Vec<TabSpec> {
    [
        ("General", Some(Icon::Settings)),
        ("Account", Some(Icon::User)),
        ("Security", None),
        ("Notifications", None),
        ("Sidebar", None),
        ("Appearance", None),
        ("Accessibility", None),
        ("Labs", None),
        ("Encryption", None),
        ("Devices", None),
        ("Keyboard shortcuts", None),
        ("Help and about", None),
    ]
    .into_iter()
    .map(|(label, icon)| tab(label, icon, true))
    .collect()
}

/// A tab spec, enabled or not.
fn tab(label: &'static str, icon: Option<Icon>, enabled: bool) -> TabSpec {
    TabSpec {
        label,
        icon,
        enabled,
    }
}
