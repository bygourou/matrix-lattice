//! User settings tab "Voice & Video" (F40b): the microphone, the speaker and the camera this device
//! uses, stored as device settings (absent or empty means the system default). The devices are
//! listed by the host, which asks the OS: the tab asks with [`Intent::ListMediaDevices`] and the app
//! answers with [`Message::Listed`]. Each kind is one dropdown; "Refresh" lists them again.
//!
//! The same rules as the Desktop tab: the stored values are read each time the tab is selected; a
//! choice is optimistic, the dropdown shows it at once and the write is kept until the core answers
//! it; a refused write shows the stored value again and the error line. One write per row is in
//! flight, and a row whose value is not read yet takes no choice.
//!
//! No level meter and no camera preview: both need live streams, which come with the call stack.

use std::fmt;

use iced::Element;
use iced::widget::column;
use lattice_core::api::settings::{
    AUDIO_INPUT_DEVICE, AUDIO_OUTPUT_DEVICE, SettingLevel, SettingsCmd, SettingsEvt,
    VIDEO_INPUT_DEVICE,
};
use lattice_core::api::{Command, Event, RequestId};
use serde_json::{Value, json};

use super::{Intent, heading, line, loading};
use crate::host::{MediaDevice, MediaKind, MediaList};
use crate::t;
use crate::theme;
use crate::widgets::{button, dropdown};

/// Tab state.
#[derive(Debug)]
pub struct State {
    /// The microphone, the speaker and the camera, in this order.
    rows: Vec<Row>,
    /// Whether the core refused a read: shows the error line.
    load_failed: bool,
    /// The generation of the latest listing asked for: a listing answer of an older generation
    /// is stale and ignored.
    listing: u64,
}

/// One dropdown: where its device is stored, what the core answered, and what is in flight.
#[derive(Debug)]
struct Row {
    /// The kind of device the row chooses.
    kind: MediaKind,
    /// The device setting that stores the choice.
    key: &'static str,
    /// The stored device ID, `""` for the system default; `None` until its read answers.
    stored: Option<String>,
    /// The read sent and not answered yet.
    read: Option<RequestId>,
    /// The write sent and not answered yet, with the device ID it sets.
    write: Option<(RequestId, String)>,
    /// Whether the core refused the write: shows the error line.
    write_failed: bool,
    /// The devices of the kind as the host listed them; `None` until the host answers.
    devices: Option<MediaList>,
}

impl Row {
    fn new(kind: MediaKind) -> Self {
        Self {
            kind,
            key: key_of(kind),
            stored: None,
            read: None,
            write: None,
            write_failed: false,
            devices: None,
        }
    }

    /// Whether an event about `key` at `level` is about this row.
    fn is(&self, key: &str, level: &SettingLevel) -> bool {
        self.key == key && *level == SettingLevel::Device
    }

    /// The shown device ID: the one of the write in flight, else the stored one. `None` when
    /// neither is known.
    fn shown(&self) -> Option<&str> {
        match &self.write {
            Some((_, id)) => Some(id.as_str()),
            None => self.stored.as_deref(),
        }
    }
}

/// One entry of a dropdown: the device ID it chooses (`""` for the system default) and its label.
/// Two entries are the same when their IDs are.
#[derive(Debug, Clone)]
struct Choice {
    id: String,
    label: String,
}

impl PartialEq for Choice {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl fmt::Display for Choice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label)
    }
}

/// Tab messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// The host's answer to the listing: the devices of each kind.
    Listed {
        /// The generation of the listing asked for. Ignored unless it is the latest one.
        generation: u64,
        /// The audio inputs.
        microphones: MediaList,
        /// The audio outputs.
        speakers: MediaList,
        /// The video inputs.
        cameras: MediaList,
    },
    /// Chooses the device of a kind; `""` is the system default.
    Choose(MediaKind, String),
    /// Lists the devices again. Answered by [`Message::Listed`].
    Refresh,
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

/// The device setting that stores the choice of `kind`.
fn key_of(kind: MediaKind) -> &'static str {
    match kind {
        MediaKind::Microphone => AUDIO_INPUT_DEVICE,
        MediaKind::Speaker => AUDIO_OUTPUT_DEVICE,
        MediaKind::Camera => VIDEO_INPUT_DEVICE,
    }
}

/// The device ID a stored value names: the string, or `""` (the default) when the value is absent
/// or is not a string.
fn stored_id(value: Option<&Value>) -> String {
    value.and_then(Value::as_str).unwrap_or("").to_owned()
}

/// The label of the row of `kind`.
fn label(kind: MediaKind) -> String {
    match kind {
        MediaKind::Microphone => t!("w11-voice-microphone"),
        MediaKind::Speaker => t!("w11-voice-speaker"),
        MediaKind::Camera => t!("w11-voice-camera"),
    }
}

/// The entries of a dropdown: the system default, then each device, then the stored device when
/// it is not listed (so the stored choice stays visible). `stored` is `""` for the default.
fn choices(devices: &[MediaDevice], stored: &str) -> Vec<Choice> {
    let mut options = vec![Choice {
        id: String::new(),
        label: t!("w11-voice-default"),
    }];
    options.extend(devices.iter().map(|device| Choice {
        id: device.id.clone(),
        label: device.name.clone(),
    }));
    if !stored.is_empty() && !devices.iter().any(|device| device.id == stored) {
        options.push(Choice {
            id: stored.to_owned(),
            label: t!("w11-voice-unavailable"),
        });
    }
    options
}

impl State {
    /// A tab with nothing read yet.
    pub fn new() -> Self {
        Self {
            rows: [MediaKind::Microphone, MediaKind::Speaker, MediaKind::Camera]
                .into_iter()
                .map(Row::new)
                .collect(),
            load_failed: false,
            listing: 0,
        }
    }

    /// Asks the host for the devices, as a new listing generation.
    fn list(&mut self, intents: &mut Vec<Intent>) {
        self.listing += 1;
        intents.push(Intent::ListMediaDevices(self.listing));
    }

    /// The row of `kind`.
    fn row_mut(&mut self, kind: MediaKind) -> Option<&mut Row> {
        self.rows.iter_mut().find(|row| row.kind == kind)
    }

    /// Queues the reads of the three devices settings, and asks the host for the devices. A stored
    /// value is kept while a write is in flight: the write's answer decides what it becomes.
    pub fn load(&mut self, outbox: &mut Vec<Command>, intents: &mut Vec<Intent>) {
        self.load_failed = false;
        for row in &mut self.rows {
            let request = RequestId::next();
            if row.write.is_none() {
                row.stored = None;
            }
            row.write_failed = false;
            row.read = Some(request);
            outbox.push(get(request, row.key));
        }
        self.list(intents);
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
            }) => {
                if let Some(row) = self
                    .rows
                    .iter_mut()
                    .find(|row| row.read == Some(*request) && row.is(key, level))
                {
                    row.read = None;
                    // A read answered while a write is in flight is older than the write: the
                    // write's Changed event decides the stored value.
                    if row.write.is_none() {
                        row.stored = Some(stored_id(value.as_ref()));
                    }
                }
            }
            Event::Settings(SettingsEvt::Changed { key, level, value }) => {
                // A read still unanswered was sent before this change: its answer would be stale.
                if let Some(row) = self.rows.iter_mut().find(|row| row.is(key, level)) {
                    row.read = None;
                    row.stored = Some(stored_id(value.as_ref()));
                }
            }
            Event::Settings(SettingsEvt::Done { request }) => {
                for row in &mut self.rows {
                    if row
                        .write
                        .as_ref()
                        .is_some_and(|(pending, _)| pending == request)
                    {
                        row.write = None;
                    }
                }
            }
            Event::Error {
                request: Some(request),
                ..
            } => self.on_error(*request),
            _ => {}
        }
    }

    /// A refused read leaves the row without a stored value (its choice is not taken) and shows
    /// the error; a refused write shows the stored value again and the error.
    fn on_error(&mut self, request: RequestId) {
        if let Some(row) = self.rows.iter_mut().find(|row| row.read == Some(request)) {
            row.read = None;
            if row.write.is_none() {
                row.stored = None;
            }
            self.load_failed = true;
            return;
        }
        if let Some(row) = self.rows.iter_mut().find(|row| {
            row.write
                .as_ref()
                .is_some_and(|(pending, _)| *pending == request)
        }) {
            row.write = None;
            row.write_failed = true;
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
            Message::Listed {
                generation,
                microphones,
                speakers,
                cameras,
            } => {
                if generation != self.listing {
                    return;
                }
                for (kind, list) in [
                    (MediaKind::Microphone, microphones),
                    (MediaKind::Speaker, speakers),
                    (MediaKind::Camera, cameras),
                ] {
                    if let Some(row) = self.row_mut(kind) {
                        row.devices = Some(list);
                    }
                }
            }
            Message::Choose(kind, id) => self.choose(kind, id, outbox),
            Message::Refresh => self.list(intents),
        }
    }

    /// Shows the choice at once and queues its write. A row not read yet, with a write in flight,
    /// or one that changes nothing, queues nothing.
    fn choose(&mut self, kind: MediaKind, id: String, outbox: &mut Vec<Command>) {
        let Some(row) = self.row_mut(kind) else {
            return;
        };
        if row.stored.is_none() || row.write.is_some() || row.shown() == Some(id.as_str()) {
            return;
        }
        row.write_failed = false;
        let request = RequestId::next();
        outbox.push(Command::Settings(SettingsCmd::Set {
            request,
            key: row.key.to_owned(),
            level: SettingLevel::Device,
            value: json!(id),
        }));
        row.write = Some((request, id));
    }

    /// Renders the tab: the group heading, one row per kind, the refresh button.
    pub fn view(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let mut content: Vec<Element<'_, Message>> = vec![heading(&tokens, t!("w11-voice-group"))];
        // The build cannot list devices for any kind at once: its line is shown once, here.
        if self
            .rows
            .iter()
            .any(|row| row.devices == Some(MediaList::Unsupported))
        {
            content.push(line(
                &tokens,
                tokens.colors.text_secondary,
                t!("w11-voice-unsupported"),
            ));
        }
        if self.load_failed {
            content.push(line(
                &tokens,
                tokens.colors.text_critical_primary,
                t!("w11-voice-load-failed"),
            ));
        }
        for row in &self.rows {
            content.push(row_view(row, &tokens));
        }
        content.push(button::labelled(
            button::secondary(&t!("w11-voice-refresh"), Some(Message::Refresh)),
            &t!("w11-voice-refresh"),
        ));
        column(content).spacing(tokens.space.x4).into()
    }
}

/// The view of one row: its heading, what the host answered, the dropdown when there are devices
/// to choose from, and the error line of a refused write.
fn row_view<'a>(row: &'a Row, tokens: &theme::Tokens) -> Element<'a, Message> {
    let mut items: Vec<Element<'a, Message>> = vec![heading(tokens, label(row.kind))];
    match &row.devices {
        None => items.push(loading(tokens, t!("w11-voice-looking"))),
        // The build's line is shown once, at the top of the tab.
        Some(MediaList::Unsupported) => {}
        Some(MediaList::Failed(_)) => items.push(line(
            tokens,
            tokens.colors.text_critical_primary,
            t!("w11-voice-failed"),
        )),
        Some(MediaList::Listed(devices)) => {
            if devices.is_empty() {
                items.push(line(
                    tokens,
                    tokens.colors.text_secondary,
                    t!("w11-voice-none"),
                ));
            }
            let shown = row.shown();
            let options = choices(devices, shown.unwrap_or(""));
            // The field has no label of its own: its placeholder is the row's heading, as the
            // appearance dropdown does, and it shows nothing until the stored value is read.
            let selected =
                shown.and_then(|shown| options.iter().find(|choice| choice.id == shown).cloned());
            let kind = row.kind;
            items.push(dropdown::dropdown(
                options,
                selected,
                &label(kind),
                move |choice: Choice| Message::Choose(kind, choice.id),
            ));
        }
    }
    if row.write_failed {
        items.push(line(
            tokens,
            tokens.colors.text_critical_primary,
            t!("w11-voice-save-failed"),
        ));
    }
    column(items).spacing(tokens.space.x2).into()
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

    fn device(id: &str, name: &str, is_default: bool) -> MediaDevice {
        MediaDevice {
            id: id.to_owned(),
            name: name.to_owned(),
            is_default,
        }
    }

    /// The shown device ID of `kind`.
    fn shown_of(state: &State, kind: MediaKind) -> Option<String> {
        state
            .rows
            .iter()
            .find(|row| row.kind == kind)
            .and_then(Row::shown)
            .map(str::to_owned)
    }

    /// A state with every read answered: the stored values by key (a key not given answers no
    /// value), and the host's lists given.
    fn loaded(
        stored: &[(&str, Value)],
        microphones: MediaList,
        speakers: MediaList,
        cameras: MediaList,
    ) -> State {
        let mut state = State::new();
        let mut outbox = Vec::new();
        let mut intents = Vec::new();
        state.load(&mut outbox, &mut intents);
        for (request, key, level) in gets(&outbox) {
            let value = stored
                .iter()
                .find(|(name, _)| *name == key)
                .map(|(_, value)| value.clone());
            state.on_event(&Event::Settings(SettingsEvt::Value {
                request,
                key,
                level,
                value,
            }));
        }
        state.update(
            Message::Listed {
                generation: listing_of(&intents),
                microphones,
                speakers,
                cameras,
            },
            &mut Vec::new(),
            &mut Vec::new(),
        );
        state
    }

    /// The generation of the listing asked for in `intents`.
    fn listing_of(intents: &[Intent]) -> u64 {
        intents
            .iter()
            .find_map(|intent| match intent {
                Intent::ListMediaDevices(generation) => Some(*generation),
                _ => None,
            })
            .expect("a listing asked for")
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

    fn mics() -> MediaList {
        MediaList::Listed(vec![
            device("mic-1", "Built-in microphone", true),
            device("mic-2", "USB headset", false),
        ])
    }

    #[test]
    fn load_queues_reads_and_lists_devices() {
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
                (AUDIO_INPUT_DEVICE.to_owned(), SettingLevel::Device),
                (AUDIO_OUTPUT_DEVICE.to_owned(), SettingLevel::Device),
                (VIDEO_INPUT_DEVICE.to_owned(), SettingLevel::Device),
            ]
        );
        assert_eq!(intents, [Intent::ListMediaDevices(1)]);
    }

    #[test]
    fn choose_writes_the_device_setting() {
        let mut state = loaded(
            &[(AUDIO_INPUT_DEVICE, json!("mic-1"))],
            mics(),
            MediaList::Listed(Vec::new()),
            MediaList::Listed(Vec::new()),
        );
        let mut outbox = Vec::new();

        state.update(
            Message::Choose(MediaKind::Microphone, "mic-2".to_owned()),
            &mut outbox,
            &mut Vec::new(),
        );

        let (_, key, level, value) = only_set(&outbox);
        assert_eq!(key, AUDIO_INPUT_DEVICE);
        assert_eq!(level, SettingLevel::Device);
        assert_eq!(value, json!("mic-2"));
        assert_eq!(
            shown_of(&state, MediaKind::Microphone).as_deref(),
            Some("mic-2"),
            "optimistic"
        );
    }

    #[test]
    fn choose_default_writes_empty() {
        let mut state = loaded(
            &[(AUDIO_INPUT_DEVICE, json!("mic-2"))],
            mics(),
            MediaList::Listed(Vec::new()),
            MediaList::Listed(Vec::new()),
        );
        let mut outbox = Vec::new();

        state.update(
            Message::Choose(MediaKind::Microphone, String::new()),
            &mut outbox,
            &mut Vec::new(),
        );

        let (_, key, _, value) = only_set(&outbox);
        assert_eq!(key, AUDIO_INPUT_DEVICE);
        assert_eq!(value, json!(""));
        assert_eq!(shown_of(&state, MediaKind::Microphone).as_deref(), Some(""));
    }

    #[test]
    fn refused_write_shows_the_stored_value() {
        let mut state = loaded(
            &[(AUDIO_INPUT_DEVICE, json!("mic-1"))],
            mics(),
            MediaList::Listed(Vec::new()),
            MediaList::Listed(Vec::new()),
        );
        let mut outbox = Vec::new();
        state.update(
            Message::Choose(MediaKind::Microphone, "mic-2".to_owned()),
            &mut outbox,
            &mut Vec::new(),
        );
        let (request, _, _, _) = only_set(&outbox);

        state.on_event(&refused(request));

        assert_eq!(
            shown_of(&state, MediaKind::Microphone).as_deref(),
            Some("mic-1"),
            "back to the stored value"
        );
        assert!(state.rows[0].write.is_none());
        assert!(state.rows[0].write_failed);
    }

    #[test]
    fn unlisted_stored_device_stays_an_option() {
        let listed = [device("cam-1", "Integrated camera", true)];

        let options = choices(&listed, "cam-gone");
        let ids: Vec<&str> = options.iter().map(|choice| choice.id.as_str()).collect();
        assert_eq!(ids, ["", "cam-1", "cam-gone"]);
        assert_eq!(options[2].label, t!("w11-voice-unavailable"));

        // The default and a listed device add no extra entry.
        assert_eq!(choices(&listed, "").len(), 2);
        assert_eq!(choices(&listed, "cam-1").len(), 2);
    }

    #[test]
    fn refresh_lists_again() {
        let mut state = State::new();
        let mut intents = Vec::new();

        state.update(Message::Refresh, &mut Vec::new(), &mut intents);

        assert_eq!(intents, [Intent::ListMediaDevices(1)]);
    }

    #[test]
    fn older_listing_is_ignored() {
        let mut state = State::new();
        let mut intents = Vec::new();
        state.load(&mut Vec::new(), &mut intents);
        state.update(Message::Refresh, &mut Vec::new(), &mut intents);
        let first = listing_of(&intents[..1]);
        let second = listing_of(&intents[1..]);
        assert_eq!((first, second), (1, 2));

        let newest = MediaList::Listed(vec![device("mic-2", "USB headset", false)]);
        let older = MediaList::Listed(vec![device("mic-1", "Built-in microphone", true)]);
        state.update(
            Message::Listed {
                generation: second,
                microphones: newest.clone(),
                speakers: MediaList::Listed(Vec::new()),
                cameras: MediaList::Listed(Vec::new()),
            },
            &mut Vec::new(),
            &mut Vec::new(),
        );
        state.update(
            Message::Listed {
                generation: first,
                microphones: older,
                speakers: MediaList::Listed(Vec::new()),
                cameras: MediaList::Listed(Vec::new()),
            },
            &mut Vec::new(),
            &mut Vec::new(),
        );

        assert_eq!(state.rows[0].devices, Some(newest));
    }

    #[test]
    fn read_answered_after_a_change_is_ignored() {
        let mut state = State::new();
        let mut outbox = Vec::new();
        state.load(&mut outbox, &mut Vec::new());
        let (read, _, _) = gets(&outbox)
            .into_iter()
            .find(|(_, key, _)| key == AUDIO_INPUT_DEVICE)
            .expect("a read of the microphone");

        state.on_event(&Event::Settings(SettingsEvt::Changed {
            key: AUDIO_INPUT_DEVICE.to_owned(),
            level: SettingLevel::Device,
            value: Some(json!("mic-2")),
        }));
        state.on_event(&Event::Settings(SettingsEvt::Value {
            request: read,
            key: AUDIO_INPUT_DEVICE.to_owned(),
            level: SettingLevel::Device,
            value: Some(json!("mic-1")),
        }));

        assert_eq!(
            shown_of(&state, MediaKind::Microphone).as_deref(),
            Some("mic-2")
        );
    }

    #[test]
    fn unsupported_shows_the_build_line() {
        let state = loaded(
            &[],
            MediaList::Unsupported,
            MediaList::Unsupported,
            MediaList::Unsupported,
        );

        assert!(
            state
                .rows
                .iter()
                .all(|row| row.devices == Some(MediaList::Unsupported))
        );
        // The row draws its line without a dropdown: the view builds.
        let _ = state.view();
    }

    #[test]
    fn choose_before_the_read_answers_queues_nothing() {
        let mut state = State::new();
        let mut outbox = Vec::new();
        state.load(&mut outbox, &mut Vec::new());

        state.update(
            Message::Choose(MediaKind::Microphone, "mic-2".to_owned()),
            &mut outbox,
            &mut Vec::new(),
        );

        assert!(
            !outbox
                .iter()
                .any(|command| matches!(command, Command::Settings(SettingsCmd::Set { .. })))
        );
    }

    #[test]
    fn done_clears_the_write_and_keeps_the_choice() {
        let mut state = loaded(
            &[(AUDIO_OUTPUT_DEVICE, json!("spk-1"))],
            MediaList::Listed(Vec::new()),
            MediaList::Listed(vec![device("spk-1", "Speakers", true)]),
            MediaList::Listed(Vec::new()),
        );
        let mut outbox = Vec::new();
        state.update(
            Message::Choose(MediaKind::Speaker, "spk-2".to_owned()),
            &mut outbox,
            &mut Vec::new(),
        );
        let (request, _, _, _) = only_set(&outbox);

        state.on_event(&Event::Settings(SettingsEvt::Changed {
            key: AUDIO_OUTPUT_DEVICE.to_owned(),
            level: SettingLevel::Device,
            value: Some(json!("spk-2")),
        }));
        state.on_event(&done(request));

        assert!(state.rows[1].write.is_none());
        assert_eq!(
            shown_of(&state, MediaKind::Speaker).as_deref(),
            Some("spk-2")
        );
    }
}
