//! The keyboard shortcuts of the app, as one table (F55). The defaults mirror element-web
//! (`accessibility/KeyboardShortcuts.ts`), with the Ctrl keys of Linux and Windows: Ctrl on those
//! systems, Cmd on macOS through `Modifiers::command()`.
//!
//! Each [`Binding`] says whether the app supports it. The global shortcuts are looked up with
//! [`action_for`] (see `app.rs`). The keys owned by a widget (the composer, the autocomplete popup,
//! the room list) are listed here too, so the keyboard settings tab shows them, but [`action_for`]
//! does not look at them: the widget takes them. The keyboard settings tab is generated from
//! [`defaults`]: its unsupported entries are hidden.

use iced::keyboard::key::{Code, Named, Physical};
use iced::keyboard::{Key, Modifiers};

use crate::t;

/// The groups of the keyboard settings tab, in the order it shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Navigation,
    Room,
    RoomList,
    Composer,
    Calls,
    Accessibility,
    Autocomplete,
}

impl Category {
    /// Every category, in the order of the settings tab.
    pub const ALL: [Category; 7] = [
        Category::Navigation,
        Category::Room,
        Category::RoomList,
        Category::Composer,
        Category::Calls,
        Category::Accessibility,
        Category::Autocomplete,
    ];
}

/// The actions with a default key in element-web, except the labs ones. Element also has
/// room-list keys for clearing the filter and the resize handle of the room list panel, and
/// completion keys for the autocomplete: element-web gives them no default key, so they have no
/// variant here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    // Navigation
    ToggleUserMenu,
    ToggleRoomSidePanel,
    ToggleSpacePanel,
    ShowKeyboardSettings,
    GoToHome,
    FilterRooms,
    SelectNextUnreadRoom,
    SelectPrevUnreadRoom,
    SelectNextRoom,
    SelectPrevRoom,
    NextFolder,
    PrevFolder,
    OpenUserSettings,
    SwitchToSpaceByNumber,
    PreviousVisitedRoomOrSpace,
    NextVisitedRoomOrSpace,
    NextLandmark,
    PreviousLandmark,
    LockApp,
    NextTab,
    PrevTab,
    CloseTab,
    SwitchToTab,
    // Room
    SearchInRoom,
    UploadFile,
    DismissReadMarker,
    JumpToOldestUnread,
    ScrollUp,
    ScrollDown,
    JumpToFirstMessage,
    JumpToLatestMessage,
    // Room list
    SelectRoomInRoomList,
    CollapseRoomListSection,
    ExpandRoomListSection,
    NextRoom,
    PrevRoom,
    // Composer
    SendMessage,
    NewLine,
    FormatBold,
    FormatItalics,
    FormatQuote,
    FormatLink,
    FormatCode,
    EditUndo,
    EditRedo,
    MoveCursorToStart,
    MoveCursorToEnd,
    CancelReplyOrEdit,
    EditNextMessage,
    EditPrevMessage,
    SelectNextSendHistory,
    SelectPrevSendHistory,
    // Calls
    ToggleMicInCall,
    ToggleWebcamInCall,
    // Accessibility
    Escape,
    Enter,
    Space,
    Backspace,
    Delete,
    Home,
    End,
    ArrowLeft,
    ArrowUp,
    ArrowRight,
    ArrowDown,
    Comma,
    Save,
    // Autocomplete
    CancelAutocomplete,
    NextSelectionInAutocomplete,
    PrevSelectionInAutocomplete,
}

impl Action {
    /// The group of the settings tab this action is listed under.
    pub fn category(self) -> Category {
        match self {
            Action::ToggleUserMenu
            | Action::ToggleRoomSidePanel
            | Action::ToggleSpacePanel
            | Action::ShowKeyboardSettings
            | Action::GoToHome
            | Action::FilterRooms
            | Action::SelectNextUnreadRoom
            | Action::SelectPrevUnreadRoom
            | Action::SelectNextRoom
            | Action::SelectPrevRoom
            | Action::NextFolder
            | Action::PrevFolder
            | Action::OpenUserSettings
            | Action::SwitchToSpaceByNumber
            | Action::PreviousVisitedRoomOrSpace
            | Action::NextVisitedRoomOrSpace
            | Action::NextLandmark
            | Action::PreviousLandmark
            | Action::LockApp
            | Action::NextTab
            | Action::PrevTab
            | Action::CloseTab
            | Action::SwitchToTab => Category::Navigation,
            Action::SearchInRoom
            | Action::UploadFile
            | Action::DismissReadMarker
            | Action::JumpToOldestUnread
            | Action::ScrollUp
            | Action::ScrollDown
            | Action::JumpToFirstMessage
            | Action::JumpToLatestMessage => Category::Room,
            Action::SelectRoomInRoomList
            | Action::CollapseRoomListSection
            | Action::ExpandRoomListSection
            | Action::NextRoom
            | Action::PrevRoom => Category::RoomList,
            Action::SendMessage
            | Action::NewLine
            | Action::FormatBold
            | Action::FormatItalics
            | Action::FormatQuote
            | Action::FormatLink
            | Action::FormatCode
            | Action::EditUndo
            | Action::EditRedo
            | Action::MoveCursorToStart
            | Action::MoveCursorToEnd
            | Action::CancelReplyOrEdit
            | Action::EditNextMessage
            | Action::EditPrevMessage
            | Action::SelectNextSendHistory
            | Action::SelectPrevSendHistory => Category::Composer,
            Action::ToggleMicInCall | Action::ToggleWebcamInCall => Category::Calls,
            Action::Escape
            | Action::Enter
            | Action::Space
            | Action::Backspace
            | Action::Delete
            | Action::Home
            | Action::End
            | Action::ArrowLeft
            | Action::ArrowUp
            | Action::ArrowRight
            | Action::ArrowDown
            | Action::Comma
            | Action::Save => Category::Accessibility,
            Action::CancelAutocomplete
            | Action::NextSelectionInAutocomplete
            | Action::PrevSelectionInAutocomplete => Category::Autocomplete,
        }
    }

    /// Whether [`action_for`] looks this action up: the app handles it from anywhere. The other
    /// actions are taken by the widget that has the focus (the composer, the room list, the
    /// autocomplete popup), where the same key can mean something else.
    pub fn is_global(self) -> bool {
        self == Action::Escape
            || matches!(
                self.category(),
                Category::Navigation | Category::Room | Category::Calls
            )
    }
}

/// The key of a combo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyName {
    /// A character key, matched without case.
    Char(char),
    /// A named key, such as Escape or an arrow.
    Named(Named),
    /// Any of the digits 0 to 9.
    Digits,
    /// Any of the digits 1 to 9: a room tab (see [`tab_digit`]).
    TabDigits,
}

impl KeyName {
    fn matches(self, key: &Key) -> bool {
        match (self, key) {
            (Self::Char(want), Key::Character(got)) => {
                let mut chars = got.chars();
                matches!((chars.next(), chars.next()), (Some(c), None) if c.eq_ignore_ascii_case(&want))
            }
            (Self::Digits, Key::Character(got)) => {
                got.len() == 1 && got.chars().all(|c| c.is_ascii_digit())
            }
            (Self::TabDigits, Key::Character(got)) => {
                got.len() == 1 && got.chars().all(|c| matches!(c, '1'..='9'))
            }
            (Self::Named(want), Key::Named(got)) => want == *got,
            _ => false,
        }
    }
}

/// A key with its modifiers. `ctrl_or_cmd` is Ctrl, or Cmd on macOS (`Modifiers::command()`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyCombo {
    pub key: KeyName,
    pub ctrl_or_cmd: bool,
    pub alt: bool,
    pub shift: bool,
}

impl KeyCombo {
    /// Whether a key press of `key` with `modifiers` is this combo. The modifiers must match
    /// exactly: a combo with Shift does not match the same key without it, nor the reverse.
    fn matches(self, key: &Key, modifiers: Modifiers) -> bool {
        modifiers.command() == self.ctrl_or_cmd
            && modifiers.alt() == self.alt
            && modifiers.shift() == self.shift
            && self.key.matches(key)
    }
}

/// One shortcut: the action, its keys, and whether the app supports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Binding {
    pub action: Action,
    pub keys: KeyCombo,
    /// The app does it: a global shortcut is handled, or the widget that owns the key does it.
    /// Unsupported entries are kept for the table but hidden from the settings tab.
    pub supported: bool,
}

const fn named(key: Named) -> KeyName {
    KeyName::Named(key)
}

const fn plain(key: KeyName) -> KeyCombo {
    KeyCombo {
        key,
        ctrl_or_cmd: false,
        alt: false,
        shift: false,
    }
}

const fn ctrl(key: KeyName) -> KeyCombo {
    KeyCombo {
        ctrl_or_cmd: true,
        ..plain(key)
    }
}

const fn ctrl_shift(key: KeyName) -> KeyCombo {
    KeyCombo {
        shift: true,
        ..ctrl(key)
    }
}

const fn ctrl_alt(key: KeyName) -> KeyCombo {
    KeyCombo {
        alt: true,
        ..ctrl(key)
    }
}

const fn alt(key: KeyName) -> KeyCombo {
    KeyCombo {
        alt: true,
        ..plain(key)
    }
}

const fn alt_shift(key: KeyName) -> KeyCombo {
    KeyCombo {
        shift: true,
        ..alt(key)
    }
}

const fn shift(key: KeyName) -> KeyCombo {
    KeyCombo {
        shift: true,
        ..plain(key)
    }
}

const fn bind(action: Action, keys: KeyCombo, supported: bool) -> Binding {
    Binding {
        action,
        keys,
        supported,
    }
}

/// The history keys. On macOS Option+Left/Right moves by word in every text field, so the keys are
/// Cmd+[ and Cmd+], as in element-web and the browsers there. Elsewhere Alt+Left/Right, which
/// text fields do not use for editing.
const HISTORY_BACK: KeyCombo = if cfg!(target_os = "macos") {
    ctrl(KeyName::Char('['))
} else {
    alt(named(Named::ArrowLeft))
};
const HISTORY_FORWARD: KeyCombo = if cfg!(target_os = "macos") {
    ctrl(KeyName::Char(']'))
} else {
    alt(named(Named::ArrowRight))
};

/// The keys that go through the room tabs. macOS switches apps with Cmd+Tab, so there they are
/// Cmd+Shift+] and Cmd+Shift+[, as in the browsers.
const NEXT_TAB: KeyCombo = if cfg!(target_os = "macos") {
    ctrl_shift(KeyName::Char(']'))
} else {
    ctrl(named(Named::Tab))
};
const PREV_TAB: KeyCombo = if cfg!(target_os = "macos") {
    ctrl_shift(KeyName::Char('['))
} else {
    ctrl_shift(named(Named::Tab))
};

/// The room tab that Ctrl (Cmd on macOS) and a digit key ask for, from 1 to 9. The digit is the one
/// printed on the key: some layouts (French) type it only with Shift.
pub fn tab_digit(key: &Key, physical: Physical, modifiers: Modifiers) -> Option<usize> {
    if !modifiers.command() || modifiers.alt() || modifiers.shift() {
        return None;
    }
    let digits = [
        Code::Digit1,
        Code::Digit2,
        Code::Digit3,
        Code::Digit4,
        Code::Digit5,
        Code::Digit6,
        Code::Digit7,
        Code::Digit8,
        Code::Digit9,
    ];
    if let Some(index) = digits.into_iter().position(|code| physical == code) {
        return Some(index + 1);
    }
    match key {
        // The number pad.
        Key::Character(typed) => typed.parse().ok().filter(|digit| (1..=9).contains(digit)),
        _ => None,
    }
}

/// The default bindings, in the order of the settings tab within a category. The keys are those
/// of Linux and Windows, except the history keys (see [`HISTORY_BACK`]). Element's macOS-only
/// defaults (open user settings, go home) are listed with the Ctrl key, which is not their key on
/// macOS, and stay unsupported.
const DEFAULTS: &[Binding] = &[
    // Navigation
    bind(Action::ToggleUserMenu, ctrl(KeyName::Char('`')), false),
    bind(Action::ToggleRoomSidePanel, ctrl(KeyName::Char('.')), true),
    bind(
        Action::ToggleSpacePanel,
        ctrl_shift(KeyName::Char('d')),
        false,
    ),
    bind(Action::ShowKeyboardSettings, ctrl(KeyName::Char('/')), true),
    bind(Action::GoToHome, ctrl_alt(KeyName::Char('h')), false),
    bind(Action::FilterRooms, ctrl(KeyName::Char('k')), true),
    bind(
        Action::SelectNextUnreadRoom,
        alt_shift(named(Named::ArrowDown)),
        true,
    ),
    bind(
        Action::SelectPrevUnreadRoom,
        alt_shift(named(Named::ArrowUp)),
        true,
    ),
    bind(Action::SelectNextRoom, alt(named(Named::ArrowDown)), true),
    bind(Action::SelectPrevRoom, alt(named(Named::ArrowUp)), true),
    // Not in Element: the Room folders & labels mod.
    bind(Action::NextFolder, alt(named(Named::PageDown)), true),
    bind(Action::PrevFolder, alt(named(Named::PageUp)), true),
    bind(Action::OpenUserSettings, ctrl(KeyName::Char(',')), false),
    bind(Action::SwitchToSpaceByNumber, ctrl(KeyName::Digits), false),
    bind(Action::PreviousVisitedRoomOrSpace, HISTORY_BACK, true),
    bind(Action::NextVisitedRoomOrSpace, HISTORY_FORWARD, true),
    bind(Action::NextLandmark, ctrl(named(Named::F6)), false),
    bind(
        Action::PreviousLandmark,
        ctrl_shift(named(Named::F6)),
        false,
    ),
    // Not in Element: the app lock. Ctrl+Shift+L is its link format, and Ctrl+Alt+L locks some
    // desktops (and is AltGr+L on Windows).
    bind(Action::LockApp, ctrl(KeyName::Char('l')), true),
    // Not in Element: the Room tabs mod, with the keys of the browsers.
    bind(Action::NextTab, NEXT_TAB, true),
    bind(Action::PrevTab, PREV_TAB, true),
    bind(Action::CloseTab, ctrl(KeyName::Char('w')), true),
    bind(Action::SwitchToTab, ctrl(KeyName::TabDigits), true),
    // Room
    bind(Action::SearchInRoom, ctrl(KeyName::Char('f')), true),
    bind(Action::UploadFile, ctrl_shift(KeyName::Char('u')), true),
    bind(
        Action::DismissReadMarker,
        plain(named(Named::Escape)),
        false,
    ),
    bind(
        Action::JumpToOldestUnread,
        shift(named(Named::PageUp)),
        false,
    ),
    bind(Action::ScrollUp, plain(named(Named::PageUp)), false),
    bind(Action::ScrollDown, plain(named(Named::PageDown)), false),
    bind(Action::JumpToFirstMessage, ctrl(named(Named::Home)), false),
    bind(Action::JumpToLatestMessage, ctrl(named(Named::End)), true),
    // Room list
    bind(
        Action::SelectRoomInRoomList,
        plain(named(Named::Enter)),
        false,
    ),
    bind(
        Action::CollapseRoomListSection,
        plain(named(Named::ArrowLeft)),
        false,
    ),
    bind(
        Action::ExpandRoomListSection,
        plain(named(Named::ArrowRight)),
        false,
    ),
    bind(Action::NextRoom, plain(named(Named::ArrowDown)), false),
    bind(Action::PrevRoom, plain(named(Named::ArrowUp)), false),
    // Composer
    bind(Action::SendMessage, plain(named(Named::Enter)), true),
    bind(Action::NewLine, shift(named(Named::Enter)), true),
    bind(Action::FormatBold, ctrl(KeyName::Char('b')), false),
    bind(Action::FormatItalics, ctrl(KeyName::Char('i')), false),
    bind(Action::FormatQuote, ctrl_shift(KeyName::Char('>')), false),
    bind(Action::FormatLink, ctrl_shift(KeyName::Char('l')), false),
    bind(Action::FormatCode, ctrl(KeyName::Char('e')), false),
    bind(Action::EditUndo, ctrl(KeyName::Char('z')), true),
    bind(Action::EditRedo, ctrl(KeyName::Char('y')), true),
    bind(Action::MoveCursorToStart, ctrl(named(Named::Home)), false),
    bind(Action::MoveCursorToEnd, ctrl(named(Named::End)), false),
    bind(
        Action::CancelReplyOrEdit,
        plain(named(Named::Escape)),
        false,
    ),
    bind(
        Action::EditNextMessage,
        plain(named(Named::ArrowDown)),
        false,
    ),
    bind(Action::EditPrevMessage, plain(named(Named::ArrowUp)), true),
    bind(
        Action::SelectNextSendHistory,
        ctrl_alt(named(Named::ArrowDown)),
        false,
    ),
    bind(
        Action::SelectPrevSendHistory,
        ctrl_alt(named(Named::ArrowUp)),
        false,
    ),
    // Calls
    bind(Action::ToggleMicInCall, ctrl(KeyName::Char('d')), false),
    bind(Action::ToggleWebcamInCall, ctrl(KeyName::Char('e')), false),
    // Accessibility
    bind(Action::Escape, plain(named(Named::Escape)), true),
    bind(Action::Enter, plain(named(Named::Enter)), false),
    bind(Action::Space, plain(named(Named::Space)), false),
    bind(Action::Backspace, plain(named(Named::Backspace)), false),
    bind(Action::Delete, plain(named(Named::Delete)), false),
    bind(Action::Home, plain(named(Named::Home)), false),
    bind(Action::End, plain(named(Named::End)), false),
    bind(Action::ArrowLeft, plain(named(Named::ArrowLeft)), false),
    bind(Action::ArrowUp, plain(named(Named::ArrowUp)), false),
    bind(Action::ArrowRight, plain(named(Named::ArrowRight)), false),
    bind(Action::ArrowDown, plain(named(Named::ArrowDown)), false),
    bind(Action::Comma, plain(KeyName::Char(',')), false),
    bind(Action::Save, ctrl(KeyName::Char('s')), false),
    // Autocomplete
    bind(
        Action::CancelAutocomplete,
        plain(named(Named::Escape)),
        true,
    ),
    bind(
        Action::NextSelectionInAutocomplete,
        plain(named(Named::ArrowDown)),
        true,
    ),
    bind(
        Action::PrevSelectionInAutocomplete,
        plain(named(Named::ArrowUp)),
        true,
    ),
];

/// The default bindings of every action, in the order of the settings tab.
pub fn defaults() -> &'static [Binding] {
    DEFAULTS
}

/// The action of a key press with `modifiers`, among the supported global shortcuts (see
/// [`Action::is_global`]). `None` for any other press, and for a press whose modifiers differ.
pub fn action_for(key: &Key, modifiers: Modifiers) -> Option<Action> {
    defaults()
        .iter()
        .find(|binding| {
            binding.supported && binding.action.is_global() && binding.keys.matches(key, modifiers)
        })
        .map(|binding| binding.action)
}

/// What must be on for the shortcut to work, for the settings tab. `None` when nothing must.
pub fn note(action: Action) -> Option<String> {
    match action {
        Action::NextTab | Action::PrevTab | Action::CloseTab | Action::SwitchToTab => {
            Some(t!("mod-room-tabs-key-note"))
        }
        _ => None,
    }
}

/// The name of an action, for the settings tab.
pub fn label(action: Action) -> String {
    match action {
        Action::ToggleUserMenu => t!("w11-keyboard-action-toggle-user-menu"),
        Action::ToggleRoomSidePanel => t!("w11-keyboard-action-toggle-room-side-panel"),
        Action::ToggleSpacePanel => t!("w11-keyboard-action-toggle-space-panel"),
        Action::ShowKeyboardSettings => t!("w11-keyboard-action-show-keyboard-settings"),
        Action::GoToHome => t!("w11-keyboard-action-go-to-home"),
        Action::FilterRooms => t!("w11-keyboard-action-filter-rooms"),
        Action::SelectNextUnreadRoom => t!("w11-keyboard-action-next-unread-room"),
        Action::SelectPrevUnreadRoom => t!("w11-keyboard-action-prev-unread-room"),
        Action::SelectNextRoom => t!("w11-keyboard-action-next-room"),
        Action::SelectPrevRoom => t!("w11-keyboard-action-prev-room"),
        Action::NextFolder => t!("mod-room-folders-next"),
        Action::PrevFolder => t!("mod-room-folders-previous"),
        Action::OpenUserSettings => t!("w11-keyboard-action-open-user-settings"),
        Action::SwitchToSpaceByNumber => t!("w11-keyboard-action-switch-to-space"),
        Action::PreviousVisitedRoomOrSpace => t!("w11-keyboard-action-previous-visited"),
        Action::NextVisitedRoomOrSpace => t!("w11-keyboard-action-next-visited"),
        Action::NextLandmark => t!("w11-keyboard-action-next-landmark"),
        Action::PreviousLandmark => t!("w11-keyboard-action-previous-landmark"),
        Action::LockApp => t!("w11-lock-shortcut"),
        Action::NextTab => t!("mod-room-tabs-next"),
        Action::PrevTab => t!("mod-room-tabs-previous"),
        Action::CloseTab => t!("mod-room-tabs-close"),
        Action::SwitchToTab => t!("mod-room-tabs-switch"),
        Action::SearchInRoom => t!("w11-keyboard-action-search-in-room"),
        Action::UploadFile => t!("w11-keyboard-action-upload-file"),
        Action::DismissReadMarker => t!("w11-keyboard-action-dismiss-read-marker"),
        Action::JumpToOldestUnread => t!("w11-keyboard-action-jump-oldest-unread"),
        Action::ScrollUp => t!("w11-keyboard-action-scroll-up"),
        Action::ScrollDown => t!("w11-keyboard-action-scroll-down"),
        Action::JumpToFirstMessage => t!("w11-keyboard-action-jump-first-message"),
        Action::JumpToLatestMessage => t!("w11-keyboard-action-jump-latest-message"),
        Action::SelectRoomInRoomList => t!("w11-keyboard-action-select-room"),
        Action::CollapseRoomListSection => t!("w11-keyboard-action-collapse-section"),
        Action::ExpandRoomListSection => t!("w11-keyboard-action-expand-section"),
        Action::NextRoom => t!("w11-keyboard-action-room-list-down"),
        Action::PrevRoom => t!("w11-keyboard-action-room-list-up"),
        Action::SendMessage => t!("w11-keyboard-action-send-message"),
        Action::NewLine => t!("w11-keyboard-action-new-line"),
        Action::FormatBold => t!("w11-keyboard-action-format-bold"),
        Action::FormatItalics => t!("w11-keyboard-action-format-italics"),
        Action::FormatQuote => t!("w11-keyboard-action-format-quote"),
        Action::FormatLink => t!("w11-keyboard-action-format-link"),
        Action::FormatCode => t!("w11-keyboard-action-format-code"),
        Action::EditUndo => t!("w11-keyboard-action-undo"),
        Action::EditRedo => t!("w11-keyboard-action-redo"),
        Action::MoveCursorToStart => t!("w11-keyboard-action-cursor-start"),
        Action::MoveCursorToEnd => t!("w11-keyboard-action-cursor-end"),
        Action::CancelReplyOrEdit => t!("w11-keyboard-action-cancel-reply-or-edit"),
        Action::EditNextMessage => t!("w11-keyboard-action-edit-next"),
        Action::EditPrevMessage => t!("w11-keyboard-action-edit-prev"),
        Action::SelectNextSendHistory => t!("w11-keyboard-action-history-next"),
        Action::SelectPrevSendHistory => t!("w11-keyboard-action-history-prev"),
        Action::ToggleMicInCall => t!("w11-keyboard-action-toggle-mic"),
        Action::ToggleWebcamInCall => t!("w11-keyboard-action-toggle-webcam"),
        Action::Escape => t!("w11-keyboard-close-escape"),
        Action::Enter => t!("w11-keyboard-action-enter"),
        Action::Space => t!("w11-keyboard-action-space"),
        Action::Backspace => t!("w11-keyboard-action-backspace"),
        Action::Delete => t!("w11-keyboard-action-delete"),
        Action::Home => t!("w11-keyboard-action-home"),
        Action::End => t!("w11-keyboard-action-end"),
        Action::ArrowLeft => t!("w11-keyboard-action-arrow-left"),
        Action::ArrowUp => t!("w11-keyboard-action-arrow-up"),
        Action::ArrowRight => t!("w11-keyboard-action-arrow-right"),
        Action::ArrowDown => t!("w11-keyboard-action-arrow-down"),
        Action::Comma => t!("w11-keyboard-action-comma"),
        Action::Save => t!("w11-keyboard-action-save"),
        Action::CancelAutocomplete => t!("w11-keyboard-action-cancel-autocomplete"),
        Action::NextSelectionInAutocomplete => t!("w11-keyboard-action-next-suggestion"),
        Action::PrevSelectionInAutocomplete => t!("w11-keyboard-action-previous-suggestion"),
    }
}

/// The name of a group of the settings tab.
pub fn category_label(category: Category) -> String {
    match category {
        Category::Navigation => t!("w11-keyboard-category-navigation"),
        Category::Room => t!("w11-keyboard-category-room"),
        Category::RoomList => t!("w11-keyboard-category-room-list"),
        Category::Composer => t!("w11-keyboard-category-composer"),
        Category::Calls => t!("w11-keyboard-category-calls"),
        Category::Accessibility => t!("w11-keyboard-category-accessibility"),
        Category::Autocomplete => t!("w11-keyboard-category-autocomplete"),
    }
}

/// A combo as the settings tab shows it: "Ctrl + K" on Linux and Windows, "⌘ K" on macOS. The
/// macOS symbols are picked from the OS name at run time, so the UI crate has no target cfg.
pub fn combo_text(combo: KeyCombo) -> String {
    let mac = std::env::consts::OS == "macos";
    let mut parts = Vec::new();
    if combo.ctrl_or_cmd {
        parts.push(if mac {
            "⌘".to_owned()
        } else {
            t!("w11-keyboard-key-ctrl")
        });
    }
    if combo.alt {
        parts.push(if mac {
            "⌥".to_owned()
        } else {
            t!("w11-keyboard-key-alt")
        });
    }
    if combo.shift {
        parts.push(if mac {
            "⇧".to_owned()
        } else {
            t!("w11-keyboard-key-shift")
        });
    }
    parts.push(key_text(combo.key));
    parts.join(if mac { " " } else { " + " })
}

/// The text of one key of a combo.
fn key_text(key: KeyName) -> String {
    match key {
        KeyName::Char(c) => c.to_ascii_uppercase().to_string(),
        KeyName::Digits => t!("w11-keyboard-key-digits"),
        KeyName::TabDigits => t!("mod-room-tabs-key-digits"),
        KeyName::Named(named) => match named {
            Named::ArrowUp => "↑".to_owned(),
            Named::ArrowDown => "↓".to_owned(),
            Named::ArrowLeft => "←".to_owned(),
            Named::ArrowRight => "→".to_owned(),
            Named::Escape => t!("w11-keyboard-key-escape"),
            Named::Enter => t!("w11-keyboard-key-enter"),
            Named::Space => t!("w11-keyboard-key-space"),
            Named::Backspace => t!("w11-keyboard-key-backspace"),
            Named::Delete => t!("w11-keyboard-key-delete"),
            Named::Home => t!("w11-keyboard-key-home"),
            Named::End => t!("w11-keyboard-key-end"),
            Named::PageUp => t!("w11-keyboard-key-page-up"),
            Named::PageDown => t!("w11-keyboard-key-page-down"),
            other => format!("{other:?}"),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The iced key of a key name, as the window reports a press of it.
    fn key_of(name: KeyName) -> Key {
        match name {
            KeyName::Char(c) => Key::Character(c.to_string().into()),
            KeyName::Digits => Key::Character("0".into()),
            KeyName::TabDigits => Key::Character("1".into()),
            KeyName::Named(named) => Key::Named(named),
        }
    }

    /// The modifiers of a combo, with Ctrl (Cmd on macOS) as `Modifiers::COMMAND`.
    fn modifiers_of(combo: KeyCombo) -> Modifiers {
        let mut modifiers = Modifiers::empty();
        if combo.ctrl_or_cmd {
            modifiers |= Modifiers::COMMAND;
        }
        if combo.alt {
            modifiers |= Modifiers::ALT;
        }
        if combo.shift {
            modifiers |= Modifiers::SHIFT;
        }
        modifiers
    }

    /// The supported bindings that the app handles from anywhere.
    fn global_supported() -> impl Iterator<Item = &'static Binding> {
        defaults()
            .iter()
            .filter(|binding| binding.supported && binding.action.is_global())
    }

    #[test]
    fn action_for_maps_each_supported_global_binding() {
        for binding in global_supported() {
            let key = key_of(binding.keys.key);
            assert_eq!(
                action_for(&key, modifiers_of(binding.keys)),
                Some(binding.action),
                "{:?}",
                binding.action
            );
        }
        assert!(global_supported().count() >= 10);
    }

    #[test]
    fn action_for_rejects_a_modifier_mismatch() {
        for binding in global_supported() {
            let key = key_of(binding.keys.key);
            let modifiers = modifiers_of(binding.keys);
            for flag in [Modifiers::COMMAND, Modifiers::ALT, Modifiers::SHIFT] {
                let flipped = modifiers ^ flag;
                assert_ne!(
                    action_for(&key, flipped),
                    Some(binding.action),
                    "{:?} with {flipped:?}",
                    binding.action
                );
            }
        }
        // The same key without any modifier is not a shortcut, nor is the wrong key.
        assert_eq!(
            action_for(&Key::Character("k".into()), Modifiers::empty()),
            None
        );
        assert_eq!(
            action_for(&Key::Character("x".into()), Modifiers::COMMAND),
            None
        );
    }

    #[test]
    fn action_for_ignores_unsupported_and_contextual_bindings() {
        // Enter sends in the composer: it is a supported binding, but not a global one.
        assert_eq!(
            action_for(&Key::Named(Named::Enter), Modifiers::empty()),
            None
        );
        // Alt+Shift+Down is the unread shortcut, Alt+Down the room list one.
        assert_eq!(
            action_for(
                &Key::Named(Named::ArrowDown),
                Modifiers::ALT | Modifiers::SHIFT
            ),
            Some(Action::SelectNextUnreadRoom)
        );
        assert_eq!(
            action_for(&Key::Named(Named::ArrowDown), Modifiers::ALT),
            Some(Action::SelectNextRoom)
        );
        // Ctrl+B is an unsupported composer format: it maps to nothing.
        assert_eq!(
            action_for(&Key::Character("b".into()), Modifiers::COMMAND),
            None
        );
    }

    #[test]
    fn combo_text_names_the_modifiers_and_the_key() {
        let mac = std::env::consts::OS == "macos";
        let ctrl_k = KeyCombo {
            key: KeyName::Char('k'),
            ctrl_or_cmd: true,
            alt: false,
            shift: false,
        };
        assert_eq!(combo_text(ctrl_k), if mac { "⌘ K" } else { "Ctrl + K" });
        let alt_down = alt(named(Named::ArrowDown));
        assert_eq!(combo_text(alt_down), if mac { "⌥ ↓" } else { "Alt + ↓" });
        assert_eq!(combo_text(plain(named(Named::Escape))), "Esc");
    }

    #[test]
    fn a_digit_key_names_a_tab_on_any_layout() {
        let unknown = Physical::Unidentified(iced::keyboard::key::NativeCode::Unidentified);
        let digit = |typed: &str, physical, modifiers| {
            tab_digit(&Key::Character(typed.into()), physical, modifiers)
        };
        let ctrl = Modifiers::COMMAND;
        assert_eq!(digit("3", Physical::Code(Code::Digit3), ctrl), Some(3));
        // French: the key types "&" without Shift.
        assert_eq!(digit("&", Physical::Code(Code::Digit1), ctrl), Some(1));
        // The number pad.
        assert_eq!(digit("9", unknown, ctrl), Some(9));
        assert_eq!(digit("0", Physical::Code(Code::Digit0), ctrl), None);
        assert_eq!(digit("&", unknown, ctrl), None);
        for other in [
            Modifiers::empty(),
            ctrl | Modifiers::SHIFT,
            ctrl | Modifiers::ALT,
        ] {
            assert_eq!(digit("1", Physical::Code(Code::Digit1), other), None);
        }
    }

    #[test]
    fn every_binding_has_a_distinct_action() {
        let mut seen = Vec::new();
        for binding in defaults() {
            assert!(!seen.contains(&binding.action), "{:?}", binding.action);
            seen.push(binding.action);
        }
    }
}
