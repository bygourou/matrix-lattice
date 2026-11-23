//! User settings tab "Labs" (F10b): the developer group of element-web's labs, and the dehydrated
//! devices (F67d). "Developer mode" is an account setting, synced with Element; "Show hidden events
//! in timeline" and "Dehydrated devices" are device settings. The dehydrated devices switch takes
//! effect at the next recovery key entry, so the tab shows the last state the core reported under
//! it (`CryptoEvt::Dehydration`), if any.
//!
//! The same rules as the Preferences tab: the stored values are read each time the tab is
//! selected; a change is optimistic, the switch shows the new value at once and the write is kept
//! until the core answers it; a refused write shows the stored value again and the error line.
//! One write per switch is in flight, and a switch whose value is not read yet is disabled.

use iced::Element;
use iced::widget::column;
use lattice_core::api::crypto::{CryptoEvt, DehydrationState};
use lattice_core::api::settings::{
    BoolSetting, DEHYDRATED_DEVICES, DEVELOPER_MODE, SHOW_HIDDEN_EVENTS, SettingLevel, SettingsCmd,
    SettingsEvt,
};
use lattice_core::api::{Command, Event, RequestId};
use serde_json::json;

use super::{heading, line};
use crate::t;
use crate::theme::{self, Tokens};
use crate::widgets::toggle;

/// The dehydrated devices switch: the core's device key (`DEHYDRATED_DEVICES`, a plain key in the
/// core), off while absent.
pub const DEHYDRATED_DEVICE: BoolSetting = BoolSetting {
    key: DEHYDRATED_DEVICES,
    default: false,
};

/// Tab state.
#[derive(Debug)]
pub struct State {
    /// The switches, in Element's order, then the dehydrated devices.
    items: Vec<Item>,
    /// Whether the core refused a read: shows the error line.
    load_failed: bool,
    /// Whether the core refused a write: shows the error line.
    save_failed: bool,
    /// The last state the core reported for the dehydrated device. `None` until the core reports one
    /// during this dialog.
    dehydration: Option<DehydrationState>,
}

/// One switch: where its value is stored, what the core answered, and what is in flight.
#[derive(Debug)]
struct Item {
    /// The setting the switch changes.
    setting: BoolSetting,
    /// The level the setting is stored at.
    level: SettingLevel,
    /// The stored value, `None` until its read answers.
    stored: Option<bool>,
    /// The read sent and not answered yet.
    read: Option<RequestId>,
    /// The write sent and not answered yet, with the value it sets.
    write: Option<(RequestId, bool)>,
}

impl Item {
    /// Whether an event about `key` at `level` is about this switch.
    fn is(&self, key: &str, level: &SettingLevel) -> bool {
        self.setting.key == key && self.level == *level
    }

    /// The shown value: the value of the write in flight, else the stored value.
    fn shown(&self) -> bool {
        match self.write {
            Some((_, on)) => on,
            None => self.stored.unwrap_or(self.setting.default),
        }
    }
}

/// Tab messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// Turns a switch on or off.
    Toggle(BoolSetting, bool),
}

impl Default for State {
    fn default() -> Self {
        Self::new()
    }
}

impl State {
    /// A tab with nothing read yet.
    pub fn new() -> Self {
        Self {
            items: vec![
                Item {
                    setting: DEVELOPER_MODE,
                    level: SettingLevel::Account,
                    stored: None,
                    read: None,
                    write: None,
                },
                Item {
                    setting: SHOW_HIDDEN_EVENTS,
                    level: SettingLevel::Device,
                    stored: None,
                    read: None,
                    write: None,
                },
                Item {
                    setting: DEHYDRATED_DEVICE,
                    level: SettingLevel::Device,
                    stored: None,
                    read: None,
                    write: None,
                },
            ],
            load_failed: false,
            save_failed: false,
            dehydration: None,
        }
    }

    /// Queues the reads of every switch. A stored value is kept while a write is in flight: the
    /// write's answer decides what it becomes.
    pub fn load(&mut self, outbox: &mut Vec<Command>) {
        self.load_failed = false;
        self.save_failed = false;
        for item in &mut self.items {
            let request = RequestId::next();
            if item.write.is_none() {
                item.stored = None;
            }
            item.read = Some(request);
            outbox.push(Command::Settings(SettingsCmd::Get {
                request,
                key: item.setting.key.to_owned(),
                level: item.level.clone(),
            }));
        }
    }

    /// Applies a core event: the answers to the reads, the changes of the switches, the outcome of
    /// the writes, and the state of the dehydrated device. Other keys, other levels and other
    /// requests are ignored.
    pub fn on_event(&mut self, event: &Event) {
        match event {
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
                }
            }
            Event::Settings(SettingsEvt::Changed { key, level, value }) => {
                if let Some(item) = self.items.iter_mut().find(|item| item.is(key, level)) {
                    item.stored = Some(item.setting.read(value.as_ref()));
                }
            }
            Event::Settings(SettingsEvt::Done { request }) => {
                for item in &mut self.items {
                    if item.write.is_some_and(|(pending, _)| pending == *request) {
                        item.write = None;
                    }
                }
            }
            Event::Error {
                request: Some(request),
                ..
            } => self.on_error(*request),
            Event::Crypto(CryptoEvt::Dehydration { state }) => {
                self.dehydration = Some(state.clone());
            }
            _ => {}
        }
    }

    /// A refused read disables the switch and shows the error; a refused write shows the stored
    /// value again and the error.
    fn on_error(&mut self, request: RequestId) {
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
        if let Some(item) = self
            .items
            .iter_mut()
            .find(|item| item.write.is_some_and(|(pending, _)| pending == request))
        {
            item.write = None;
            self.save_failed = true;
        }
    }

    /// Handles a message, queuing commands in `outbox`.
    pub fn update(&mut self, message: Message, outbox: &mut Vec<Command>) {
        match message {
            Message::Toggle(setting, on) => self.toggle(setting, on, outbox),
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
            level: item.level.clone(),
            value: json!(on),
        }));
    }

    /// Renders the tab: the group heading, the switches, and the error lines.
    pub fn view(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let mut content: Vec<Element<'_, Message>> = vec![heading(&tokens, t!("w11-labs-group"))];
        if self.load_failed {
            content.push(line(
                &tokens,
                tokens.colors.text_critical_primary,
                t!("w11-labs-load-failed"),
            ));
        }
        content.extend(self.items.iter().map(|item| {
            if item.setting == DEHYDRATED_DEVICE {
                dehydrated_devices(item, self.dehydration.as_ref(), &tokens)
            } else {
                switch(item)
            }
        }));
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

/// The switch of `item`. Disabled until its value is read, and while its write is in flight.
fn switch(item: &Item) -> Element<'_, Message> {
    let setting = item.setting;
    let on_toggle = (item.stored.is_some() && item.write.is_none())
        .then_some(move |on: bool| Message::Toggle(setting, on));
    let label = if setting == DEVELOPER_MODE {
        t!("w11-labs-developer-mode")
    } else if setting == DEHYDRATED_DEVICE {
        t!("w11-labs-dehydrated-devices")
    } else {
        t!("w11-labs-show-hidden-events")
    };
    toggle::toggle(label, item.shown(), on_toggle)
}

/// The dehydrated devices switch, with what it does and the last state the core reported. A failed
/// start or stop is the one state shown in the error colour: an unsupported server is not an error.
fn dehydrated_devices<'a>(
    item: &'a Item,
    state: Option<&DehydrationState>,
    tokens: &Tokens,
) -> Element<'a, Message> {
    let mut lines: Vec<Element<'a, Message>> = vec![
        switch(item),
        line(
            tokens,
            tokens.colors.text_secondary,
            t!("w11-labs-dehydrated-hint"),
        ),
    ];
    if let Some(state) = state {
        let color = match state {
            DehydrationState::Failed => tokens.colors.text_critical_primary,
            _ => tokens.colors.text_secondary,
        };
        lines.push(line(tokens, color, dehydration_text(state)));
    }
    column(lines).spacing(tokens.space.x2).into()
}

/// The status line of a dehydrated device state.
fn dehydration_text(state: &DehydrationState) -> String {
    match state {
        DehydrationState::Started { .. } => t!("w11-labs-dehydrated-started"),
        DehydrationState::Stopped => t!("w11-labs-dehydrated-stopped"),
        DehydrationState::Unsupported => t!("w11-labs-dehydrated-unsupported"),
        DehydrationState::Failed => t!("w11-labs-dehydrated-failed"),
    }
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
    fn only_set(outbox: &[Command]) -> (RequestId, String, SettingLevel, serde_json::Value) {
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

    /// A state with both reads answered: `developer` and `hidden` are the stored values, `None`
    /// for absent. The dehydrated devices switch is stored off.
    fn loaded(developer: Option<bool>, hidden: Option<bool>) -> State {
        loaded_all(developer, hidden, Some(false))
    }

    /// A state with every read answered: `dehydrated` is the stored value of the dehydrated
    /// devices switch, the others as in [`loaded`].
    fn loaded_all(
        developer: Option<bool>,
        hidden: Option<bool>,
        dehydrated: Option<bool>,
    ) -> State {
        let mut state = State::new();
        let mut outbox = Vec::new();
        state.load(&mut outbox);
        for (request, key, level) in gets(&outbox) {
            let value = if key == DEVELOPER_MODE.key {
                developer
            } else if key == DEHYDRATED_DEVICE.key {
                dehydrated
            } else {
                hidden
            };
            state.on_event(&Event::Settings(SettingsEvt::Value {
                request,
                key,
                level,
                value: value.map(|on| json!(on)),
            }));
        }
        state
    }

    /// The write answers of the core: the change, then its outcome.
    fn changed(key: &str, level: SettingLevel, on: bool) -> Event {
        Event::Settings(SettingsEvt::Changed {
            key: key.to_owned(),
            level,
            value: Some(json!(on)),
        })
    }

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
    fn labs_load_gets_every_switch() {
        let mut state = State::new();
        let mut outbox = Vec::new();

        state.load(&mut outbox);

        let reads: Vec<(String, SettingLevel)> = gets(&outbox)
            .into_iter()
            .map(|(_, key, level)| (key, level))
            .collect();
        assert_eq!(
            reads,
            [
                (DEVELOPER_MODE.key.to_owned(), SettingLevel::Account),
                (SHOW_HIDDEN_EVENTS.key.to_owned(), SettingLevel::Device),
                (DEHYDRATED_DEVICE.key.to_owned(), SettingLevel::Device),
            ]
        );
        assert_eq!(outbox.len(), 3, "{outbox:?}");
    }

    #[test]
    fn labs_dehydrated_switch_reads_the_device_setting_on_open() {
        let state = loaded_all(Some(false), Some(false), Some(true));

        assert!(state.items[2].shown(), "the stored value");
        assert_eq!(state.items[2].level, SettingLevel::Device);
        assert_eq!(state.dehydration, None, "no state reported yet");
    }

    #[test]
    fn labs_dehydrated_toggle_sends_the_device_setting() {
        let mut state = loaded_all(Some(false), Some(false), Some(false));
        let mut outbox = Vec::new();

        state.update(Message::Toggle(DEHYDRATED_DEVICE, true), &mut outbox);

        let (_, key, level, value) = only_set(&outbox);
        assert_eq!(key, DEHYDRATED_DEVICE.key);
        assert_eq!(level, SettingLevel::Device);
        assert_eq!(value, json!(true));
        assert!(state.items[2].shown(), "optimistic");
    }

    #[test]
    fn labs_dehydrated_toggle_off_sends_false_and_nothing_else() {
        let mut state = loaded_all(Some(true), Some(true), Some(true));
        let mut outbox = Vec::new();

        state.update(Message::Toggle(DEHYDRATED_DEVICE, false), &mut outbox);

        let (_, key, level, value) = only_set(&outbox);
        assert_eq!(key, DEHYDRATED_DEVICE.key);
        assert_eq!(level, SettingLevel::Device);
        assert_eq!(value, json!(false));
        // The other switches are untouched: no write of theirs, and their values stay.
        assert!(state.items[0].write.is_none());
        assert!(state.items[1].write.is_none());
        assert!(state.items[0].shown());
        assert!(state.items[1].shown());
    }

    #[test]
    fn labs_dehydration_state_is_kept_as_the_core_reports_it() {
        let mut state = loaded_all(Some(false), Some(false), Some(true));
        let started = DehydrationState::Started {
            device_id: Some("DEHYDRATED".to_owned()),
        };

        state.on_event(&Event::Crypto(CryptoEvt::Dehydration {
            state: started.clone(),
        }));
        assert_eq!(state.dehydration, Some(started));

        state.on_event(&Event::Crypto(CryptoEvt::Dehydration {
            state: DehydrationState::Unsupported,
        }));
        assert_eq!(state.dehydration, Some(DehydrationState::Unsupported));

        state.on_event(&Event::Crypto(CryptoEvt::Dehydration {
            state: DehydrationState::Failed,
        }));
        assert_eq!(state.dehydration, Some(DehydrationState::Failed));

        state.on_event(&Event::Crypto(CryptoEvt::Dehydration {
            state: DehydrationState::Stopped,
        }));
        assert_eq!(state.dehydration, Some(DehydrationState::Stopped));
    }

    #[test]
    fn labs_dehydration_text_per_state() {
        assert_eq!(
            dehydration_text(&DehydrationState::Started { device_id: None }),
            t!("w11-labs-dehydrated-started")
        );
        assert_eq!(
            dehydration_text(&DehydrationState::Stopped),
            t!("w11-labs-dehydrated-stopped")
        );
        assert_eq!(
            dehydration_text(&DehydrationState::Unsupported),
            t!("w11-labs-dehydrated-unsupported")
        );
        assert_eq!(
            dehydration_text(&DehydrationState::Failed),
            t!("w11-labs-dehydrated-failed")
        );
        let texts = [
            DehydrationState::Started { device_id: None },
            DehydrationState::Stopped,
            DehydrationState::Unsupported,
            DehydrationState::Failed,
        ]
        .map(|state| dehydration_text(&state));
        for (i, text) in texts.iter().enumerate() {
            assert!(!text.is_empty());
            assert!(!texts[..i].contains(text), "two states share {text:?}");
        }
    }

    #[test]
    fn labs_dehydration_state_survives_a_reload() {
        let mut state = loaded_all(Some(false), Some(false), Some(true));
        state.on_event(&Event::Crypto(CryptoEvt::Dehydration {
            state: DehydrationState::Unsupported,
        }));
        let mut outbox = Vec::new();

        state.load(&mut outbox);

        assert_eq!(state.dehydration, Some(DehydrationState::Unsupported));
    }

    #[test]
    fn labs_toggle_sets_right_level() {
        let mut state = loaded(Some(false), Some(false));
        let mut outbox = Vec::new();

        state.update(Message::Toggle(DEVELOPER_MODE, true), &mut outbox);
        let (_, key, level, value) = only_set(&outbox);
        assert_eq!(key, DEVELOPER_MODE.key);
        assert_eq!(level, SettingLevel::Account);
        assert_eq!(value, json!(true));
        assert!(state.items[0].shown(), "optimistic");

        outbox.clear();
        state.update(Message::Toggle(SHOW_HIDDEN_EVENTS, true), &mut outbox);
        let (_, key, level, value) = only_set(&outbox);
        assert_eq!(key, SHOW_HIDDEN_EVENTS.key);
        assert_eq!(level, SettingLevel::Device);
        assert_eq!(value, json!(true));
    }

    #[test]
    fn labs_refused_set_reverts() {
        let mut state = loaded(Some(false), Some(false));
        let mut outbox = Vec::new();
        state.update(Message::Toggle(SHOW_HIDDEN_EVENTS, true), &mut outbox);
        let (request, _, _, _) = only_set(&outbox);

        state.on_event(&refused(request));

        assert!(!state.items[1].shown(), "back to the stored value");
        assert!(state.items[1].write.is_none());
        assert!(state.save_failed);
    }

    #[test]
    fn labs_ignores_other_keys() {
        let mut state = loaded(Some(false), Some(false));

        // Another account setting, and this key at another level, change nothing.
        state.on_event(&Event::Settings(SettingsEvt::Changed {
            key: "ctrlFForSearch".to_owned(),
            level: SettingLevel::Account,
            value: Some(json!(true)),
        }));
        state.on_event(&changed(DEVELOPER_MODE.key, SettingLevel::Device, true));
        state.on_event(&changed(
            SHOW_HIDDEN_EVENTS.key,
            SettingLevel::Account,
            true,
        ));
        assert!(!state.items[0].shown());
        assert!(!state.items[1].shown());

        // A read answer for another request is ignored too.
        let stranger = RequestId::next();
        state.on_event(&Event::Settings(SettingsEvt::Value {
            request: stranger,
            key: DEVELOPER_MODE.key.to_owned(),
            level: SettingLevel::Account,
            value: Some(json!(true)),
        }));
        assert!(!state.items[0].shown());

        // A change of a key that is not a Labs switch is not a switch of this tab.
        state.on_event(&Event::Settings(SettingsEvt::Changed {
            key: "showRedactions".to_owned(),
            level: SettingLevel::Account,
            value: Some(json!(false)),
        }));
        assert!(!state.items[0].shown());
        assert!(!state.items[1].shown());
    }

    #[test]
    fn labs_changed_during_write_keeps_the_write_value_until_done() {
        let mut state = loaded(Some(false), Some(false));
        let mut outbox = Vec::new();
        state.update(Message::Toggle(SHOW_HIDDEN_EVENTS, true), &mut outbox);
        let (request, _, _, _) = only_set(&outbox);

        // The core says the stored value changed, to something else than the write: the switch
        // keeps showing the write's value while it is in flight.
        state.on_event(&changed(
            SHOW_HIDDEN_EVENTS.key,
            SettingLevel::Device,
            false,
        ));
        assert!(state.items[1].shown(), "the write's value");
        assert_eq!(state.items[1].stored, Some(false));

        // Done ends the write: the switch shows the stored value.
        state.on_event(&done(request));
        assert!(state.items[1].write.is_none());
        assert!(!state.items[1].shown(), "the stored value");
    }

    #[test]
    fn labs_done_clears_the_write() {
        let mut state = loaded(Some(false), Some(false));
        let mut outbox = Vec::new();
        state.update(Message::Toggle(DEVELOPER_MODE, true), &mut outbox);
        let (request, _, _, _) = only_set(&outbox);

        state.on_event(&changed(DEVELOPER_MODE.key, SettingLevel::Account, true));
        state.on_event(&done(request));
        assert!(state.items[0].write.is_none());
        assert_eq!(state.items[0].stored, Some(true));

        // The switch takes a new write once the first one is answered.
        outbox.clear();
        state.update(Message::Toggle(DEVELOPER_MODE, false), &mut outbox);
        let (_, _, _, value) = only_set(&outbox);
        assert_eq!(value, json!(false));
    }

    #[test]
    fn labs_read_error_disables_the_switch() {
        let mut state = State::new();
        let mut outbox = Vec::new();
        state.load(&mut outbox);
        let reads = gets(&outbox);
        let (developer_request, _, _) = reads[0].clone();
        let (hidden_request, _, _) = reads[1].clone();
        state.on_event(&Event::Settings(SettingsEvt::Value {
            request: developer_request,
            key: DEVELOPER_MODE.key.to_owned(),
            level: SettingLevel::Account,
            value: Some(json!(true)),
        }));

        state.on_event(&Event::Error {
            area: Area::Settings,
            request: Some(hidden_request),
            kind: ErrorKind::Network,
        });

        assert!(state.load_failed);
        assert_eq!(state.items[1].stored, None);
        assert!(
            state.items[0].stored.is_some(),
            "the other switch still works"
        );
        outbox.clear();
        state.update(Message::Toggle(SHOW_HIDDEN_EVENTS, true), &mut outbox);
        assert!(outbox.is_empty(), "{outbox:?}");
    }

    #[test]
    fn labs_toggle_is_noop_while_a_write_is_in_flight() {
        let mut state = loaded(Some(false), Some(false));
        let mut outbox = Vec::new();
        state.update(Message::Toggle(SHOW_HIDDEN_EVENTS, true), &mut outbox);
        assert_eq!(outbox.len(), 1);

        outbox.clear();
        state.update(Message::Toggle(SHOW_HIDDEN_EVENTS, false), &mut outbox);

        assert!(outbox.is_empty(), "{outbox:?}");
        assert!(state.items[1].shown(), "still the write's value");
    }

    #[test]
    fn labs_toggle_is_noop_before_the_read_answers() {
        let mut state = State::new();
        let mut outbox = Vec::new();
        state.load(&mut outbox);
        outbox.clear();

        state.update(Message::Toggle(DEVELOPER_MODE, true), &mut outbox);

        assert!(outbox.is_empty(), "{outbox:?}");
        assert!(state.items[0].write.is_none());
    }

    #[test]
    fn labs_stale_value_is_ignored() {
        let mut state = State::new();
        let mut outbox = Vec::new();
        state.load(&mut outbox);
        let (old, _, _) = gets(&outbox)[0].clone();
        outbox.clear();
        state.load(&mut outbox);
        let (current, _, _) = gets(&outbox)[0].clone();

        state.on_event(&Event::Settings(SettingsEvt::Value {
            request: old,
            key: DEVELOPER_MODE.key.to_owned(),
            level: SettingLevel::Account,
            value: Some(json!(true)),
        }));
        assert_eq!(state.items[0].stored, None, "the old read is not awaited");

        state.on_event(&Event::Settings(SettingsEvt::Value {
            request: current,
            key: DEVELOPER_MODE.key.to_owned(),
            level: SettingLevel::Account,
            value: Some(json!(false)),
        }));
        assert_eq!(state.items[0].stored, Some(false));
    }

    #[test]
    fn labs_refused_write_after_a_reload_shows_the_stored_value() {
        let mut state = loaded(Some(false), Some(false));
        let mut outbox = Vec::new();
        state.update(Message::Toggle(SHOW_HIDDEN_EVENTS, true), &mut outbox);
        let (write, _, _, _) = only_set(&outbox);

        // The tab is reloaded while the write is in flight: the stored value is kept.
        outbox.clear();
        state.load(&mut outbox);
        let reads = gets(&outbox);
        assert_eq!(state.items[1].stored, Some(false));
        assert!(state.items[1].shown(), "the write's value still shows");

        state.on_event(&refused(write));
        assert!(!state.items[1].shown(), "back to the stored value");
        assert!(state.save_failed);

        // The reload answers with what the core stores now.
        let (hidden_read, _, _) = reads[1].clone();
        state.on_event(&Event::Settings(SettingsEvt::Value {
            request: hidden_read,
            key: SHOW_HIDDEN_EVENTS.key.to_owned(),
            level: SettingLevel::Device,
            value: Some(json!(true)),
        }));
        assert!(state.items[1].shown());
    }
}
