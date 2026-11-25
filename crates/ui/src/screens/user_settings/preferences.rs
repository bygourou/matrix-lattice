//! User settings tabs "Preferences" and "Sidebar" (F8a): boolean settings under element-web's keys.
//! Most are account settings ([`SettingLevel::Account`]), synced with Element; the link previews
//! are device settings ([`SettingLevel::Device`]). Both tabs share one state, read each time either
//! tab is selected.
//!
//! A change is optimistic: the switch shows the new value at once and the write is kept in
//! `pending` until the core answers it. A refused write shows the stored value again and the error
//! line. One write per key is in flight: the switch of that key is disabled meanwhile.
//!
//! The first row of the Preferences tab is the UI language: a dropdown that switches the app at
//! once and saves the choice as a device setting ([`LANGUAGE`]).

use std::collections::BTreeMap;
use std::fmt;

use iced::widget::{column, container};
use iced::{Element, Length, Padding};
#[cfg(feature = "video")]
use lattice_core::api::settings::AUTOPLAY_VIDEO;
use lattice_core::api::settings::{
    ALL_ROOMS_IN_HOME, ALWAYS_SHOW_TIMESTAMPS, AUTO_REPLACE_EMOJI, AUTOPLAY_GIFS, BIG_EMOJI,
    BoolSetting, CTRL_ENTER_TO_SEND, CTRL_F_FOR_SEARCH, EXPAND_CODE_BY_DEFAULT,
    INSERT_TRAILING_COLON, LANGUAGE, PROMPT_BEFORE_INVITE_UNKNOWN, SCROLL_TO_BOTTOM_ON_SEND,
    SEND_READ_RECEIPTS, SEND_TYPING_NOTIFICATIONS, SHOW_AVATAR_CHANGES, SHOW_CHAT_EFFECTS,
    SHOW_CODE_LINE_NUMBERS, SHOW_DISPLAYNAME_CHANGES, SHOW_JOIN_LEAVES, SHOW_NSFW_PUBLIC_ROOMS,
    SHOW_PILL_AVATAR, SHOW_READ_RECEIPTS, SHOW_REDACTIONS, SHOW_TYPING_NOTIFICATIONS,
    SUGGEST_EMOJI, SURROUND_WITH, SYNTAX_HIGHLIGHT_DETECTION, TWELVE_HOUR_TIMESTAMPS, URL_PREVIEWS,
    URL_PREVIEWS_E2EE, USE_MARKDOWN,
};
use lattice_core::api::settings::{SettingLevel, SettingsCmd, SettingsEvt};
use lattice_core::api::{Command, Event, RequestId};
use serde_json::{Value, json};

use super::{heading, line, loading};
use crate::i18n::{self, tr};
use crate::t;
use crate::theme::{self, Tokens};
use crate::widgets::error_text::error_text;
use crate::widgets::{button, dropdown, toggle};

/// A section of the Preferences tab: the heading (an ftl key), an optional explanation under it
/// (an ftl key), and the switches with their label (an ftl key).
type Section = (
    &'static str,
    Option<&'static str>,
    &'static [(BoolSetting, &'static str)],
);

/// The switches of the media section. Inline video (AUTOPLAY_VIDEO) needs the in-app player, so
/// its switch is shown only in builds with the `video` feature.
#[cfg(feature = "video")]
const MEDIA_SWITCHES: &[(BoolSetting, &str)] = &[
    (AUTOPLAY_GIFS, "w11-preferences-autoplay-gifs"),
    (AUTOPLAY_VIDEO, "w11-preferences-autoplay-video"),
];

/// The switches of the media section, without the inline video switch (no `video` feature).
#[cfg(not(feature = "video"))]
const MEDIA_SWITCHES: &[(BoolSetting, &str)] = &[(AUTOPLAY_GIFS, "w11-preferences-autoplay-gifs")];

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
        "w11-preferences-section-link-previews",
        Some("w11-preferences-link-previews-explain"),
        &[
            (URL_PREVIEWS, "w11-preferences-url-previews"),
            (URL_PREVIEWS_E2EE, "w11-preferences-url-previews-e2ee"),
        ],
    ),
    ("w11-preferences-section-media", None, MEDIA_SWITCHES),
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
            // USE_ONLY_CURRENT_PROFILES is not offered: the SDK timeline always shows the
            // current profile and keeps no per-event one, so the switch could not change anything.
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

/// The switches stored at [`SettingLevel::Device`]; the others are account settings.
const DEVICE_SWITCHES: [BoolSetting; 2] = [URL_PREVIEWS, URL_PREVIEWS_E2EE];

/// The level a switch is stored at.
fn level_of(setting: BoolSetting) -> SettingLevel {
    if DEVICE_SWITCHES.contains(&setting) {
        SettingLevel::Device
    } else {
        SettingLevel::Account
    }
}

/// The switch a switch depends on (element-web's `requires`): it is hidden while that one is off.
fn requires(setting: BoolSetting) -> Option<BoolSetting> {
    (setting == URL_PREVIEWS_E2EE).then_some(URL_PREVIEWS)
}

/// Tab state, shared by the Preferences and the Sidebar tabs.
#[derive(Debug, Default)]
pub struct State {
    /// Where the read of the settings stands.
    status: Status,
    /// The Account settings as the core stores them, from its answers and changes only, by key.
    values: BTreeMap<String, Value>,
    /// The Device settings as the core stores them, from its answers and changes only, by key.
    device_values: BTreeMap<String, Value>,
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
    /// Waiting for the answers to these reads: the Account and the Device settings.
    Loading(Vec<RequestId>),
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
    value: Value,
}

/// Tab messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// Reads the settings again (after a failed read).
    Retry,
    /// Turns a switch on or off.
    Toggle(BoolSetting, bool),
    /// Chooses the UI language, by its tag.
    SetLanguage(String),
}

/// A language of the Language dropdown: its tag, and its endonym as the label.
#[derive(Debug, Clone, PartialEq, Eq)]
struct LanguageChoice {
    tag: &'static str,
    name: &'static str,
}

impl fmt::Display for LanguageChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name)
    }
}

/// The languages the dropdown offers, in the order of [`i18n::languages`].
fn language_options() -> Vec<LanguageChoice> {
    i18n::languages()
        .iter()
        .map(|language| LanguageChoice {
            tag: language.tag,
            name: language.name,
        })
        .collect()
}

/// The option of the current UI language: the one the dropdown shows.
fn current_choice(options: &[LanguageChoice]) -> Option<LanguageChoice> {
    options
        .iter()
        .find(|choice| choice.tag == i18n::current_language())
        .cloned()
}

impl State {
    /// A tab with nothing read yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Queues the reads of the Account and the Device settings.
    pub fn load(&mut self, outbox: &mut Vec<Command>) {
        let account = RequestId::next();
        let device = RequestId::next();
        self.status = Status::Loading(vec![account, device]);
        self.save_failed = false;
        outbox.push(Command::Settings(SettingsCmd::GetAll {
            request: account,
            level: SettingLevel::Account,
        }));
        outbox.push(Command::Settings(SettingsCmd::GetAll {
            request: device,
            level: SettingLevel::Device,
        }));
    }

    /// The shown value of a switch: the value of a write in flight, else the stored value.
    pub fn value(&self, setting: BoolSetting) -> bool {
        match self.pending.iter().find(|write| write.key == setting.key) {
            Some(write) => setting.read(Some(&write.value)),
            None => {
                let stored = match level_of(setting) {
                    SettingLevel::Device => &self.device_values,
                    _ => &self.values,
                };
                setting.read(stored.get(setting.key))
            }
        }
    }

    /// Whether a switch is shown: a switch that depends on another one is hidden while that one is
    /// off.
    fn shown(&self, setting: BoolSetting) -> bool {
        match requires(setting) {
            Some(required) => self.value(required),
            None => true,
        }
    }

    /// Applies a core event: the answers to the reads, the changes of the Account and the Device
    /// settings, and the outcome of the writes. Other levels and answers to other requests are
    /// ignored.
    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::Settings(SettingsEvt::All {
                request,
                level: SettingLevel::Account,
                values,
            }) if self.is_loading(*request) => {
                self.values = values.clone();
                self.answered(*request);
            }
            Event::Settings(SettingsEvt::All {
                request,
                level: SettingLevel::Device,
                values,
            }) if self.is_loading(*request) => {
                self.device_values = values.clone();
                self.answered(*request);
            }
            Event::Settings(SettingsEvt::Changed {
                key,
                level: level @ (SettingLevel::Account | SettingLevel::Device),
                value,
            }) => {
                let stored = match level {
                    SettingLevel::Device => &mut self.device_values,
                    _ => &mut self.values,
                };
                match value {
                    Some(value) => {
                        stored.insert(key.clone(), value.clone());
                    }
                    None => {
                        stored.remove(key);
                    }
                }
            }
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

    /// Whether `request` is one of the pending reads.
    fn is_loading(&self, request: RequestId) -> bool {
        matches!(&self.status, Status::Loading(pending) if pending.contains(&request))
    }

    /// Records the answer to a read; the tab is loaded once every read is answered.
    fn answered(&mut self, request: RequestId) {
        if let Status::Loading(pending) = &mut self.status {
            pending.retain(|read| *read != request);
            if pending.is_empty() {
                self.status = Status::Loaded;
            }
        }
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
            Message::SetLanguage(tag) => self.set_language(&tag, outbox),
        }
    }

    /// Switches the UI language at once and queues the write of the choice as a device setting.
    /// The current language, or an unknown tag, queues nothing. A refused write shows the error
    /// line; the switch stays.
    fn set_language(&mut self, tag: &str, outbox: &mut Vec<Command>) {
        if tag.eq_ignore_ascii_case(i18n::current_language()) {
            return;
        }
        if let Err(err) = i18n::set_language(tag) {
            tracing::warn!(%err, "cannot switch the language");
            return;
        }
        // The table's spelling of the tag, whatever the case of `tag`.
        let tag = i18n::current_language();
        self.save_failed = false;
        let request = RequestId::next();
        self.pending.push(Pending {
            request,
            key: LANGUAGE,
            value: json!(tag),
        });
        outbox.push(Command::Settings(SettingsCmd::Set {
            request,
            key: LANGUAGE.to_owned(),
            level: SettingLevel::Device,
            value: json!(tag),
        }));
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
            value: json!(on),
        });
        outbox.push(Command::Settings(SettingsCmd::Set {
            request,
            key: setting.key.to_owned(),
            level: level_of(setting),
            value: json!(on),
        }));
    }

    /// Renders the Preferences tab.
    pub fn view_preferences(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let padding = Padding {
            top: 0.0,
            right: tokens.space.x4,
            bottom: 0.0,
            left: 0.0,
        };
        container(self.view(preferences_items))
            .padding(padding)
            .width(Length::Fill)
            .into()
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
            Status::Idle | Status::Loading(_) => loading(&tokens, t!("w11-preferences-loading")),
            Status::Failed => {
                let content: Vec<Element<'_, Message>> = vec![
                    error_text(t!("w11-preferences-load-failed")),
                    button::secondary(&t!("w11-preferences-retry"), Some(Message::Retry)).into(),
                ];
                column(content).spacing(tokens.space.x2).into()
            }
            Status::Loaded => {
                let mut content = items(self, &tokens);
                if self.save_failed {
                    content.push(error_text(t!("w11-preferences-error")));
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

/// The items of the Preferences tab: the Language row, then one block per section of [`SECTIONS`].
fn preferences_items<'a>(state: &'a State, tokens: &Tokens) -> Vec<Element<'a, Message>> {
    let language: Element<'a, Message> = language_row(tokens);
    std::iter::once(language)
        .chain(SECTIONS.iter().map(|(title, explanation, switches)| {
            let mut block: Vec<Element<'a, Message>> = vec![heading(tokens, tr(title))];
            if let Some(explanation) = explanation {
                block.push(line(tokens, tokens.colors.text_secondary, tr(explanation)));
            }
            block.extend(
                switches
                    .iter()
                    .filter(|(setting, _)| state.shown(*setting))
                    .map(|(setting, label)| state.switch(*setting, label)),
            );
            column(block).spacing(tokens.space.x2).into()
        }))
        .collect()
}

/// The Language row: its label, and the dropdown of the shipped languages, showing the current one.
fn language_row<'a>(tokens: &Tokens) -> Element<'a, Message> {
    let options = language_options();
    let selected = current_choice(&options);
    column(vec![
        heading(tokens, t!("w11-preferences-language")),
        dropdown::dropdown(
            options,
            selected,
            &t!("w11-preferences-language"),
            |choice: LanguageChoice| Message::SetLanguage(choice.tag.to_owned()),
        ),
    ])
    .spacing(tokens.space.x2)
    .into()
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
    use lattice_core::api::settings::AUTOPLAY_VIDEO;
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

    /// The requests of the reads queued in `outbox`, with their levels. Every command must be a read.
    fn get_alls(outbox: &[Command]) -> Vec<(RequestId, SettingLevel)> {
        outbox
            .iter()
            .map(|command| match command {
                Command::Settings(SettingsCmd::GetAll { request, level }) => {
                    (*request, level.clone())
                }
                other => panic!("expected a GetAll, got {other:?}"),
            })
            .collect()
    }

    /// A state with the reads answered by `values` (Account) and `device` (Device).
    fn loaded_with(values: &[(&str, Value)], device: &[(&str, Value)]) -> State {
        let mut state = State::new();
        let mut outbox = Vec::new();
        state.load(&mut outbox);
        for (request, level) in get_alls(&outbox) {
            let stored = match level {
                SettingLevel::Device => device,
                _ => values,
            };
            state.on_event(&Event::Settings(SettingsEvt::All {
                request,
                level,
                values: stored
                    .iter()
                    .map(|(key, value)| ((*key).to_owned(), value.clone()))
                    .collect(),
            }));
        }
        state
    }

    /// A state with the reads answered by `values`, the device settings absent.
    fn loaded(values: &[(&str, Value)]) -> State {
        loaded_with(values, &[])
    }

    #[test]
    fn load_sends_get_all_account_and_device() {
        let mut state = State::new();
        let mut outbox = Vec::new();

        state.load(&mut outbox);

        let levels: Vec<SettingLevel> = get_alls(&outbox)
            .into_iter()
            .map(|(_, level)| level)
            .collect();
        assert_eq!(levels, [SettingLevel::Account, SettingLevel::Device]);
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
    fn preferences_url_switches_write_device_level() {
        let mut state = loaded(&[]);
        let mut outbox = Vec::new();

        state.update(Message::Toggle(URL_PREVIEWS, false), &mut outbox);
        let (_, key, level, value) = only_set(&outbox);
        assert_eq!(key, URL_PREVIEWS.key);
        assert_eq!(level, SettingLevel::Device);
        assert_eq!(value, json!(false));
        assert!(!state.value(URL_PREVIEWS), "optimistic");

        outbox.clear();
        state.update(Message::Toggle(URL_PREVIEWS_E2EE, true), &mut outbox);
        let (_, key, level, value) = only_set(&outbox);
        assert_eq!(key, URL_PREVIEWS_E2EE.key);
        assert_eq!(level, SettingLevel::Device);
        assert_eq!(value, json!(true));
    }

    #[test]
    fn url_switches_read_device_values() {
        let state = loaded_with(
            &[(URL_PREVIEWS.key, json!(true))],
            &[(URL_PREVIEWS.key, json!(false))],
        );

        assert!(!state.value(URL_PREVIEWS), "the device value");
        assert!(!state.value(URL_PREVIEWS_E2EE), "absent: default off");
    }

    #[test]
    fn device_change_updates_url_switch() {
        let mut state = loaded(&[]);

        state.on_event(&Event::Settings(SettingsEvt::Changed {
            key: URL_PREVIEWS.key.to_owned(),
            level: SettingLevel::Device,
            value: Some(json!(false)),
        }));
        assert!(!state.value(URL_PREVIEWS));

        // The same key at the Account level is not this switch.
        state.on_event(&Event::Settings(SettingsEvt::Changed {
            key: URL_PREVIEWS.key.to_owned(),
            level: SettingLevel::Account,
            value: Some(json!(true)),
        }));
        assert!(!state.value(URL_PREVIEWS));
    }

    #[test]
    fn preferences_e2ee_hidden_when_previews_off() {
        let mut state = loaded(&[]);
        assert!(state.shown(URL_PREVIEWS_E2EE), "previews on by default");
        assert!(state.shown(URL_PREVIEWS));

        let mut outbox = Vec::new();
        state.update(Message::Toggle(URL_PREVIEWS, false), &mut outbox);
        assert!(
            !state.shown(URL_PREVIEWS_E2EE),
            "hidden while previews are off"
        );
        assert!(state.shown(URL_PREVIEWS));
        assert!(
            state.shown(SEND_READ_RECEIPTS),
            "other switches are not hidden"
        );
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
        let reads = get_alls(&outbox);
        let (request, device) = (reads[0].0, reads[1].0);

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

        // The reads of this tab are still answered by their own requests: loaded once both are.
        state.on_event(&Event::Settings(SettingsEvt::All {
            request,
            level: SettingLevel::Account,
            values: BTreeMap::new(),
        }));
        assert!(
            matches!(state.status, Status::Loading(_)),
            "device read pending"
        );
        state.on_event(&Event::Settings(SettingsEvt::All {
            request: device,
            level: SettingLevel::Device,
            values: BTreeMap::new(),
        }));
        assert!(matches!(state.status, Status::Loaded));
    }

    #[test]
    fn failed_load_retries() {
        let mut state = State::new();
        let mut outbox = Vec::new();
        state.load(&mut outbox);
        let first = get_alls(&outbox)[0].0;

        state.on_event(&Event::Error {
            area: Area::Settings,
            request: Some(first),
            kind: ErrorKind::Network,
        });
        assert!(matches!(state.status, Status::Failed));

        outbox.clear();
        state.update(Message::Retry, &mut outbox);
        let retry = get_alls(&outbox);
        assert_eq!(retry.len(), 2, "{outbox:?}");
        assert_ne!(retry[0].0, first);
        assert!(matches!(state.status, Status::Loading(_)));
    }

    #[test]
    fn the_inline_video_switch_is_shown_only_with_the_video_feature() {
        let shown = SECTIONS
            .iter()
            .flat_map(|(_, _, switches)| switches.iter())
            .any(|(setting, _)| *setting == AUTOPLAY_VIDEO);
        assert_eq!(shown, cfg!(feature = "video"));
    }

    #[test]
    fn every_ftl_key_resolves() {
        let mut keys: Vec<&str> = Vec::new();
        for (title, explanation, switches) in SECTIONS {
            keys.push(title);
            keys.extend(explanation.iter());
            keys.extend(switches.iter().map(|(_, label)| *label));
        }
        keys.push("w11-preferences-language");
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
        assert_eq!(outbox.len(), 2, "only the reads: {outbox:?}");

        let request = get_alls(&outbox)[0].0;
        state.on_event(&Event::Error {
            area: Area::Settings,
            request: Some(request),
            kind: ErrorKind::Network,
        });
        assert!(matches!(state.status, Status::Failed));

        state.update(Message::Toggle(AUTOPLAY_GIFS, false), &mut outbox);
        assert_eq!(outbox.len(), 2, "no write when failed: {outbox:?}");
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

    #[test]
    fn language_dropdown_lists_shipped_languages() {
        let _isolation = i18n::isolate_for_tests();
        let options = language_options();
        let tags: Vec<&str> = options.iter().map(|choice| choice.tag).collect();
        let shipped: Vec<&str> = i18n::languages()
            .iter()
            .map(|language| language.tag)
            .collect();
        assert_eq!(tags, shipped);
        assert!(!tags.contains(&"en-XA"), "the pseudo-locale is for QA");
        assert_eq!(
            options.first(),
            Some(&LanguageChoice {
                tag: "en",
                name: "English"
            })
        );
        let french = options.iter().find(|choice| choice.tag == "fr");
        assert_eq!(french.map(ToString::to_string).as_deref(), Some("Français"));
        assert!(
            options
                .iter()
                .all(|choice| i18n::language_name(choice.tag) == Some(choice.name))
        );
        let selected = current_choice(&options);
        assert_eq!(selected.map(|choice| choice.name), Some("English"));
        i18n::set_language("fr").ok();
        let selected = current_choice(&options);
        assert_eq!(selected.map(|choice| choice.name), Some("Français"));
    }

    #[test]
    fn set_language_switches_and_saves_device_setting() {
        let _isolation = i18n::isolate_for_tests();
        let mut state = loaded(&[]);
        let mut outbox = Vec::new();

        state.update(Message::SetLanguage("fr".to_owned()), &mut outbox);

        assert_eq!(i18n::current_language(), "fr");
        let (_, key, level, value) = only_set(&outbox);
        assert_eq!(key, LANGUAGE);
        assert_eq!(level, SettingLevel::Device);
        assert_eq!(value, json!("fr"));
    }

    #[test]
    fn set_language_same_does_nothing() {
        let _isolation = i18n::isolate_for_tests();
        let mut state = loaded(&[]);
        let mut outbox = Vec::new();
        let before = i18n::revision();

        state.update(Message::SetLanguage("en".to_owned()), &mut outbox);

        assert!(outbox.is_empty(), "{outbox:?}");
        assert!(state.pending.is_empty());
        assert_eq!(i18n::revision(), before);
        assert_eq!(i18n::current_language(), "en");
    }

    #[test]
    fn set_language_unknown_tag_keeps_current_and_saves_nothing() {
        let _isolation = i18n::isolate_for_tests();
        let mut state = loaded(&[]);
        let mut outbox = Vec::new();
        let before = i18n::revision();

        state.update(Message::SetLanguage("xx-YY".to_owned()), &mut outbox);

        assert_eq!(i18n::current_language(), "en");
        assert_eq!(i18n::revision(), before);
        assert!(outbox.is_empty(), "{outbox:?}");
        assert!(state.pending.is_empty());
    }

    #[test]
    fn failed_language_write_shows_save_failed() {
        let _isolation = i18n::isolate_for_tests();
        let mut state = loaded(&[]);
        let mut outbox = Vec::new();
        state.update(Message::SetLanguage("fr".to_owned()), &mut outbox);
        let (request, _, _, _) = only_set(&outbox);

        state.on_event(&Event::Error {
            area: Area::Settings,
            request: Some(request),
            kind: ErrorKind::Forbidden,
        });

        assert!(state.save_failed);
        assert!(state.pending.is_empty());
    }
}
