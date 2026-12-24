//! User settings tab "Desktop" (F39b): the settings of this device as the desktop app has them.
//! The start at system login (the OS autostart entry, read and written by the host), the start
//! minimised, the tray icon with minimise to tray on close, the hardware acceleration (read before
//! the window opens, so it applies at the next start), the spell check with its dictionaries, and
//! the network proxy (read when the Matrix clients are built, so it applies at the next start).
//! The menu bar setting of Element is not shown: iced draws no in-window menu bar on Windows and
//! Linux, and macOS always has the app menu.
//!
//! The same rules as the Labs tab: the stored values are read each time the tab is selected; a
//! change is optimistic, the switch shows the new value at once and the write is kept until the
//! core answers it; a refused write shows the stored value again and the error line. One write
//! per switch is in flight, and a switch whose value is not read yet is disabled. The autostart
//! and the dictionaries come from the host: the tab asks for them with [`Intent::LoadDesktop`] and
//! the app answers with [`Message::HostLoaded`]; the autostart switch asks the host with
//! [`Intent::SetAutostart`] and the app answers with [`Message::AutostartWritten`].

use core_api::settings::{
    APP_MENU_ENTRY, BoolSetting, HARDWARE_ACCELERATION, MINIMISE_TO_TRAY, PROXY_URL, ProxyError,
    SPELL_CHECK, SPELL_CHECK_LANGUAGES, START_MINIMISED, SettingLevel, SettingsCmd, SettingsEvt,
    check_proxy_url,
};
use core_api::{Command, Event, RequestId};
use iced::Element;
use iced::widget::column;
use serde_json::{Value, json};

use super::{Intent, heading, line};
use crate::host::{AutostartState, SpellLanguages};
use crate::t;
use crate::theme;
use crate::widgets::{button, checkbox, text_field, toggle};

/// The placeholder of the proxy field: an example, so it is not translated.
const PROXY_PLACEHOLDER: &str = "http://proxy.example.org:8080";

/// Tab state.
#[derive(Debug)]
pub struct State {
    /// The bool switches, in Element's order after the autostart: start minimised, tray, hardware
    /// acceleration, spell check.
    items: Vec<Item>,
    /// The start at system login as the host reported it; `None` until the host answers.
    autostart: Option<AutostartState>,
    /// Whether the host could not read the start at login: shows the error line instead.
    autostart_unreadable: bool,
    /// The start at login shown: the stored value, or the value of the write in flight.
    autostart_on: bool,
    /// The start at login write sent and not answered yet.
    autostart_writing: bool,
    /// Whether a start at login write was answered since the last load: the load's answer is
    /// then older than the OS state and its start at login is ignored.
    autostart_written: bool,
    /// Whether the host refused the start at login write: shows the error line.
    autostart_failed: bool,
    /// Whether the host has a tray icon: without one the minimise-to-tray switch is disabled
    /// and off, with a note that closing quits.
    tray: bool,
    /// Whether this run can list itself in the app menu; its switch shows only then.
    app_menu: bool,
    /// Whether the renderer of this run is the hardware one; the hardware acceleration switch
    /// differs from it when a restart is needed. `None` until the host answers.
    renderer_hardware: Option<bool>,
    /// The dictionaries as the host reported them; `None` until the host answers.
    dictionaries: Option<SpellLanguages>,
    /// The spell check languages array.
    languages: Languages,
    /// The network proxy.
    proxy: Proxy,
    /// Whether the core refused a read: shows the error line.
    load_failed: bool,
    /// Whether the core refused a write: shows the error line.
    save_failed: bool,
}

/// One bool switch: where its value is stored, what the core answered, and what is in flight.
#[derive(Debug)]
struct Item {
    /// The setting the switch changes.
    setting: BoolSetting,
    /// The stored value, `None` until its read answers.
    stored: Option<bool>,
    /// The read sent and not answered yet.
    read: Option<RequestId>,
    /// The write sent and not answered yet, with the value it sets.
    write: Option<(RequestId, bool)>,
}

impl Item {
    fn new(setting: BoolSetting) -> Self {
        Self {
            setting,
            stored: None,
            read: None,
            write: None,
        }
    }

    /// Whether an event about `key` at `level` is about this switch.
    fn is(&self, key: &str, level: &SettingLevel) -> bool {
        self.setting.key == key && *level == SettingLevel::Device
    }

    /// The shown value: the value of the write in flight, else the stored value.
    fn shown(&self) -> bool {
        match self.write {
            Some((_, on)) => on,
            None => self.stored.unwrap_or(self.setting.default),
        }
    }
}

/// The spell check languages array: where it is stored and what is in flight.
#[derive(Debug, Default)]
struct Languages {
    /// The read of the stored array, sent and not answered yet.
    read: Option<RequestId>,
    /// Whether the stored array is known: its read answered, or a change of it came.
    known: bool,
    /// The stored array; `None` when it is unset or is not an array of strings.
    stored: Option<Vec<String>>,
    /// The write sent and not answered yet, with the array it sets.
    write: Option<(RequestId, Vec<String>)>,
}

/// The network proxy: where it is stored, what the field shows, and what is in flight.
#[derive(Debug, Default)]
struct Proxy {
    /// The read sent and not answered yet.
    read: Option<RequestId>,
    /// Whether the stored value is known: its read answered, or a change of it came.
    known: bool,
    /// The stored proxy URL; `None` when unset.
    stored: Option<String>,
    /// The text in the field.
    draft: String,
    /// The write sent and not answered yet, with the value it sets (`None` removes the setting).
    write: Option<(RequestId, Option<String>)>,
    /// Why the text is refused, shown under the field. The save is not sent while this is set.
    invalid: Option<ProxyError>,
    /// Whether a save went through since the load: the restart note is shown.
    saved: bool,
}

/// What the host tells the tab when it loads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopHost {
    /// The start at login, or the OS message when it cannot be read.
    pub autostart: Result<AutostartState, String>,
    /// The dictionaries of the system and the ones loaded now.
    pub languages: SpellLanguages,
    /// Whether the renderer of this run is the hardware one (see `Host::hardware_acceleration`).
    pub hardware_acceleration: bool,
    /// Whether the host has a tray icon.
    pub tray: bool,
    /// Whether this run can list itself in the app menu (Linux, not installed by a package).
    pub app_menu: bool,
}

/// Tab messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// Turns a bool switch on or off.
    Toggle(BoolSetting, bool),
    /// Starts the app at system login, or not. Answered by [`Message::AutostartWritten`].
    SetAutostart(bool),
    /// The host's answer to the load: the start at login, the dictionaries and the tray.
    HostLoaded(DesktopHost),
    /// The host's answer to a [`Message::SetAutostart`]: the value asked and the outcome.
    AutostartWritten(bool, Result<(), String>),
    /// Turns a spell check language on or off.
    ToggleLanguage(String, bool),
    /// The proxy field changed: the new text.
    ProxyEdit(String),
    /// Saves the proxy field: an empty field removes the proxy.
    ProxySave,
    /// Restarts the app now, to apply the renderer or the proxy.
    RestartNow,
}

impl Default for State {
    fn default() -> Self {
        Self::new()
    }
}

/// The Get of a device setting.
fn get(request: RequestId, key: &str) -> Command {
    Command::Settings(SettingsCmd::Get {
        request,
        key: key.to_owned(),
        level: SettingLevel::Device,
    })
}

/// The languages a stored SPELL_CHECK_LANGUAGES value holds: a JSON array of strings. `None` when
/// the value is absent or is not such an array (it counts as unset).
pub fn stored_languages(value: Option<&Value>) -> Option<Vec<String>> {
    value?
        .as_array()?
        .iter()
        .map(|tag| tag.as_str().map(str::to_owned))
        .collect()
}

/// The proxy URL a stored value holds: a non-empty string. `None` when unset, empty or not a string.
pub fn stored_proxy(value: Option<&Value>) -> Option<String> {
    value?
        .as_str()
        .filter(|url| !url.is_empty())
        .map(str::to_owned)
}

/// Sorts and removes the repeated tags.
fn normalise(languages: &mut Vec<String>) {
    languages.sort();
    languages.dedup();
}

impl State {
    /// A tab with nothing read yet.
    pub fn new() -> Self {
        Self {
            items: [
                START_MINIMISED,
                MINIMISE_TO_TRAY,
                HARDWARE_ACCELERATION,
                SPELL_CHECK,
                APP_MENU_ENTRY,
            ]
            .into_iter()
            .map(Item::new)
            .collect(),
            autostart: None,
            autostart_unreadable: false,
            autostart_on: false,
            autostart_writing: false,
            autostart_written: false,
            autostart_failed: false,
            tray: false,
            app_menu: false,
            renderer_hardware: None,
            dictionaries: None,
            languages: Languages::default(),
            proxy: Proxy::default(),
            load_failed: false,
            save_failed: false,
        }
    }

    /// Queues the reads of the bool switches and of the languages, and asks the host for the
    /// start at login and the dictionaries. A stored value is kept while a write is in flight: the
    /// write's answer decides what it becomes.
    pub fn load(&mut self, outbox: &mut Vec<Command>, intents: &mut Vec<Intent>) {
        self.load_failed = false;
        self.save_failed = false;
        self.autostart_failed = false;
        self.autostart_unreadable = false;
        self.autostart_written = false;
        if !self.autostart_writing {
            self.autostart = None;
            self.autostart_on = false;
        }
        for item in &mut self.items {
            let request = RequestId::next();
            if item.write.is_none() {
                item.stored = None;
            }
            item.read = Some(request);
            outbox.push(get(request, item.setting.key));
        }
        let request = RequestId::next();
        if self.languages.write.is_none() {
            self.languages.stored = None;
            self.languages.known = false;
        }
        self.languages.read = Some(request);
        outbox.push(get(request, SPELL_CHECK_LANGUAGES));
        let request = RequestId::next();
        if self.proxy.write.is_none() {
            self.proxy.stored = None;
            self.proxy.known = false;
        }
        self.proxy.saved = false;
        self.proxy.read = Some(request);
        outbox.push(get(request, PROXY_URL));
        intents.push(Intent::LoadDesktop);
    }

    /// Applies a core event: the answers to the reads, the changes of the settings, and the
    /// outcome of the writes. Other keys, other levels and other requests are ignored.
    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::Settings(SettingsEvt::Value {
                request,
                key,
                level,
                value,
            }) if self.proxy.read == Some(*request)
                && key.as_str() == PROXY_URL
                && *level == SettingLevel::Device =>
            {
                self.proxy.read = None;
                // A read answered while a save is in flight is older than the save.
                if self.proxy.write.is_none() {
                    self.set_proxy_stored(value.as_ref());
                }
            }
            Event::Settings(SettingsEvt::Changed { key, level, value })
                if key.as_str() == PROXY_URL && *level == SettingLevel::Device =>
            {
                self.proxy.read = None;
                self.set_proxy_stored(value.as_ref());
            }
            Event::Settings(SettingsEvt::Value {
                request,
                key,
                level,
                value,
            }) => {
                if let Some(item) = self
                    .items
                    .iter_mut()
                    .find(|item| item.read == Some(*request) && item.is(key, level))
                {
                    item.read = None;
                    // A read answered while a write is in flight is older than the write: the
                    // write's Changed event decides the stored value.
                    if item.write.is_none() {
                        item.stored = Some(item.setting.read(value.as_ref()));
                    }
                } else if self.languages.read == Some(*request)
                    && key.as_str() == SPELL_CHECK_LANGUAGES
                    && *level == SettingLevel::Device
                {
                    self.languages.read = None;
                    self.languages.known = true;
                    if self.languages.write.is_none() {
                        self.languages.stored = stored_languages(value.as_ref());
                    }
                }
            }
            Event::Settings(SettingsEvt::Changed { key, level, value }) => {
                // A read still unanswered was sent before this change: its answer would be stale.
                if let Some(item) = self.items.iter_mut().find(|item| item.is(key, level)) {
                    item.read = None;
                    item.stored = Some(item.setting.read(value.as_ref()));
                } else if key.as_str() == SPELL_CHECK_LANGUAGES && *level == SettingLevel::Device {
                    self.languages.read = None;
                    self.languages.known = true;
                    self.languages.stored = stored_languages(value.as_ref());
                }
            }
            Event::Settings(SettingsEvt::Done { request }) => {
                self.proxy_written(*request);
                for item in &mut self.items {
                    if item.write.is_some_and(|(pending, _)| pending == *request) {
                        item.write = None;
                    }
                }
                if self
                    .languages
                    .write
                    .as_ref()
                    .is_some_and(|(pending, _)| *pending == *request)
                {
                    self.languages.write = None;
                }
            }
            Event::Error {
                request: Some(request),
                ..
            } => self.on_error(*request),
            _ => {}
        }
    }

    /// A refused read disables the switch (or the languages) and shows the error; a refused write
    /// shows the stored value again and the error.
    fn on_error(&mut self, request: RequestId) {
        if self.proxy_refused(request) {
            return;
        }
        if let Some(item) = self
            .items
            .iter_mut()
            .find(|item| item.read == Some(request))
        {
            item.read = None;
            if item.write.is_none() {
                item.stored = None;
            }
            self.load_failed = true;
            return;
        }
        if self.languages.read == Some(request) {
            self.languages.read = None;
            if self.languages.write.is_none() {
                self.languages.stored = None;
                self.languages.known = false;
            }
            self.load_failed = true;
            return;
        }
        if let Some(item) = self
            .items
            .iter_mut()
            .find(|item| item.write.is_some_and(|(pending, _)| pending == request))
        {
            item.write = None;
            self.save_failed = true;
            return;
        }
        if self
            .languages
            .write
            .as_ref()
            .is_some_and(|(pending, _)| *pending == request)
        {
            self.languages.write = None;
            self.save_failed = true;
        }
    }

    /// Handles a message, queuing commands in `outbox` and requests to the app in `intents`.
    pub fn update(
        &mut self,
        message: Message,
        outbox: &mut Vec<Command>,
        intents: &mut Vec<Intent>,
    ) {
        match message {
            Message::Toggle(setting, on) => self.toggle(setting, on, outbox),
            Message::SetAutostart(on) => self.set_autostart(on, intents),
            Message::HostLoaded(host) => self.host_loaded(host),
            Message::AutostartWritten(on, result) => self.autostart_written(on, result),
            Message::ToggleLanguage(tag, on) => self.toggle_language(tag, on, outbox),
            Message::ProxyEdit(text) => {
                self.proxy.draft = text;
                self.proxy.invalid = None;
            }
            Message::ProxySave => self.save_proxy(outbox),
            Message::RestartNow => intents.push(Intent::RestartApp),
        }
    }

    /// Shows a switch at once and queues its write. A switch not read yet, with a write in flight,
    /// or one that changes nothing, queues nothing.
    fn toggle(&mut self, setting: BoolSetting, on: bool, outbox: &mut Vec<Command>) {
        let Some(item) = self
            .items
            .iter_mut()
            .find(|item| item.setting.key == setting.key)
        else {
            return;
        };
        if item.stored.is_none() || item.write.is_some() || item.shown() == on {
            return;
        }
        self.save_failed = false;
        let request = RequestId::next();
        item.write = Some((request, on));
        outbox.push(Command::Settings(SettingsCmd::Set {
            request,
            key: item.setting.key.to_owned(),
            level: SettingLevel::Device,
            value: json!(on),
        }));
    }

    /// Shows the start at login at once and asks the host to set it. Only when the start at login
    /// is known, and no other write is in flight, and only for a change.
    fn set_autostart(&mut self, on: bool, intents: &mut Vec<Intent>) {
        let known = matches!(
            self.autostart,
            Some(AutostartState::Enabled | AutostartState::Disabled)
        );
        if !known || self.autostart_writing || self.autostart_on == on {
            return;
        }
        self.autostart_on = on;
        self.autostart_writing = true;
        self.autostart_failed = false;
        intents.push(Intent::SetAutostart(on));
    }

    /// Takes the host's answer to the load. The write in flight, if any, keeps its value.
    fn host_loaded(&mut self, host: DesktopHost) {
        if !self.autostart_written {
            self.autostart_unreadable = host.autostart.is_err();
            self.autostart = host.autostart.ok();
            if !self.autostart_writing {
                self.autostart_on = self.autostart == Some(AutostartState::Enabled);
            }
        }
        self.tray = host.tray;
        self.app_menu = host.app_menu;
        self.renderer_hardware = Some(host.hardware_acceleration);
        self.dictionaries = Some(host.languages);
    }

    /// Takes the host's answer to a write of the start at login. A refused write puts back the
    /// value before it, which is the opposite of the value asked.
    fn autostart_written(&mut self, on: bool, result: Result<(), String>) {
        self.autostart_writing = false;
        self.autostart_written = true;
        match result {
            Ok(()) => {
                self.autostart = Some(if on {
                    AutostartState::Enabled
                } else {
                    AutostartState::Disabled
                });
            }
            Err(_) => {
                self.autostart_on = !on;
                self.autostart_failed = true;
            }
        }
    }

    /// The languages checked: the stored array, or the write in flight, or the dictionaries
    /// loaded when the array is unset.
    fn shown_languages(&self) -> Vec<String> {
        if let Some((_, languages)) = &self.languages.write {
            return languages.clone();
        }
        match &self.languages.stored {
            Some(languages) => languages.clone(),
            None => self
                .dictionaries
                .as_ref()
                .map(|dictionaries| dictionaries.active.clone())
                .unwrap_or_default(),
        }
    }

    /// Whether the languages can be changed: the array is read, and no write is in flight.
    fn languages_enabled(&self) -> bool {
        self.languages.known && self.languages.write.is_none()
    }

    /// Writes the whole languages array with `tag` turned on or off: sorted and without repeats.
    /// Shown at once. Nothing is queued when the array would not change, or while it is not read
    /// or a write is in flight.
    fn toggle_language(&mut self, tag: String, on: bool, outbox: &mut Vec<Command>) {
        if !self.languages_enabled() {
            return;
        }
        let mut current = self.shown_languages();
        normalise(&mut current);
        let mut next = current.clone();
        if on {
            next.push(tag);
        } else {
            next.retain(|other| *other != tag);
        }
        normalise(&mut next);
        if next == current {
            return;
        }
        self.save_failed = false;
        let request = RequestId::next();
        outbox.push(Command::Settings(SettingsCmd::Set {
            request,
            key: SPELL_CHECK_LANGUAGES.to_owned(),
            level: SettingLevel::Device,
            value: json!(next.clone()),
        }));
        self.languages.write = Some((request, next));
    }

    /// Takes the stored proxy URL. The field shows it, unless a save is in flight.
    fn set_proxy_stored(&mut self, value: Option<&Value>) {
        self.proxy.known = true;
        self.proxy.stored = stored_proxy(value);
        if self.proxy.write.is_none() {
            self.proxy.draft = self.proxy.stored.clone().unwrap_or_default();
        }
    }

    /// Takes the answer to a save: the stored value is the one saved, and the restart note shows.
    fn proxy_written(&mut self, request: RequestId) {
        if self
            .proxy
            .write
            .as_ref()
            .is_some_and(|(pending, _)| *pending == request)
            && let Some((_, value)) = self.proxy.write.take()
        {
            self.proxy.stored = value;
            self.proxy.saved = true;
        }
    }

    /// A refused read leaves the field disabled and shows the error; a refused save shows the
    /// error and keeps the text. Returns whether the request was the proxy's.
    fn proxy_refused(&mut self, request: RequestId) -> bool {
        if self.proxy.read == Some(request) {
            self.proxy.read = None;
            if self.proxy.write.is_none() {
                self.proxy.stored = None;
                self.proxy.known = false;
            }
            self.load_failed = true;
            return true;
        }
        if self
            .proxy
            .write
            .as_ref()
            .is_some_and(|(pending, _)| *pending == request)
        {
            self.proxy.write = None;
            self.save_failed = true;
            return true;
        }
        false
    }

    /// Checks the field and writes the proxy it holds, trimmed: an empty field removes the
    /// setting. A text that is not a usable proxy is refused at once and nothing is queued. Nothing
    /// is queued while the stored value is not read, or a write is in flight, or when the value
    /// would not change.
    fn save_proxy(&mut self, outbox: &mut Vec<Command>) {
        if !self.proxy.known || self.proxy.write.is_some() {
            return;
        }
        let typed = self.proxy.draft.trim();
        let next = (!typed.is_empty()).then(|| typed.to_owned());
        if let Some(url) = &next
            && let Err(err) = check_proxy_url(url)
        {
            self.proxy.invalid = Some(err);
            return;
        }
        self.proxy.invalid = None;
        if next == self.proxy.stored {
            return;
        }
        self.save_failed = false;
        self.proxy.saved = false;
        let request = RequestId::next();
        let command = match &next {
            Some(url) => SettingsCmd::Set {
                request,
                key: PROXY_URL.to_owned(),
                level: SettingLevel::Device,
                value: json!(url),
            },
            None => SettingsCmd::Unset {
                request,
                key: PROXY_URL.to_owned(),
                level: SettingLevel::Device,
            },
        };
        outbox.push(Command::Settings(command));
        self.proxy.write = Some((request, next));
    }

    /// The shown value of the bool switch of `setting`; `false` when there is no such switch.
    fn shown_of(&self, setting: BoolSetting) -> bool {
        self.items
            .iter()
            .find(|item| item.setting.key == setting.key)
            .is_some_and(Item::shown)
    }

    /// Whether the start at login switch is shown: the host can set it, or has not answered yet.
    fn autostart_shown(&self) -> bool {
        !self.autostart_unreadable && self.autostart != Some(AutostartState::Unsupported)
    }

    /// Whether the minimise-to-tray switch is live: the host has a tray icon.
    fn tray_shown(&self) -> bool {
        self.tray
    }

    /// Whether the hardware acceleration switch asks for another renderer than the running one.
    fn renderer_restart_needed(&self) -> bool {
        self.renderer_hardware
            .is_some_and(|running| running != self.shown_of(HARDWARE_ACCELERATION))
    }

    /// Whether the languages are shown: the spell check is on.
    fn languages_shown(&self) -> bool {
        self.shown_of(SPELL_CHECK)
    }

    /// Renders the tab: the headings, the switches, the languages and the error lines.
    pub fn view(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let mut content: Vec<Element<'_, Message>> =
            vec![heading(&tokens, t!("w11-desktop-group-startup"))];
        if self.load_failed {
            content.push(line(
                &tokens,
                tokens.colors.text_critical_primary,
                t!("w11-desktop-load-failed"),
            ));
        }
        if self.autostart_unreadable {
            content.push(line(
                &tokens,
                tokens.colors.text_critical_primary,
                t!("w11-desktop-autostart-unreadable", brand = brand::APP_NAME),
            ));
        } else if self.autostart_shown() {
            content.push(self.autostart_switch());
        }
        if self.autostart_failed {
            content.push(line(
                &tokens,
                tokens.colors.text_critical_primary,
                t!("w11-desktop-autostart-failed", brand = brand::APP_NAME),
            ));
        }
        content.push(switch(&self.items[0]));
        if self.tray_shown() {
            content.push(switch(&self.items[1]));
        } else {
            content.push(toggle::toggle(
                label(MINIMISE_TO_TRAY),
                false,
                None::<fn(bool) -> Message>,
            ));
            content.push(line(
                &tokens,
                tokens.colors.text_secondary,
                t!("w11-desktop-tray-unavailable"),
            ));
        }
        if self.app_menu {
            content.push(switch(&self.items[4]));
        }
        content.push(switch(&self.items[2]));
        // The renderer is chosen when the window opens: only a new process applies this switch.
        if self.renderer_restart_needed() {
            content.extend(restart_offer(
                &tokens,
                t!("w11-desktop-hardware-restart", brand = brand::APP_NAME),
            ));
        }

        content.push(heading(&tokens, t!("w11-desktop-group-spell")));
        content.push(switch(&self.items[3]));
        if self.languages_shown() {
            content.extend(self.language_checkboxes(&tokens));
        }
        content.extend(self.proxy_section(&tokens));
        if self.save_failed {
            content.push(line(
                &tokens,
                tokens.colors.text_critical_primary,
                t!("w11-desktop-save-failed"),
            ));
        }
        column(content).spacing(tokens.space.x4).into()
    }

    /// The network proxy: the field, its save button, the refusal of the text and the restart note
    /// after a save. The field is disabled until the stored value is read, and while a save is in
    /// flight.
    fn proxy_section(&self, tokens: &theme::Tokens) -> Vec<Element<'_, Message>> {
        let enabled = self.proxy.known && self.proxy.write.is_none();
        let mut field = text_field::text_field(
            Some(&t!("w11-desktop-proxy-label")),
            &self.proxy.draft,
            PROXY_PLACEHOLDER,
            Message::ProxyEdit,
        )
        .help(&t!("w11-desktop-proxy-help"));
        if let Some(error) = &self.proxy.invalid {
            field = field.error(&proxy_error_text(error));
        }
        field = if enabled {
            field.on_submit(Message::ProxySave)
        } else {
            field.disabled()
        };
        let save = button::secondary(
            &t!("w11-desktop-proxy-save"),
            enabled.then_some(Message::ProxySave),
        );
        let mut items: Vec<Element<'_, Message>> = vec![
            heading(tokens, t!("w11-desktop-group-network")),
            field.into(),
            save.into(),
        ];
        if self.proxy.saved {
            items.extend(restart_offer(
                tokens,
                t!("w11-desktop-proxy-restart", brand = brand::APP_NAME),
            ));
        }
        items
    }

    /// The start at login switch: disabled until the host answers and while a write is in flight.
    fn autostart_switch(&self) -> Element<'_, Message> {
        let on_toggle = (self.autostart.is_some() && !self.autostart_writing)
            .then_some(|on: bool| Message::SetAutostart(on));
        toggle::toggle(
            t!("w11-desktop-autostart", brand = brand::APP_NAME),
            self.autostart_on,
            on_toggle,
        )
    }

    /// One checkbox per dictionary the system has, or the line that there is none. Nothing before
    /// the host answers.
    fn language_checkboxes(&self, tokens: &theme::Tokens) -> Vec<Element<'_, Message>> {
        let Some(dictionaries) = &self.dictionaries else {
            return Vec::new();
        };
        if dictionaries.available.is_empty() {
            return vec![line(
                tokens,
                tokens.colors.text_secondary,
                t!("w11-desktop-no-dictionaries"),
            )];
        }
        let shown = self.shown_languages();
        let enabled = self.languages_enabled();
        dictionaries
            .available
            .iter()
            .map(|tag| {
                let checked = shown.contains(tag);
                let tag_for_toggle = tag.clone();
                let on_toggle = enabled
                    .then_some(move |on: bool| Message::ToggleLanguage(tag_for_toggle.clone(), on));
                checkbox::checkbox(tag.clone(), checked, on_toggle)
            })
            .collect()
    }
}

/// A note that a setting applies when the app restarts, with the button that restarts it now.
fn restart_offer<'a>(tokens: &theme::Tokens, note: String) -> Vec<Element<'a, Message>> {
    vec![
        line(tokens, tokens.colors.text_secondary, note),
        button::secondary(&t!("rel-restart-now"), Some(Message::RestartNow)).into(),
    ]
}

/// The label of a bool switch.
fn label(setting: BoolSetting) -> String {
    if setting == START_MINIMISED {
        t!("w11-desktop-start-minimised")
    } else if setting == MINIMISE_TO_TRAY {
        t!("w11-desktop-tray")
    } else if setting == HARDWARE_ACCELERATION {
        t!("w11-desktop-hardware-acceleration")
    } else if setting == APP_MENU_ENTRY {
        t!("w11-desktop-app-menu", brand = brand::APP_NAME)
    } else {
        t!("w11-desktop-spell-check")
    }
}

/// The text of a refused proxy setting. It never shows the address: it may hold a password.
fn proxy_error_text(error: &ProxyError) -> String {
    match error {
        ProxyError::Invalid => t!("w11-desktop-proxy-invalid"),
        ProxyError::Scheme(scheme) => t!("w11-desktop-proxy-scheme", scheme = scheme.as_str()),
    }
}

/// The switch of `item`. Disabled until its value is read, and while its write is in flight.
fn switch(item: &Item) -> Element<'_, Message> {
    let setting = item.setting;
    let on_toggle = (item.stored.is_some() && item.write.is_none())
        .then_some(move |on: bool| Message::Toggle(setting, on));
    toggle::toggle(label(setting), item.shown(), on_toggle)
}

#[cfg(test)]
mod tests;
