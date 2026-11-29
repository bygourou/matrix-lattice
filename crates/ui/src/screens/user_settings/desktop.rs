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

use iced::Element;
use iced::widget::column;
use lattice_core::api::settings::{
    BoolSetting, HARDWARE_ACCELERATION, MINIMISE_TO_TRAY, PROXY_URL, ProxyError, SPELL_CHECK,
    SPELL_CHECK_LANGUAGES, START_MINIMISED, SettingLevel, SettingsCmd, SettingsEvt,
    check_proxy_url,
};
use lattice_core::api::{Command, Event, RequestId};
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
mod tests {
    use lattice_core::api::{Area, ErrorKind};

    use super::*;

    /// The reads queued in `outbox`, as (request, key, level).
    fn gets(outbox: &[Command]) -> Vec<(RequestId, String, SettingLevel)> {
        outbox
            .iter()
            .filter_map(|command| match command {
                Command::Settings(SettingsCmd::Get {
                    request,
                    key,
                    level,
                }) => Some((*request, key.clone(), level.clone())),
                _ => None,
            })
            .collect()
    }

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

    fn host(
        autostart: Result<AutostartState, String>,
        tray: bool,
        available: &[&str],
        active: &[&str],
    ) -> DesktopHost {
        DesktopHost {
            autostart,
            tray,
            hardware_acceleration: true,
            languages: SpellLanguages {
                available: available.iter().map(|tag| (*tag).to_owned()).collect(),
                active: active.iter().map(|tag| (*tag).to_owned()).collect(),
            },
        }
    }

    /// A state with every read answered: the bool switches at their defaults except spell check,
    /// the languages array as `languages` (`None` for unset), and the host's answer given.
    fn loaded(spell_check: bool, languages: Option<Value>, host: DesktopHost) -> State {
        let mut state = State::new();
        let mut outbox = Vec::new();
        let mut intents = Vec::new();
        state.load(&mut outbox, &mut intents);
        for (request, key, level) in gets(&outbox) {
            let value = if key == SPELL_CHECK_LANGUAGES {
                languages.clone()
            } else if key == SPELL_CHECK.key {
                Some(json!(spell_check))
            } else {
                let setting = [START_MINIMISED, MINIMISE_TO_TRAY, HARDWARE_ACCELERATION]
                    .into_iter()
                    .find(|setting| setting.key == key);
                setting.map(|setting| json!(setting.default))
            };
            state.on_event(&Event::Settings(SettingsEvt::Value {
                request,
                key,
                level,
                value,
            }));
        }
        state.update(Message::HostLoaded(host), &mut Vec::new(), &mut Vec::new());
        state
    }

    /// The write answers of the core: the outcome of a write.
    fn done(request: RequestId) -> Event {
        Event::Settings(SettingsEvt::Done { request })
    }

    fn refused(request: RequestId) -> Event {
        Event::Error {
            area: Area::Settings,
            request: Some(request),
            kind: ErrorKind::Forbidden,
        }
    }

    #[test]
    fn load_queues_reads_and_asks_the_host() {
        let mut state = State::new();
        let mut outbox = Vec::new();
        let mut intents = Vec::new();

        state.load(&mut outbox, &mut intents);

        let reads: Vec<(String, SettingLevel)> = gets(&outbox)
            .into_iter()
            .map(|(_, key, level)| (key, level))
            .collect();
        assert_eq!(
            reads,
            [
                (START_MINIMISED.key.to_owned(), SettingLevel::Device),
                (MINIMISE_TO_TRAY.key.to_owned(), SettingLevel::Device),
                (HARDWARE_ACCELERATION.key.to_owned(), SettingLevel::Device),
                (SPELL_CHECK.key.to_owned(), SettingLevel::Device),
                (SPELL_CHECK_LANGUAGES.to_owned(), SettingLevel::Device),
                (PROXY_URL.to_owned(), SettingLevel::Device),
            ]
        );
        assert_eq!(intents, [Intent::LoadDesktop]);
    }

    #[test]
    fn toggle_writes_the_device_setting() {
        let mut state = loaded(
            true,
            None,
            host(Ok(AutostartState::Disabled), true, &[], &[]),
        );
        let mut outbox = Vec::new();

        state.update(
            Message::Toggle(START_MINIMISED, true),
            &mut outbox,
            &mut Vec::new(),
        );

        let (_, key, level, value) = only_set(&outbox);
        assert_eq!(key, START_MINIMISED.key);
        assert_eq!(level, SettingLevel::Device);
        assert_eq!(value, json!(true));
        assert!(state.shown_of(START_MINIMISED), "optimistic");
    }

    #[test]
    fn refused_write_shows_the_stored_value() {
        let mut state = loaded(
            true,
            None,
            host(Ok(AutostartState::Disabled), true, &[], &[]),
        );
        let mut outbox = Vec::new();
        state.update(
            Message::Toggle(SPELL_CHECK, false),
            &mut outbox,
            &mut Vec::new(),
        );
        let (request, _, _, _) = only_set(&outbox);

        state.on_event(&refused(request));

        assert!(state.shown_of(SPELL_CHECK), "back to the stored value");
        assert!(state.items[3].write.is_none());
        assert!(state.save_failed);
    }

    #[test]
    fn autostart_hidden_when_unsupported() {
        let unsupported = loaded(
            true,
            None,
            host(Ok(AutostartState::Unsupported), true, &[], &[]),
        );
        let disabled = loaded(
            true,
            None,
            host(Ok(AutostartState::Disabled), true, &[], &[]),
        );

        assert!(!unsupported.autostart_shown());
        assert!(disabled.autostart_shown());
    }

    #[test]
    fn autostart_failed_write_reverts() {
        let mut state = loaded(
            true,
            None,
            host(Ok(AutostartState::Disabled), true, &[], &[]),
        );
        let mut intents = Vec::new();

        state.update(Message::SetAutostart(true), &mut Vec::new(), &mut intents);
        assert_eq!(intents, [Intent::SetAutostart(true)]);
        assert!(state.autostart_on, "optimistic");
        assert!(state.autostart_writing);

        state.update(
            Message::AutostartWritten(true, Err("denied".to_owned())),
            &mut Vec::new(),
            &mut Vec::new(),
        );
        assert!(!state.autostart_on, "back to the value before the write");
        assert!(!state.autostart_writing);
        assert!(state.autostart_failed);
    }

    #[test]
    fn autostart_load_answer_ignored_after_a_write() {
        let mut state = loaded(
            true,
            None,
            host(Ok(AutostartState::Disabled), true, &[], &[]),
        );
        // The tab is entered again; the user switches before the host answers that load.
        state.load(&mut Vec::new(), &mut Vec::new());
        state.update(
            Message::HostLoaded(host(Ok(AutostartState::Disabled), true, &[], &[])),
            &mut Vec::new(),
            &mut Vec::new(),
        );
        state.update(
            Message::SetAutostart(true),
            &mut Vec::new(),
            &mut Vec::new(),
        );
        state.update(
            Message::AutostartWritten(true, Ok(())),
            &mut Vec::new(),
            &mut Vec::new(),
        );
        state.update(
            Message::HostLoaded(host(Ok(AutostartState::Disabled), true, &[], &[])),
            &mut Vec::new(),
            &mut Vec::new(),
        );

        assert!(state.autostart_on, "the stale load does not undo the write");
        assert_eq!(state.autostart, Some(AutostartState::Enabled));
    }

    #[test]
    fn read_answered_after_a_change_is_ignored() {
        let mut state = State::new();
        let mut outbox = Vec::new();
        state.load(&mut outbox, &mut Vec::new());
        let (read, _, _) = gets(&outbox)
            .into_iter()
            .find(|(_, key, _)| key == START_MINIMISED.key)
            .expect("a read of start minimised");

        state.on_event(&Event::Settings(SettingsEvt::Changed {
            key: START_MINIMISED.key.to_owned(),
            level: SettingLevel::Device,
            value: Some(json!(true)),
        }));
        state.on_event(&Event::Settings(SettingsEvt::Value {
            request: read,
            key: START_MINIMISED.key.to_owned(),
            level: SettingLevel::Device,
            value: Some(json!(false)),
        }));

        assert!(state.shown_of(START_MINIMISED));
    }

    #[test]
    fn tray_switch_hidden_without_tray() {
        let without = loaded(
            true,
            None,
            host(Ok(AutostartState::Disabled), false, &[], &[]),
        );
        let with = loaded(
            true,
            None,
            host(Ok(AutostartState::Disabled), true, &[], &[]),
        );

        assert!(!without.tray_shown());
        assert!(with.tray_shown());
    }

    #[test]
    fn languages_default_to_active_when_unset() {
        let state = loaded(
            true,
            None,
            host(
                Ok(AutostartState::Disabled),
                true,
                &["en_GB", "en_US", "fr_FR"],
                &["en_US"],
            ),
        );
        assert_eq!(state.shown_languages(), ["en_US"]);

        // A value that is not an array of strings counts as unset.
        let state = loaded(
            true,
            Some(json!("fr_FR")),
            host(
                Ok(AutostartState::Disabled),
                true,
                &["en_GB", "en_US", "fr_FR"],
                &["en_US"],
            ),
        );
        assert_eq!(state.shown_languages(), ["en_US"]);
    }

    #[test]
    fn language_toggle_writes_a_sorted_array() {
        let mut state = loaded(
            true,
            Some(json!(["fr_FR", "en_US"])),
            host(
                Ok(AutostartState::Disabled),
                true,
                &["en_GB", "en_US", "fr_FR"],
                &["en_US"],
            ),
        );
        let mut outbox = Vec::new();

        state.update(
            Message::ToggleLanguage("en_GB".to_owned(), true),
            &mut outbox,
            &mut Vec::new(),
        );

        let (_, key, level, value) = only_set(&outbox);
        assert_eq!(key, SPELL_CHECK_LANGUAGES);
        assert_eq!(level, SettingLevel::Device);
        assert_eq!(value, json!(["en_GB", "en_US", "fr_FR"]));
        assert_eq!(
            state.shown_languages(),
            ["en_GB", "en_US", "fr_FR"],
            "optimistic"
        );
    }

    #[test]
    fn languages_hidden_when_spell_check_off() {
        let off = loaded(
            false,
            None,
            host(Ok(AutostartState::Disabled), true, &["en_US"], &["en_US"]),
        );
        let on = loaded(
            true,
            None,
            host(Ok(AutostartState::Disabled), true, &["en_US"], &["en_US"]),
        );

        assert!(!off.languages_shown());
        assert!(on.languages_shown());
    }

    #[test]
    fn stored_languages_keeps_only_arrays_of_strings() {
        assert_eq!(
            stored_languages(Some(&json!(["en_US", "fr_FR"]))),
            Some(vec!["en_US".to_owned(), "fr_FR".to_owned()])
        );
        assert_eq!(stored_languages(Some(&json!(["en_US", 3]))), None);
        assert_eq!(stored_languages(Some(&json!(true))), None);
        assert_eq!(stored_languages(None), None);
    }

    #[test]
    fn done_clears_the_write_and_keeps_the_switch_on() {
        let mut state = loaded(
            true,
            None,
            host(Ok(AutostartState::Disabled), true, &[], &[]),
        );
        let mut outbox = Vec::new();
        state.update(
            Message::Toggle(START_MINIMISED, true),
            &mut outbox,
            &mut Vec::new(),
        );
        let (request, _, _, _) = only_set(&outbox);

        state.on_event(&Event::Settings(SettingsEvt::Changed {
            key: START_MINIMISED.key.to_owned(),
            level: SettingLevel::Device,
            value: Some(json!(true)),
        }));
        state.on_event(&done(request));

        assert!(state.items[0].write.is_none());
        assert!(
            state.shown_of(START_MINIMISED),
            "the stored value is the new one"
        );
        assert!(
            state.shown_of(MINIMISE_TO_TRAY),
            "the other switch keeps its value"
        );
    }

    /// A state with the proxy read and the rest loaded, the stored proxy as `proxy` (`None` for
    /// unset).
    fn with_proxy(proxy: Option<Value>) -> State {
        let mut state = loaded(
            true,
            None,
            host(Ok(AutostartState::Disabled), true, &[], &[]),
        );
        state.on_event(&Event::Settings(SettingsEvt::Changed {
            key: PROXY_URL.to_owned(),
            level: SettingLevel::Device,
            value: proxy,
        }));
        state
    }

    /// The proxy field typed, then saved.
    fn save_typed(state: &mut State, text: &str) -> Vec<Command> {
        let mut outbox = Vec::new();
        state.update(
            Message::ProxyEdit(text.to_owned()),
            &mut outbox,
            &mut Vec::new(),
        );
        state.update(Message::ProxySave, &mut outbox, &mut Vec::new());
        outbox
    }

    #[test]
    fn proxy_read_fills_the_field() {
        let state = with_proxy(Some(json!("http://proxy.example.org:8080")));

        assert_eq!(state.proxy.draft, "http://proxy.example.org:8080");
        assert_eq!(
            state.proxy.stored.as_deref(),
            Some("http://proxy.example.org:8080")
        );
        assert!(state.proxy.known);
    }

    #[test]
    fn proxy_save_writes_the_trimmed_url_at_device_level() {
        let mut state = with_proxy(None);

        let outbox = save_typed(&mut state, "  http://proxy.example.org:8080 ");

        let (request, key, level, value) = only_set(&outbox);
        assert_eq!(key, PROXY_URL);
        assert_eq!(level, SettingLevel::Device);
        assert_eq!(value, json!("http://proxy.example.org:8080"));
        assert_eq!(state.proxy.write.as_ref().map(|(id, _)| *id), Some(request));
    }

    #[test]
    fn proxy_save_refuses_a_text_that_is_not_a_usable_proxy() {
        let mut state = with_proxy(None);

        let outbox = save_typed(&mut state, "ftp://127.0.0.1:1080");

        assert!(outbox.is_empty(), "{outbox:?}");
        assert_eq!(
            state.proxy.invalid,
            Some(ProxyError::Scheme("ftp".to_owned()))
        );
        let outbox = save_typed(&mut state, "not a url");
        assert!(outbox.is_empty(), "{outbox:?}");
        assert_eq!(state.proxy.invalid, Some(ProxyError::Invalid));
    }

    #[test]
    fn proxy_save_of_an_empty_field_removes_the_setting() {
        let mut state = with_proxy(Some(json!("http://proxy.example.org:8080")));

        let outbox = save_typed(&mut state, "   ");

        assert!(
            outbox.iter().any(|command| matches!(
                command,
                Command::Settings(SettingsCmd::Unset { key, level, .. })
                    if key == PROXY_URL && *level == SettingLevel::Device
            )),
            "{outbox:?}"
        );
    }

    #[test]
    fn proxy_save_of_an_unchanged_value_queues_nothing() {
        let mut state = with_proxy(Some(json!("http://proxy.example.org:8080")));

        let outbox = save_typed(&mut state, "http://proxy.example.org:8080");

        assert!(outbox.is_empty(), "{outbox:?}");
    }

    #[test]
    fn proxy_save_waits_for_the_stored_value_to_be_read() {
        let mut state = State::new();
        state.load(&mut Vec::new(), &mut Vec::new());
        state.proxy.draft = "http://proxy.example.org:8080".to_owned();

        let mut outbox = Vec::new();
        state.update(Message::ProxySave, &mut outbox, &mut Vec::new());

        assert!(outbox.is_empty(), "{outbox:?}");
    }

    #[test]
    fn hardware_acceleration_asks_for_a_restart_only_when_it_differs_from_the_running_renderer() {
        let mut state = loaded(
            false,
            None,
            host(Ok(AutostartState::Disabled), true, &[], &[]),
        );
        assert!(
            !state.renderer_restart_needed(),
            "the stored value is the running one"
        );

        let mut outbox = Vec::new();
        state.update(
            Message::Toggle(HARDWARE_ACCELERATION, false),
            &mut outbox,
            &mut Vec::new(),
        );
        assert!(state.renderer_restart_needed(), "the renderer would change");

        state.update(
            Message::Toggle(HARDWARE_ACCELERATION, true),
            &mut Vec::new(),
            &mut Vec::new(),
        );
        // Back to the running value (the first write is still in flight: the switch is refused).
        assert!(state.renderer_restart_needed());
    }

    #[test]
    fn other_switches_never_ask_for_a_restart() {
        let mut state = loaded(
            false,
            None,
            host(Ok(AutostartState::Disabled), true, &[], &[]),
        );
        for setting in [START_MINIMISED, MINIMISE_TO_TRAY, SPELL_CHECK] {
            state.update(
                Message::Toggle(setting, !setting.default),
                &mut Vec::new(),
                &mut Vec::new(),
            );
        }
        assert!(!state.renderer_restart_needed());
    }

    #[test]
    fn nothing_is_asked_before_the_host_tells_the_running_renderer() {
        let state = State::new();
        assert!(!state.renderer_restart_needed());
    }

    #[test]
    fn restart_now_asks_the_app_to_restart() {
        let mut state = State::new();
        let mut intents = Vec::new();
        state.update(Message::RestartNow, &mut Vec::new(), &mut intents);
        assert_eq!(intents, [Intent::RestartApp]);
    }

    #[test]
    fn restart_note_shows_after_a_saved_proxy() {
        let mut state = with_proxy(None);
        let outbox = save_typed(&mut state, "http://proxy.example.org:8080");
        let (request, _, _, _) = only_set(&outbox);
        assert!(!state.proxy.saved, "not saved before the core answers");

        state.on_event(&done(request));

        assert!(state.proxy.saved);
        assert!(state.proxy.write.is_none());
        assert_eq!(
            state.proxy.stored.as_deref(),
            Some("http://proxy.example.org:8080")
        );
    }

    #[test]
    fn restart_note_hidden_after_a_refused_save() {
        let mut state = with_proxy(None);
        let outbox = save_typed(&mut state, "http://proxy.example.org:8080");
        let (request, _, _, _) = only_set(&outbox);

        state.on_event(&refused(request));

        assert!(!state.proxy.saved);
        assert!(state.save_failed);
        assert_eq!(
            state.proxy.draft, "http://proxy.example.org:8080",
            "the text is kept"
        );
    }

    #[test]
    fn restart_note_cleared_by_the_next_load() {
        let mut state = with_proxy(None);
        let outbox = save_typed(&mut state, "http://proxy.example.org:8080");
        let (request, _, _, _) = only_set(&outbox);
        state.on_event(&done(request));

        state.load(&mut Vec::new(), &mut Vec::new());

        assert!(!state.proxy.saved);
    }

    #[test]
    fn stored_proxy_keeps_only_non_empty_strings() {
        assert_eq!(
            stored_proxy(Some(&json!("http://proxy.example.org"))),
            Some("http://proxy.example.org".to_owned())
        );
        assert_eq!(stored_proxy(Some(&json!(""))), None);
        assert_eq!(stored_proxy(Some(&json!(3))), None);
        assert_eq!(stored_proxy(None), None);
    }
}
