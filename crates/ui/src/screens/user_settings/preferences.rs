//! User settings tabs "Preferences" and "Sidebar" (F8a): boolean account settings, stored at
//! [`SettingLevel::Account`] under element-web's keys, so they sync with Element. Both tabs share
//! one state, read each time either tab is selected.
//!
//! A change is optimistic: the switch shows the new value at once and the write is kept in
//! `pending` until the core answers it. A refused write shows the stored value again and the error
//! line. One write per key is in flight: the switch of that key is disabled meanwhile.

use std::collections::BTreeMap;

use iced::Element;
use iced::widget::column;
use lattice_core::api::settings::{
    ALL_ROOMS_IN_HOME, ALWAYS_SHOW_TIMESTAMPS, AUTO_REPLACE_EMOJI, AUTOPLAY_GIFS, AUTOPLAY_VIDEO,
    BIG_EMOJI, BoolSetting, CTRL_ENTER_TO_SEND, CTRL_F_FOR_SEARCH, EXPAND_CODE_BY_DEFAULT,
    INSERT_TRAILING_COLON, PROMPT_BEFORE_INVITE_UNKNOWN, SCROLL_TO_BOTTOM_ON_SEND,
    SEND_READ_RECEIPTS, SEND_TYPING_NOTIFICATIONS, SHOW_AVATAR_CHANGES, SHOW_CHAT_EFFECTS,
    SHOW_CODE_LINE_NUMBERS, SHOW_DISPLAYNAME_CHANGES, SHOW_JOIN_LEAVES, SHOW_NSFW_PUBLIC_ROOMS,
    SHOW_PILL_AVATAR, SHOW_READ_RECEIPTS, SHOW_REDACTIONS, SHOW_STICKERS_BUTTON,
    SHOW_TYPING_NOTIFICATIONS, SUGGEST_EMOJI, SURROUND_WITH, SYNTAX_HIGHLIGHT_DETECTION,
    TWELVE_HOUR_TIMESTAMPS, USE_MARKDOWN, USE_ONLY_CURRENT_PROFILES,
};
use lattice_core::api::settings::{SettingLevel, SettingsCmd, SettingsEvt};
use lattice_core::api::{Command, Event, RequestId};
use serde_json::{Value, json};

use super::{heading, line};
use crate::i18n::tr;
use crate::t;
use crate::theme::{self, Tokens};
use crate::widgets::{button, toggle};

/// A section of the Preferences tab: the heading (an ftl key), an optional explanation under it
/// (an ftl key), and the switches with their label (an ftl key).
type Section = (
    &'static str,
    Option<&'static str>,
    &'static [(BoolSetting, &'static str)],
);

/// The switches of the Preferences tab, in Element's order.
const SECTIONS: &[Section] = &[
    (
        "w11-preferences-section-spaces",
        None,
        &[(ALL_ROOMS_IN_HOME, "w11-preferences-all-rooms-in-home")],
    ),
    (
        "w11-preferences-section-keyboard",
        None,
        &[(CTRL_F_FOR_SEARCH, "w11-preferences-ctrl-f")],
    ),
    (
        "w11-preferences-section-time",
        None,
        &[
            (TWELVE_HOUR_TIMESTAMPS, "w11-preferences-twelve-hour"),
            (ALWAYS_SHOW_TIMESTAMPS, "w11-preferences-always-timestamps"),
        ],
    ),
    (
        "w11-preferences-section-presence",
        Some("w11-preferences-presence-explain"),
        &[
            (SEND_READ_RECEIPTS, "w11-preferences-read-receipts"),
            (SEND_TYPING_NOTIFICATIONS, "w11-preferences-typing"),
        ],
    ),
    (
        "w11-preferences-section-composer",
        None,
        &[
            (AUTO_REPLACE_EMOJI, "w11-preferences-auto-emoji"),
            (USE_MARKDOWN, "w11-preferences-markdown"),
            (SUGGEST_EMOJI, "w11-preferences-suggest-emoji"),
            (CTRL_ENTER_TO_SEND, "w11-preferences-ctrl-enter"),
            (SURROUND_WITH, "w11-preferences-surround"),
            (SHOW_STICKERS_BUTTON, "w11-preferences-stickers"),
            (INSERT_TRAILING_COLON, "w11-preferences-trailing-colon"),
        ],
    ),
    (
        "w11-preferences-section-code",
        None,
        &[
            (SYNTAX_HIGHLIGHT_DETECTION, "w11-preferences-syntax-detect"),
            (EXPAND_CODE_BY_DEFAULT, "w11-preferences-expand-code"),
            (SHOW_CODE_LINE_NUMBERS, "w11-preferences-line-numbers"),
        ],
    ),
    (
        "w11-preferences-section-media",
        None,
        &[
            (AUTOPLAY_GIFS, "w11-preferences-autoplay-gifs"),
            (AUTOPLAY_VIDEO, "w11-preferences-autoplay-video"),
        ],
    ),
    (
        "w11-preferences-section-timeline",
        None,
        &[
            (SHOW_TYPING_NOTIFICATIONS, "w11-preferences-show-typing"),
            (SHOW_REDACTIONS, "w11-preferences-show-redactions"),
            (SHOW_READ_RECEIPTS, "w11-preferences-show-read-receipts"),
            (SHOW_JOIN_LEAVES, "w11-preferences-show-join-leaves"),
            (SHOW_DISPLAYNAME_CHANGES, "w11-preferences-show-displayname"),
            (SHOW_CHAT_EFFECTS, "w11-preferences-show-chat-effects"),
            (SHOW_AVATAR_CHANGES, "w11-preferences-show-avatar-changes"),
            (SHOW_PILL_AVATAR, "w11-preferences-show-pill-avatar"),
            (BIG_EMOJI, "w11-preferences-big-emoji"),
            (SCROLL_TO_BOTTOM_ON_SEND, "w11-preferences-scroll-on-send"),
            (
                USE_ONLY_CURRENT_PROFILES,
                "w11-preferences-current-profiles",
            ),
        ],
    ),
    (
        "w11-preferences-section-directory",
        None,
        &[(SHOW_NSFW_PUBLIC_ROOMS, "w11-preferences-nsfw")],
    ),
    (
        "w11-preferences-section-general",
        None,
        &[(
            PROMPT_BEFORE_INVITE_UNKNOWN,
            "w11-preferences-prompt-invite",
        )],
    ),
];

/// Tab state, shared by the Preferences and the Sidebar tabs.
#[derive(Debug, Default)]
pub struct State {
    /// Where the read of the settings stands.
    status: Status,
    /// The Account settings as the core stores them, from its answers and changes only, by key.
    values: BTreeMap<String, Value>,
    /// The writes sent and not answered yet.
    pending: Vec<Pending>,
    /// Whether the core refused a write: shows the error line.
    save_failed: bool,
}

/// The state of the read of the settings.
#[derive(Debug, Default)]
enum Status {
    /// Not read yet.
    #[default]
    Idle,
    /// Waiting for the answer to `RequestId`.
    Loading(RequestId),
    /// The settings were read.
    Loaded,
    /// The read was refused.
    Failed,
}

/// A write sent and not answered yet.
#[derive(Debug, Clone)]
struct Pending {
    request: RequestId,
    key: &'static str,
    value: bool,
}

/// Tab messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// Reads the settings again (after a failed read).
    Retry,
    /// Turns a switch on or off.
    Toggle(BoolSetting, bool),
}

impl State {
    /// A tab with nothing read yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Queues the read of the Account settings.
    pub fn load(&mut self, outbox: &mut Vec<Command>) {
        let request = RequestId::next();
        self.status = Status::Loading(request);
        self.save_failed = false;
        outbox.push(Command::Settings(SettingsCmd::GetAll {
            request,
            level: SettingLevel::Account,
        }));
    }

    /// The shown value of a switch: the value of a write in flight, else the stored value.
    pub fn value(&self, setting: BoolSetting) -> bool {
        match self.pending.iter().find(|write| write.key == setting.key) {
            Some(write) => write.value,
            None => setting.read(self.values.get(setting.key)),
        }
    }

    /// Applies a core event: the answer to the read, the changes of the Account settings, and the
    /// outcome of the writes. Other levels and answers to other requests are ignored.
    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::Settings(SettingsEvt::All {
                request,
                level: SettingLevel::Account,
                values,
            }) if self.is_loading(*request) => {
                self.values = values.clone();
                self.status = Status::Loaded;
            }
            Event::Settings(SettingsEvt::Changed {
                key,
                level: SettingLevel::Account,
                value,
            }) => match value {
                Some(value) => {
                    self.values.insert(key.clone(), value.clone());
                }
                None => {
                    self.values.remove(key);
                }
            },
            Event::Settings(SettingsEvt::Done { request }) => {
                self.pending.retain(|write| write.request != *request);
            }
            Event::Error {
                request: Some(request),
                ..
            } => self.on_error(*request),
            _ => {}
        }
    }

    /// An error of a read fails the tab; an error of a write restores the stored value.
    fn on_error(&mut self, request: RequestId) {
        if self.is_loading(request) {
            self.status = Status::Failed;
            return;
        }
        if let Some(index) = self
            .pending
            .iter()
            .position(|write| write.request == request)
        {
            self.pending.remove(index);
            self.save_failed = true;
        }
    }

    /// Whether `request` is the pending read.
    fn is_loading(&self, request: RequestId) -> bool {
        matches!(self.status, Status::Loading(pending) if pending == request)
    }

    /// Whether a write of `key` is in flight.
    fn busy(&self, key: &str) -> bool {
        self.pending.iter().any(|write| write.key == key)
    }

    /// Handles a message, queuing commands in `outbox`.
    pub fn update(&mut self, message: Message, outbox: &mut Vec<Command>) {
        match message {
            Message::Retry => self.load(outbox),
            Message::Toggle(setting, on) => self.toggle(setting, on, outbox),
        }
    }

    /// Shows a switch at once and queues its write. A switch with a write in flight, or one that
    /// changes nothing, queues nothing.
    fn toggle(&mut self, setting: BoolSetting, on: bool, outbox: &mut Vec<Command>) {
        if !matches!(self.status, Status::Loaded)
            || self.busy(setting.key)
            || self.value(setting) == on
        {
            return;
        }
        self.save_failed = false;
        let request = RequestId::next();
        self.pending.push(Pending {
            request,
            key: setting.key,
            value: on,
        });
        outbox.push(Command::Settings(SettingsCmd::Set {
            request,
            key: setting.key.to_owned(),
            level: SettingLevel::Account,
            value: json!(on),
        }));
    }

    /// Renders the Preferences tab.
    pub fn view_preferences(&self) -> Element<'_, Message> {
        self.view(preferences_items)
    }

    /// Renders the Sidebar tab.
    pub fn view_sidebar(&self) -> Element<'_, Message> {
        self.view(sidebar_items)
    }

    /// Renders a tab: the read's state, or the items of the tab with the error line.
    fn view<'a>(
        &'a self,
        items: fn(&'a State, &Tokens) -> Vec<Element<'a, Message>>,
    ) -> Element<'a, Message> {
        let tokens = theme::active();
        match &self.status {
            Status::Idle | Status::Loading(_) => line(
                &tokens,
                tokens.colors.text_secondary,
                t!("w11-preferences-loading"),
            ),
            Status::Failed => {
                let content: Vec<Element<'_, Message>> = vec![
                    line(
                        &tokens,
                        tokens.colors.text_critical_primary,
                        t!("w11-preferences-load-failed"),
                    ),
                    button::secondary(&t!("w11-preferences-retry"), Some(Message::Retry)).into(),
                ];
                column(content).spacing(tokens.space.x2).into()
            }
            Status::Loaded => {
                let mut content = items(self, &tokens);
                if self.save_failed {
                    content.push(line(
                        &tokens,
                        tokens.colors.text_critical_primary,
                        t!("w11-preferences-error"),
                    ));
                }
                column(content).spacing(tokens.space.x4).into()
            }
        }
    }

    /// A switch of `setting`, labelled by the ftl key `label`. Disabled while its write is in
    /// flight.
    fn switch<'a>(&self, setting: BoolSetting, label: &str) -> Element<'a, Message> {
        let on_toggle =
            (!self.busy(setting.key)).then_some(move |on: bool| Message::Toggle(setting, on));
        toggle::toggle(tr(label), self.value(setting), on_toggle)
    }
}

/// The items of the Preferences tab: one block per section of [`SECTIONS`].
fn preferences_items<'a>(state: &'a State, tokens: &Tokens) -> Vec<Element<'a, Message>> {
    SECTIONS
        .iter()
        .map(|(title, explanation, switches)| {
            let mut block: Vec<Element<'a, Message>> = vec![heading(tokens, tr(title))];
            if let Some(explanation) = explanation {
                block.push(line(tokens, tokens.colors.text_secondary, tr(explanation)));
            }
            block.extend(
                switches
                    .iter()
                    .map(|(setting, label)| state.switch(*setting, label)),
            );
            column(block).spacing(tokens.space.x2).into()
        })
        .collect()
}

/// The items of the Sidebar tab: the spaces to show, and the switch of Home.
fn sidebar_items<'a>(state: &'a State, tokens: &Tokens) -> Vec<Element<'a, Message>> {
    vec![
        heading(tokens, t!("w11-sidebar-title")),
        line(
            tokens,
            tokens.colors.text_secondary,
            t!("w11-sidebar-explain"),
        ),
        heading(tokens, t!("w11-sidebar-home-title")),
        line(
            tokens,
            tokens.colors.text_secondary,
            t!("w11-sidebar-home-explain"),
        ),
        state.switch(ALL_ROOMS_IN_HOME, "w11-sidebar-all-rooms"),
        line(
            tokens,
            tokens.colors.text_secondary,
            t!("w11-sidebar-all-rooms-explain"),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use lattice_core::api::{Area, ErrorKind};

    use super::*;

    /// The single write in `outbox`: its request, key, level and value.
    fn only_set(outbox: &[Command]) -> (RequestId, String, SettingLevel, Value) {
        let sets: Vec<_> = outbox
            .iter()
            .filter_map(|command| match command {
                Command::Settings(SettingsCmd::Set {
                    request,
                    key,
                    level,
                    value,
                }) => Some((*request, key.clone(), level.clone(), value.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(sets.len(), 1, "{outbox:?}");
        sets.into_iter().next().expect("one write")
    }

    /// The request of the read queued in `outbox`, which must be the only command.
    fn only_get_all(outbox: &[Command]) -> RequestId {
        match outbox {
            [
                Command::Settings(SettingsCmd::GetAll {
                    request,
                    level: SettingLevel::Account,
                }),
            ] => *request,
            other => panic!("expected one GetAll of the account, got {other:?}"),
        }
    }

    /// A state with the read answered by `values`.
    fn loaded(values: &[(&str, Value)]) -> State {
        let mut state = State::new();
        let mut outbox = Vec::new();
        state.load(&mut outbox);
        let request = only_get_all(&outbox);
        state.on_event(&Event::Settings(SettingsEvt::All {
            request,
            level: SettingLevel::Account,
            values: values
                .iter()
                .map(|(key, value)| ((*key).to_owned(), value.clone()))
                .collect(),
        }));
        state
    }

    #[test]
    fn load_sends_get_all_account() {
        let mut state = State::new();
        let mut outbox = Vec::new();

        state.load(&mut outbox);

        only_get_all(&outbox);
        assert!(matches!(state.status, Status::Loading(_)));
    }

    #[test]
    fn values_default_when_absent() {
        let state = loaded(&[(SEND_READ_RECEIPTS.key, json!(false))]);

        assert!(!state.value(SEND_READ_RECEIPTS), "stored value");
        assert!(state.value(SEND_TYPING_NOTIFICATIONS), "absent: default on");
        assert!(!state.value(ALL_ROOMS_IN_HOME), "absent: default off");
    }

    #[test]
    fn toggle_sends_set_and_is_optimistic() {
        let mut state = loaded(&[]);
        let mut outbox = Vec::new();

        state.update(Message::Toggle(ALL_ROOMS_IN_HOME, true), &mut outbox);

        assert!(state.value(ALL_ROOMS_IN_HOME));
        let (_, key, level, value) = only_set(&outbox);
        assert_eq!(key, ALL_ROOMS_IN_HOME.key);
        assert_eq!(level, SettingLevel::Account);
        assert_eq!(value, json!(true));
    }

    #[test]
    fn refused_set_restores_value() {
        let mut state = loaded(&[(ALL_ROOMS_IN_HOME.key, json!(false))]);
        let mut outbox = Vec::new();
        state.update(Message::Toggle(ALL_ROOMS_IN_HOME, true), &mut outbox);
        let (request, _, _, _) = only_set(&outbox);

        state.on_event(&Event::Error {
            area: Area::Settings,
            request: Some(request),
            kind: ErrorKind::Forbidden,
        });

        assert!(!state.value(ALL_ROOMS_IN_HOME));
        assert!(state.save_failed);
        assert!(state.pending.is_empty());
    }

    #[test]
    fn changed_event_updates_value() {
        let mut state = loaded(&[]);

        state.on_event(&Event::Settings(SettingsEvt::Changed {
            key: CTRL_F_FOR_SEARCH.key.to_owned(),
            level: SettingLevel::Account,
            value: Some(json!(true)),
        }));
        assert!(state.value(CTRL_F_FOR_SEARCH));

        state.on_event(&Event::Settings(SettingsEvt::Changed {
            key: CTRL_F_FOR_SEARCH.key.to_owned(),
            level: SettingLevel::Account,
            value: None,
        }));
        assert!(!state.value(CTRL_F_FOR_SEARCH), "removed: the default");

        // A change of another level is not this tab's setting.
        state.on_event(&Event::Settings(SettingsEvt::Changed {
            key: CTRL_F_FOR_SEARCH.key.to_owned(),
            level: SettingLevel::Device,
            value: Some(json!(true)),
        }));
        assert!(!state.value(CTRL_F_FOR_SEARCH));
    }

    #[test]
    fn busy_key_ignores_second_toggle() {
        let mut state = loaded(&[]);
        let mut outbox = Vec::new();

        state.update(Message::Toggle(AUTOPLAY_GIFS, true), &mut outbox);
        state.update(Message::Toggle(AUTOPLAY_GIFS, false), &mut outbox);

        let (_, _, _, value) = only_set(&outbox);
        assert_eq!(value, json!(true), "only the first write is sent");
        assert!(state.value(AUTOPLAY_GIFS), "the first choice stays shown");
    }

    #[test]
    fn foreign_answers_ignored() {
        let mut state = State::new();
        let mut outbox = Vec::new();
        state.load(&mut outbox);
        let request = only_get_all(&outbox);

        // An answer to another request, and an error of another request, change nothing.
        let stranger = RequestId::next();
        state.on_event(&Event::Settings(SettingsEvt::All {
            request: stranger,
            level: SettingLevel::Account,
            values: BTreeMap::from([(ALL_ROOMS_IN_HOME.key.to_owned(), json!(true))]),
        }));
        state.on_event(&Event::Error {
            area: Area::Settings,
            request: Some(stranger),
            kind: ErrorKind::Network,
        });
        assert!(matches!(state.status, Status::Loading(_)));
        assert!(!state.value(ALL_ROOMS_IN_HOME));

        // A Done for a write not sent here changes nothing either.
        state.on_event(&Event::Settings(SettingsEvt::Done { request: stranger }));
        assert!(state.pending.is_empty());

        // The read of this tab is still answered by its own request.
        state.on_event(&Event::Settings(SettingsEvt::All {
            request,
            level: SettingLevel::Account,
            values: BTreeMap::new(),
        }));
        assert!(matches!(state.status, Status::Loaded));
    }

    #[test]
    fn failed_load_retries() {
        let mut state = State::new();
        let mut outbox = Vec::new();
        state.load(&mut outbox);
        let request = only_get_all(&outbox);

        state.on_event(&Event::Error {
            area: Area::Settings,
            request: Some(request),
            kind: ErrorKind::Network,
        });
        assert!(matches!(state.status, Status::Failed));

        state.update(Message::Retry, &mut outbox);
        let retry = only_get_all(&outbox[1..]);
        assert_ne!(retry, request);
        assert!(matches!(state.status, Status::Loading(_)));
    }

    #[test]
    fn every_ftl_key_resolves() {
        let mut keys: Vec<&str> = Vec::new();
        for (title, explanation, switches) in SECTIONS {
            keys.push(title);
            keys.extend(explanation.iter());
            keys.extend(switches.iter().map(|(_, label)| *label));
        }
        keys.extend([
            "w11-sidebar-title",
            "w11-sidebar-explain",
            "w11-sidebar-home-title",
            "w11-sidebar-home-explain",
            "w11-sidebar-all-rooms",
            "w11-sidebar-all-rooms-explain",
        ]);

        for key in keys {
            assert_ne!(tr(key), key, "{key} has no text");
        }
    }

    #[test]
    fn toggle_ignored_while_loading_or_failed() {
        let mut state = State::new();
        let mut outbox = Vec::new();
        state.load(&mut outbox);
        state.update(Message::Toggle(AUTOPLAY_GIFS, false), &mut outbox);
        assert_eq!(outbox.len(), 1, "only the read: {outbox:?}");

        let request = only_get_all(&outbox);
        state.on_event(&Event::Error {
            area: Area::Settings,
            request: Some(request),
            kind: ErrorKind::Network,
        });
        assert!(matches!(state.status, Status::Failed));

        state.update(Message::Toggle(AUTOPLAY_GIFS, false), &mut outbox);
        assert_eq!(outbox.len(), 1, "no write when failed: {outbox:?}");
        assert!(state.pending.is_empty());
    }

    #[test]
    fn toggle_to_shown_value_sends_nothing() {
        let mut state = loaded(&[(ALL_ROOMS_IN_HOME.key, json!(true))]);
        let mut outbox = Vec::new();

        state.update(Message::Toggle(ALL_ROOMS_IN_HOME, true), &mut outbox);
        state.update(
            Message::Toggle(SEND_TYPING_NOTIFICATIONS, true),
            &mut outbox,
        );

        assert!(outbox.is_empty(), "{outbox:?}");
        assert!(state.pending.is_empty());
    }

    #[test]
    fn changed_during_pending_write_keeps_pending_value() {
        let mut state = loaded(&[(ALL_ROOMS_IN_HOME.key, json!(false))]);
        let mut outbox = Vec::new();
        state.update(Message::Toggle(ALL_ROOMS_IN_HOME, true), &mut outbox);
        let (request, _, _, _) = only_set(&outbox);

        state.on_event(&Event::Settings(SettingsEvt::Changed {
            key: ALL_ROOMS_IN_HOME.key.to_owned(),
            level: SettingLevel::Account,
            value: Some(json!(false)),
        }));
        assert!(
            state.value(ALL_ROOMS_IN_HOME),
            "the pending value stays shown"
        );

        state.on_event(&Event::Settings(SettingsEvt::Done { request }));
        assert!(!state.value(ALL_ROOMS_IN_HOME), "then the stored value");
    }

    #[test]
    fn sidebar_toggle_writes_all_rooms_in_home() {
        let mut state = loaded(&[]);
        let mut outbox = Vec::new();

        state.update(Message::Toggle(ALL_ROOMS_IN_HOME, true), &mut outbox);

        let (_, key, level, value) = only_set(&outbox);
        assert_eq!(key, ALL_ROOMS_IN_HOME.key);
        assert_eq!(level, SettingLevel::Account);
        assert_eq!(value, json!(true));
    }
}
