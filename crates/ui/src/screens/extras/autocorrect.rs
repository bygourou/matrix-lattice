//! The Autocorrect mod (W10.12b): the composer text is checked with a LanguageTool server after
//! a short pause, the problems are underlined in the composer, and a click on one opens a popover
//! with its replacements, Ignore and Disable rule. Its settings page holds the server, the
//! language, the user name, the API key, the native spellcheck switch, the disabled rules and the
//! ignored matches.
//!
//! Nothing is sent while the feature is off: the parent gates [`State::composer_text`] and
//! [`State::feature_changed`]. The text is never logged: the core's text types print
//! `<redacted>`, and the messages of this module carry them.

use std::fmt;
use std::time::Duration;

use crate::theme::fonts::text;
use iced::widget::{column, row};
use iced::{Element, Length, Task};
use lattice_core::api::extras::{
    AUTOCORRECT_DEFAULT_LANGUAGE, AUTOCORRECT_DEFAULT_SERVER, AUTOCORRECT_MAX_CHARS,
    AUTOCORRECT_MIN_CHARS, AutocorrectKind, AutocorrectMatch, AutocorrectSettings, ComposerText,
    Secret, ServerUrl, Username,
};
use lattice_core::api::{Command, ErrorKind, ExtrasCmd, RequestId};

use crate::screens::composer::Message as ComposerMessage;
use crate::t;
use crate::theme::Tokens;
use crate::widgets::button;
use crate::widgets::composer::{Decoration, MAX_DECORATIONS, Severity, Stroke};
use crate::widgets::menu;
use crate::widgets::scroll;
use crate::widgets::text_field::text_field;
use crate::widgets::toggle::toggle;

/// The pause after the last change of a composer text, before its check is sent.
const DEBOUNCE: Duration = Duration::from_millis(500);

/// Decoration source of the matches in the composer (see
/// [`crate::screens::composer::State::set_external_decorations`]).
pub const SOURCE: &str = "w10.autocorrect";

/// The composer a check belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComposerSlot {
    /// The room composer.
    Room,
    /// The thread composer.
    Thread,
}

impl ComposerSlot {
    /// Both composers, for the resets.
    const ALL: [ComposerSlot; 2] = [ComposerSlot::Room, ComposerSlot::Thread];
}

/// The decorations of a composer, for the app to set on it (see [`State::take_paints`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Paint {
    /// The composer the decorations are for.
    pub slot: ComposerSlot,
    /// The text the matches were found in: the decorations apply only while the composer still
    /// holds it.
    pub text: ComposerText,
    /// The decorations, one per match, with the match index as id.
    pub items: Vec<Decoration>,
}

/// What the settings page says after a save.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveNote {
    /// The core refused the values (the server, the language or the user name).
    Invalid,
    /// The core could not store the values.
    Failed,
}

/// The checks of one composer.
#[derive(Debug, Default)]
struct Slot {
    /// The text last given to [`State::composer_text`].
    seen: Option<ComposerText>,
    /// The number of the last text given: a pause only checks when it is still the current one.
    generation: u64,
    /// The check awaited, with the text it checks.
    request: Option<(RequestId, ComposerText)>,
    /// The text of the last answer. The decorations and the popover are for it only.
    checked: Option<ComposerText>,
    /// The matches of the last answer, the index of each being its decoration id.
    matches: Vec<AutocorrectMatch>,
}

/// Screen state of the Autocorrect mod.
#[derive(Default)]
pub struct State {
    /// The settings, as the core last answered (or as saved since). `None` until the first read.
    settings: Option<AutocorrectSettings>,
    /// The last settings request queued (read, save, key, rule, ignore or clear): only its answer
    /// replaces the settings.
    settings_latest: Option<RequestId>,
    /// The save of the form, while its answer is awaited.
    save_request: Option<RequestId>,
    /// The save or removal of the API key, while its answer is awaited.
    key_request: Option<RequestId>,
    /// The note under the form after a save.
    save_note: Option<SaveNote>,
    /// Whether the last save or removal of the key failed.
    key_error: bool,
    /// Whether the last change of a rule, of the ignored matches, or the read failed.
    action_error: bool,
    /// The server field, as typed.
    server: String,
    /// The language field, as typed.
    language: String,
    /// The user name field, as typed.
    username: String,
    /// The API key typed, not saved yet. Its `Debug` is redacted.
    key: Option<Secret>,
    /// The native spellcheck switch, as set on the page (applied on Save).
    native: bool,
    /// The checks of the room composer.
    room: Slot,
    /// The checks of the thread composer.
    thread: Slot,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
    /// The decorations waiting for the app to set them.
    paints: Vec<Paint>,
}

/// Messages of the Autocorrect mod: its settings page and its popover, and the pause of a check.
/// Their `Debug` shows the lengths of the typed values, never the values (see the impl below).
#[derive(Clone)]
pub enum Message {
    /// The user typed the server URL.
    ServerInput(String),
    /// The user typed the language.
    LanguageInput(String),
    /// The user typed the user name.
    UsernameInput(String),
    /// The user typed the API key.
    KeyInput(Secret),
    /// The user switched the native spellcheck on or off (applied on Save).
    NativeInput(bool),
    /// The user chose Save on the form.
    Save,
    /// The user chose Save key.
    SaveKey,
    /// The user chose Remove key.
    RemoveKey,
    /// The user chose Enable on a disabled rule.
    EnableRule(String),
    /// The user chose Disable rule on a match of the popover.
    DisableRule(String),
    /// The user chose Ignore on a match of the popover: the rule and the matched text.
    IgnoreMatch { rule: String, text: ComposerText },
    /// The user chose Clear ignored matches.
    ClearIgnored,
    /// The pause after a text change ran out: the check of the composer's text, when `generation`
    /// is still the current one.
    Due {
        /// The composer checked.
        slot: ComposerSlot,
        /// The generation of the text change.
        generation: u64,
    },
}

/// The typed values (the server, the language, the user name, the key, the text of a match) are
/// shown by their lengths only: a log line never carries them.
impl fmt::Debug for Message {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ServerInput(server) => f.debug_tuple("ServerInput").field(&server.len()).finish(),
            Self::LanguageInput(language) => f
                .debug_tuple("LanguageInput")
                .field(&language.len())
                .finish(),
            Self::UsernameInput(username) => f
                .debug_tuple("UsernameInput")
                .field(&username.len())
                .finish(),
            Self::KeyInput(key) => f.debug_tuple("KeyInput").field(&key.0.len()).finish(),
            Self::NativeInput(on) => f.debug_tuple("NativeInput").field(on).finish(),
            Self::Save => f.write_str("Save"),
            Self::SaveKey => f.write_str("SaveKey"),
            Self::RemoveKey => f.write_str("RemoveKey"),
            Self::EnableRule(rule) => f.debug_tuple("EnableRule").field(rule).finish(),
            Self::DisableRule(rule) => f.debug_tuple("DisableRule").field(rule).finish(),
            Self::IgnoreMatch { rule, text } => f
                .debug_struct("IgnoreMatch")
                .field("rule", rule)
                .field("text", text)
                .finish(),
            Self::ClearIgnored => f.write_str("ClearIgnored"),
            Self::Due { slot, generation } => f
                .debug_struct("Due")
                .field("slot", slot)
                .field("generation", generation)
                .finish(),
        }
    }
}

/// The typed values are shown by their lengths only; the settings are shown as loaded or not.
impl fmt::Debug for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("State")
            .field("settings_loaded", &self.settings.is_some())
            .field("settings_latest", &self.settings_latest)
            .field("save_request", &self.save_request)
            .field("key_request", &self.key_request)
            .field("save_note", &self.save_note)
            .field("key_error", &self.key_error)
            .field("action_error", &self.action_error)
            .field("server_len", &self.server.len())
            .field("language_len", &self.language.len())
            .field("username_len", &self.username.len())
            .field("key_len", &self.key.as_ref().map(|key| key.0.len()))
            .field("native", &self.native)
            .field("room", &self.room)
            .field("thread", &self.thread)
            .field("outbox_len", &self.outbox.len())
            .field("paints_len", &self.paints.len())
            .finish()
    }
}

impl State {
    /// Whether the native spellcheck of the composers is turned off (only meaningful while the
    /// feature is on, which the parent checks).
    pub fn native_spellcheck_off(&self) -> bool {
        self.settings
            .as_ref()
            .is_some_and(|settings| settings.native_spellcheck_off)
    }

    /// Whether `request` is a request of this mod still awaiting its answer.
    pub fn awaits(&self, request: RequestId) -> bool {
        self.settings_latest == Some(request) || self.slot_of(request).is_some()
    }

    /// Called when the feature is switched on or off. On: reads the settings, once. Off: the
    /// decorations of both composers are cleared, and the checks awaited are dropped.
    pub fn feature_changed(&mut self, on: bool) {
        if on {
            if self.settings.is_none() && self.settings_latest.is_none() {
                self.read_settings();
            }
            return;
        }
        for slot in ComposerSlot::ALL {
            self.reset_slot(slot);
            self.paint(slot);
        }
    }

    /// Forgets the session: the settings, the form, the key field and the checks. The decorations
    /// of the composers that show some are cleared.
    pub fn reset(&mut self) {
        for slot in ComposerSlot::ALL {
            let shown = self.slot(slot).checked.is_some();
            self.reset_slot(slot);
            if shown {
                self.paint(slot);
            }
        }
        self.settings = None;
        self.settings_latest = None;
        self.save_request = None;
        self.key_request = None;
        self.save_note = None;
        self.key_error = false;
        self.action_error = false;
        self.server.clear();
        self.language.clear();
        self.username.clear();
        self.key = None;
        self.native = false;
    }

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Takes the decorations the composers must show.
    pub fn take_paints(&mut self) -> Vec<Paint> {
        std::mem::take(&mut self.paints)
    }

    /// The settings as the core last answered them, `None` until the first read.
    pub fn settings(&self) -> Option<&AutocorrectSettings> {
        self.settings.as_ref()
    }

    /// Whether the composer `slot` waits for its text to be given: the settings are read and no
    /// text was given since the last reset. The parent gives the text then, once.
    pub fn wants_text(&self, slot: ComposerSlot) -> bool {
        self.settings.is_some() && self.slot(slot).seen.is_none()
    }

    /// Called when a composer text changed (or was loaded). Checks it after the pause, unless it
    /// is the text last given, or too short or too long to be checked. The task runs the pause.
    /// Nothing happens before the settings are read: [`State::wants_text`] asks for the text then.
    pub fn composer_text(&mut self, slot: ComposerSlot, text: String) -> Task<Message> {
        if self.settings.is_none() {
            return Task::none();
        }
        let text = ComposerText(text);
        let state = self.slot_mut(slot);
        if state.seen.as_ref() == Some(&text) {
            return Task::none();
        }
        let length = text.0.chars().count();
        state.generation = state.generation.wrapping_add(1);
        let generation = state.generation;
        let checkable = (AUTOCORRECT_MIN_CHARS..=AUTOCORRECT_MAX_CHARS).contains(&length);
        state.seen = Some(text);
        state.request = None;
        if !checkable {
            state.checked = None;
            state.matches.clear();
            self.paint(slot);
            return Task::none();
        }
        Task::perform(
            async move {
                tokio::time::sleep(DEBOUNCE).await;
                generation
            },
            move |generation| Message::Due { slot, generation },
        )
    }

    /// The popover of the match `id` of the composer `slot`, for the text `text` the composer
    /// holds now: its replacements, Ignore and Disable rule. `None` when the text is not the one
    /// checked, or when there is no such match.
    pub fn popover(
        &self,
        slot: ComposerSlot,
        id: u64,
        text: &str,
    ) -> Option<Vec<menu::Item<ComposerMessage>>> {
        let state = self.slot(slot);
        if state.checked.as_ref()?.0 != text {
            return None;
        }
        let found = state.matches.get(usize::try_from(id).ok()?)?;
        let matched = text.get(found.start..found.end)?.to_owned();
        let mut items = vec![menu::Item::Header(found.message.clone())];
        for replacement in &found.replacements {
            items.push(menu::Item::Action {
                label: replacement.clone(),
                icon: None,
                on_select: Some(ComposerMessage::ReplaceRange {
                    range: found.start..found.end,
                    with: ComposerText(replacement.clone()),
                }),
                destructive: false,
            });
        }
        items.push(menu::Item::Separator);
        items.push(menu::Item::Action {
            label: t!("w10-autocorrect-ignore"),
            icon: None,
            on_select: Some(external(Message::IgnoreMatch {
                rule: found.rule.clone(),
                text: ComposerText(matched),
            })),
            destructive: false,
        });
        items.push(menu::Item::Action {
            label: t!("w10-autocorrect-disable-rule"),
            icon: None,
            on_select: Some(external(Message::DisableRule(found.rule.clone()))),
            destructive: false,
        });
        Some(items)
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::ServerInput(server) => self.server = server,
            Message::LanguageInput(language) => self.language = language,
            Message::UsernameInput(username) => self.username = username,
            Message::KeyInput(key) => self.key = Some(key),
            Message::NativeInput(on) => self.native = on,
            Message::Save => {
                // One save at a time: the button is disabled while its answer is awaited.
                if self.save_request.is_some() {
                    return Task::none();
                }
                let server_url = ServerUrl(self.server.clone());
                let language = self.language.clone();
                let username = Username(self.username.clone());
                let native_spellcheck_off = self.native;
                let request = self.queue_settings(|request| ExtrasCmd::SetAutocorrectSettings {
                    request,
                    server_url,
                    language,
                    username,
                    native_spellcheck_off,
                });
                self.save_request = Some(request);
                self.save_note = None;
            }
            Message::SaveKey => {
                // A blank key is nothing to save: Enter in an empty field must not remove the stored
                // key. One key change at a time, as the buttons show.
                let key = self.key.clone().filter(|key| !key.0.is_empty());
                if let Some(key) = key.filter(|_| self.key_request.is_none()) {
                    let request = self.queue_settings(|request| ExtrasCmd::SetAutocorrectApiKey {
                        request,
                        key: Some(key),
                    });
                    self.key_request = Some(request);
                    self.key_error = false;
                }
            }
            Message::RemoveKey => {
                if self.key_request.is_some() {
                    return Task::none();
                }
                let request = self.queue_settings(|request| ExtrasCmd::SetAutocorrectApiKey {
                    request,
                    key: None,
                });
                self.key_request = Some(request);
                self.key_error = false;
            }
            Message::EnableRule(rule) => {
                self.queue_settings(|request| ExtrasCmd::EnableAutocorrectRule { request, rule });
            }
            Message::DisableRule(rule) => {
                self.drop_matches(|_, found| found.rule == rule);
                self.queue_settings(|request| ExtrasCmd::DisableAutocorrectRule { request, rule });
            }
            Message::IgnoreMatch { rule, text } => {
                self.drop_matches(|checked, found| {
                    found.rule == rule
                        && checked.get(found.start..found.end) == Some(text.0.as_str())
                });
                self.queue_settings(|request| ExtrasCmd::IgnoreAutocorrectMatch {
                    request,
                    rule,
                    text,
                });
            }
            Message::ClearIgnored => {
                self.queue_settings(|request| ExtrasCmd::ClearAutocorrectIgnored { request });
            }
            Message::Due { slot, generation } => self.check_due(slot, generation),
        }
        Task::none()
    }

    /// Answers of the core to the settings requests. Only the latest request's answer replaces the
    /// settings. The form is loaded from them on the first read and after a save; a key answer
    /// clears the key field.
    pub fn on_settings(&mut self, request: RequestId, settings: &AutocorrectSettings) {
        let was_save = self.save_request == Some(request);
        if was_save {
            self.save_request = None;
            self.save_note = None;
        }
        if self.key_request == Some(request) {
            self.key_request = None;
            self.key_error = false;
            self.key = None;
        }
        if self.settings_latest != Some(request) {
            return;
        }
        self.settings_latest = None;
        if self.settings.is_none() || was_save {
            self.server = settings.server_url.0.clone();
            self.language = settings.language.clone();
            self.username = settings.username.0.clone();
            self.native = settings.native_spellcheck_off;
        }
        self.action_error = false;
        self.settings = Some(settings.clone());
    }

    /// Answers of the core to the matches of a check: the matches of the checked text become the
    /// decorations of its composer. An answer to an older check is ignored.
    pub fn on_matches(&mut self, request: RequestId, matches: Vec<AutocorrectMatch>) {
        let Some(slot) = self.slot_of(request) else {
            return;
        };
        let state = self.slot_mut(slot);
        let Some((_, text)) = state.request.take() else {
            return;
        };
        state.checked = Some(text);
        state.matches = matches;
        self.paint(slot);
    }

    /// Core errors of this mod. A failed save shows its note, a failed key save its line, any other
    /// failed settings request the action line. A failed check is silent: the decorations stay as
    /// they are.
    pub fn on_error(&mut self, request: RequestId, kind: &ErrorKind) {
        let latest = self.settings_latest == Some(request);
        if latest {
            self.settings_latest = None;
        }
        if self.save_request == Some(request) {
            self.save_request = None;
            self.save_note = Some(if is_invalid_settings(kind) {
                SaveNote::Invalid
            } else {
                SaveNote::Failed
            });
        } else if self.key_request == Some(request) {
            self.key_request = None;
            self.key_error = true;
        } else if latest {
            self.action_error = true;
        }
        for slot in ComposerSlot::ALL {
            let state = self.slot_mut(slot);
            if state
                .request
                .as_ref()
                .is_some_and(|(pending, _)| *pending == request)
            {
                state.request = None;
            }
        }
    }

    /// Renders the settings page: the intro, the form, the key, the native spellcheck switch, the
    /// disabled rules and the ignored matches.
    pub fn view<'a>(&self, tokens: &Tokens) -> Element<'a, Message> {
        let colours = &tokens.colors;
        let loaded = self.settings.is_some();
        let mut lines: Vec<Element<'a, Message>> = vec![
            text(t!("w10-autocorrect-intro"))
                .size(tokens.font.size_body_md)
                .color(colours.text_secondary)
                .into(),
            text(t!("w10-autocorrect-privacy"))
                .size(tokens.font.size_body_sm)
                .color(colours.text_secondary)
                .into(),
        ];
        if !loaded {
            lines.push(
                text(t!("w10-autocorrect-loading"))
                    .size(tokens.font.size_body_md)
                    .color(colours.text_secondary)
                    .into(),
            );
        }
        let server_label = t!("w10-autocorrect-server");
        lines.push(
            text_field(
                Some(server_label.as_str()),
                &self.server,
                AUTOCORRECT_DEFAULT_SERVER,
                Message::ServerInput,
            )
            .help(&t!("w10-autocorrect-server-help"))
            .into(),
        );
        let language_label = t!("w10-autocorrect-language");
        lines.push(
            text_field(
                Some(language_label.as_str()),
                &self.language,
                AUTOCORRECT_DEFAULT_LANGUAGE,
                Message::LanguageInput,
            )
            .help(&t!("w10-autocorrect-language-help"))
            .into(),
        );
        let username_label = t!("w10-autocorrect-username");
        lines.push(
            text_field(
                Some(username_label.as_str()),
                &self.username,
                &username_label,
                Message::UsernameInput,
            )
            .help(&t!("w10-autocorrect-username-help"))
            .into(),
        );
        lines.push(self.key_view(tokens));
        lines.push(toggle(
            t!("w10-autocorrect-native"),
            self.native,
            Some(Message::NativeInput),
        ));
        lines.push(
            text(t!("w10-autocorrect-native-help"))
                .size(tokens.font.size_body_sm)
                .color(colours.text_secondary)
                .into(),
        );
        match self.save_note {
            Some(SaveNote::Invalid) => lines.push(critical(tokens, t!("w10-autocorrect-invalid"))),
            Some(SaveNote::Failed) => {
                lines.push(critical(tokens, t!("w10-autocorrect-save-failed")))
            }
            None => {}
        }
        if self.action_error {
            lines.push(critical(tokens, t!("w10-autocorrect-action-failed")));
        }
        let save = t!("w10-autocorrect-save");
        lines.push(button::labelled(
            button::primary(
                &save,
                (loaded && self.save_request.is_none()).then_some(Message::Save),
            ),
            &save,
        ));
        lines.push(self.rules_view(tokens));
        lines.push(self.ignored_view());

        scroll::vertical(
            column(lines)
                .spacing(tokens.space.x4)
                .padding([0.0, tokens.space.x4])
                .width(Length::Fill),
        )
        .width(Length::Fill)
        .into()
    }

    /// The API key: the field (secure), whether a key is stored, Save key and Remove key.
    fn key_view<'a>(&self, tokens: &Tokens) -> Element<'a, Message> {
        let colours = &tokens.colors;
        let stored = self.settings.as_ref().is_some_and(|s| s.has_api_key);
        let key_label = t!("w10-autocorrect-key");
        let value = self.key.as_ref().map_or("", |key| key.0.as_str());
        let field = text_field(Some(key_label.as_str()), value, &key_label, |key| {
            Message::KeyInput(Secret(key))
        })
        .secure()
        .on_submit(Message::SaveKey)
        .help(&t!("w10-autocorrect-key-help"));
        let save_key = t!("w10-autocorrect-save-key");
        let remove_key = t!("w10-autocorrect-remove-key");
        // One key change at a time: both buttons wait for the answer of the last one.
        let key_busy = self.key_request.is_some();
        let save_enabled = !key_busy && self.key.as_ref().is_some_and(|key| !key.0.is_empty());
        let mut lines: Vec<Element<'a, Message>> = vec![field.into()];
        // The status is known only once the settings are read.
        if self.settings.is_some() {
            let status = if stored {
                t!("w10-autocorrect-key-saved")
            } else {
                t!("w10-autocorrect-key-none")
            };
            lines.push(
                text(status)
                    .size(tokens.font.size_body_sm)
                    .color(colours.text_secondary)
                    .into(),
            );
        }
        lines.push(
            row![
                button::labelled(
                    button::secondary(&save_key, save_enabled.then_some(Message::SaveKey)),
                    &save_key,
                ),
                button::labelled(
                    button::destructive_secondary(
                        &remove_key,
                        (stored && !key_busy).then_some(Message::RemoveKey)
                    ),
                    &remove_key,
                ),
            ]
            .spacing(tokens.space.x2)
            .into(),
        );
        if self.key_error {
            lines.push(critical(tokens, t!("w10-autocorrect-key-failed")));
        }
        column(lines)
            .spacing(tokens.space.x2)
            .width(Length::Fill)
            .into()
    }

    /// The disabled rules, each with Enable.
    fn rules_view<'a>(&self, tokens: &Tokens) -> Element<'a, Message> {
        let colours = &tokens.colors;
        let mut lines: Vec<Element<'a, Message>> = vec![
            text(t!("w10-autocorrect-rules-title"))
                .size(tokens.font.size_body_md)
                .color(colours.text_primary)
                .into(),
        ];
        let disabled = self
            .settings
            .as_ref()
            .map_or_else(Vec::new, |settings| settings.disabled_rules.clone());
        if disabled.is_empty() {
            lines.push(
                text(t!("w10-autocorrect-rules-none"))
                    .size(tokens.font.size_body_sm)
                    .color(colours.text_secondary)
                    .into(),
            );
        }
        let enable = t!("w10-autocorrect-enable");
        for rule in disabled {
            lines.push(
                row![
                    text(rule.clone())
                        .size(tokens.font.size_body_sm)
                        .width(Length::Fill),
                    button::labelled(
                        button::secondary(&enable, Some(Message::EnableRule(rule))),
                        &enable,
                    ),
                ]
                .spacing(tokens.space.x2)
                .into(),
            );
        }
        column(lines)
            .spacing(tokens.space.x2)
            .width(Length::Fill)
            .into()
    }

    /// Clear ignored matches, with their number. Disabled when there is none.
    fn ignored_view<'a>(&self) -> Element<'a, Message> {
        let count = self
            .settings
            .as_ref()
            .map_or(0, |settings| settings.ignored.len());
        let label = t!("w10-autocorrect-clear-ignored", count = count.to_string());
        button::labelled(
            button::secondary(&label, (count > 0).then_some(Message::ClearIgnored)),
            &label,
        )
    }

    /// Queues a settings request built by `make`, and makes it the latest: its answer replaces the
    /// settings. The settings action line clears.
    fn queue_settings(&mut self, make: impl FnOnce(RequestId) -> ExtrasCmd) -> RequestId {
        let request = RequestId::next();
        self.settings_latest = Some(request);
        self.action_error = false;
        self.outbox.push(Command::Extras(make(request)));
        request
    }

    /// Queues the read of the settings.
    fn read_settings(&mut self) {
        let request = RequestId::next();
        self.settings_latest = Some(request);
        self.outbox
            .push(Command::Extras(ExtrasCmd::GetAutocorrectSettings {
                request,
            }));
    }

    /// Sends the check of the composer's text, when the pause that asked for it is still the
    /// current one.
    fn check_due(&mut self, slot: ComposerSlot, generation: u64) {
        if self.settings.is_none() {
            return;
        }
        let state = self.slot_mut(slot);
        if state.generation != generation {
            return;
        }
        let Some(text) = state.seen.clone() else {
            return;
        };
        let length = text.0.chars().count();
        if !(AUTOCORRECT_MIN_CHARS..=AUTOCORRECT_MAX_CHARS).contains(&length) {
            return;
        }
        let request = RequestId::next();
        state.request = Some((request, text.clone()));
        self.outbox
            .push(Command::Extras(ExtrasCmd::CheckText { request, text }));
    }

    /// Forgets the checks of a composer: the text, the matches, and the check awaited. Its
    /// decorations are not repainted here: the caller does it.
    fn reset_slot(&mut self, slot: ComposerSlot) {
        let state = self.slot_mut(slot);
        state.generation = state.generation.wrapping_add(1);
        state.seen = None;
        state.request = None;
        state.checked = None;
        state.matches.clear();
    }

    /// Queues the decorations of a composer from its checked text and matches.
    fn paint(&mut self, slot: ComposerSlot) {
        let state = self.slot(slot);
        let text = state
            .checked
            .clone()
            .unwrap_or_else(|| ComposerText(String::new()));
        let items = if state.checked.is_some() {
            decorations(&state.matches)
        } else {
            Vec::new()
        };
        self.paints.push(Paint { slot, text, items });
    }

    /// Removes the matches `drop` selects from both composers, and sets their decorations again.
    /// `drop` gets the checked text of the match's composer, to read the matched text from.
    fn drop_matches(&mut self, drop: impl Fn(&str, &AutocorrectMatch) -> bool) {
        for slot in ComposerSlot::ALL {
            let state = self.slot_mut(slot);
            let Some(checked) = state.checked.as_ref().map(|text| text.0.clone()) else {
                continue;
            };
            let before = state.matches.len();
            state.matches.retain(|found| !drop(&checked, found));
            if state.matches.len() != before {
                self.paint(slot);
            }
        }
    }

    /// The slot whose check awaits `request`.
    fn slot_of(&self, request: RequestId) -> Option<ComposerSlot> {
        ComposerSlot::ALL.into_iter().find(|slot| {
            self.slot(*slot)
                .request
                .as_ref()
                .is_some_and(|(pending, _)| *pending == request)
        })
    }

    fn slot(&self, slot: ComposerSlot) -> &Slot {
        match slot {
            ComposerSlot::Room => &self.room,
            ComposerSlot::Thread => &self.thread,
        }
    }

    fn slot_mut(&mut self, slot: ComposerSlot) -> &mut Slot {
        match slot {
            ComposerSlot::Room => &mut self.room,
            ComposerSlot::Thread => &mut self.thread,
        }
    }
}

/// Wraps a message of this mod for the composer, whose popover sends it back to the screen.
fn external(message: Message) -> ComposerMessage {
    ComposerMessage::External(super::Message::Autocorrect(message))
}

/// The decorations of the matches: a spelling mistake is a red squiggle, anything else a blue
/// underline. The id of each is its index in `matches`, the same index the popover reads.
fn decorations(matches: &[AutocorrectMatch]) -> Vec<Decoration> {
    matches
        .iter()
        .enumerate()
        .take(MAX_DECORATIONS)
        .map(|(index, found)| {
            let (severity, stroke) = match found.kind {
                AutocorrectKind::Spelling => (Severity::Error, Stroke::Squiggly),
                AutocorrectKind::Grammar => (Severity::Info, Stroke::Solid),
            };
            Decoration {
                id: index as u64,
                range: found.start..found.end,
                severity,
                stroke,
                tooltip: Some(found.message.clone()),
            }
        })
        .collect()
}

/// Whether a save error says the values are invalid (the core's message for them starts so).
fn is_invalid_settings(kind: &ErrorKind) -> bool {
    matches!(kind, ErrorKind::Other(message) if message.starts_with("invalid autocorrect setting"))
}

/// A line of critical colour.
fn critical<'a>(tokens: &Tokens, line: String) -> Element<'a, Message> {
    text(line)
        .size(tokens.font.size_body_md)
        .color(tokens.colors.text_critical_primary)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> AutocorrectSettings {
        AutocorrectSettings {
            server_url: ServerUrl("http://127.0.0.1:8091".to_owned()),
            language: "auto".to_owned(),
            username: Username(String::new()),
            native_spellcheck_off: false,
            has_api_key: false,
            ignored: Vec::new(),
            disabled_rules: Vec::new(),
        }
    }

    /// A state whose settings are read: the composers are checked.
    fn loaded() -> State {
        State {
            settings: Some(settings()),
            ..State::default()
        }
    }

    fn found(start: usize, end: usize, kind: AutocorrectKind, rule: &str) -> AutocorrectMatch {
        AutocorrectMatch {
            start,
            end,
            kind,
            rule: rule.to_owned(),
            message: format!("message for {rule}"),
            replacements: vec!["the".to_owned(), "they".to_owned()],
        }
    }

    /// Gives `text` to the composer `slot` and runs its pause: returns the check's request, if
    /// the check was sent.
    fn check(state: &mut State, slot: ComposerSlot, text: &str) -> Option<RequestId> {
        let _ = state.composer_text(slot, text.to_owned());
        let generation = match slot {
            ComposerSlot::Room => state.room.generation,
            ComposerSlot::Thread => state.thread.generation,
        };
        state.check_due(slot, generation);
        state
            .take_outbox()
            .into_iter()
            .find_map(|command| match command {
                Command::Extras(ExtrasCmd::CheckText { request, .. }) => Some(request),
                _ => None,
            })
    }

    #[test]
    fn a_text_too_short_is_not_sent_and_clears_the_decorations() {
        let mut state = loaded();
        assert!(check(&mut state, ComposerSlot::Room, "ab").is_none());
        let paints = state.take_paints();
        assert_eq!(paints.len(), 1);
        assert!(paints[0].items.is_empty());
    }

    #[test]
    fn spelling_is_a_red_squiggle_and_grammar_a_blue_underline() {
        let mut state = loaded();
        let request = check(&mut state, ComposerSlot::Room, "teh cat is").expect("sent");
        state.take_paints();
        state.on_matches(
            request,
            vec![
                found(0, 3, AutocorrectKind::Spelling, "MORFOLOGIK"),
                found(4, 7, AutocorrectKind::Grammar, "AGREEMENT"),
            ],
        );
        let paints = state.take_paints();
        assert_eq!(paints.len(), 1);
        assert_eq!(paints[0].slot, ComposerSlot::Room);
        assert_eq!(paints[0].text.0, "teh cat is");
        let items = &paints[0].items;
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].id, 0);
        assert_eq!(items[0].range, 0..3);
        assert_eq!(items[0].severity, Severity::Error);
        assert_eq!(items[0].stroke, Stroke::Squiggly);
        assert_eq!(items[1].id, 1);
        assert_eq!(items[1].severity, Severity::Info);
        assert_eq!(items[1].stroke, Stroke::Solid);
    }

    #[test]
    fn an_answer_to_an_older_check_is_ignored() {
        let mut state = loaded();
        let old = check(&mut state, ComposerSlot::Room, "teh cat is").expect("sent");
        let _ = check(&mut state, ComposerSlot::Room, "teh dog is").expect("sent");
        state.take_paints();
        state.on_matches(old, vec![found(0, 3, AutocorrectKind::Spelling, "X")]);
        assert!(state.take_paints().is_empty());
    }

    #[test]
    fn the_popover_needs_the_checked_text() {
        let mut state = loaded();
        let request = check(&mut state, ComposerSlot::Room, "teh cat is").expect("sent");
        state.on_matches(request, vec![found(0, 3, AutocorrectKind::Spelling, "X")]);
        assert!(state.popover(ComposerSlot::Room, 0, "teh cat is").is_some());
        assert!(
            state
                .popover(ComposerSlot::Room, 0, "teh cat was")
                .is_none()
        );
        assert!(state.popover(ComposerSlot::Room, 5, "teh cat is").is_none());
    }

    #[test]
    fn ignore_drops_the_matches_of_the_rule_on_that_text() {
        let mut state = loaded();
        let request = check(&mut state, ComposerSlot::Room, "teh cat is").expect("sent");
        state.on_matches(
            request,
            vec![
                found(0, 3, AutocorrectKind::Spelling, "X"),
                found(4, 7, AutocorrectKind::Grammar, "Y"),
            ],
        );
        state.take_paints();
        let _ = state.update(Message::IgnoreMatch {
            rule: "X".to_owned(),
            text: ComposerText("teh".to_owned()),
        });
        let paints = state.take_paints();
        assert_eq!(paints.len(), 1);
        assert_eq!(paints[0].items.len(), 1);
        assert_eq!(paints[0].items[0].range, 4..7);
    }

    #[test]
    fn a_failed_check_is_silent() {
        let mut state = loaded();
        let request = check(&mut state, ComposerSlot::Thread, "teh cat is").expect("sent");
        state.on_error(request, &ErrorKind::Network);
        assert!(!state.action_error);
        assert!(state.take_paints().is_empty());
        assert!(!state.awaits(request));
    }

    #[test]
    fn feature_off_clears_both_composers() {
        let mut state = State::default();
        state.feature_changed(false);
        let paints = state.take_paints();
        assert_eq!(paints.len(), 2);
        assert!(paints.iter().all(|paint| paint.items.is_empty()));
    }

    #[test]
    fn feature_on_reads_the_settings_once() {
        let mut state = State::default();
        state.feature_changed(true);
        state.feature_changed(true);
        let reads = state
            .take_outbox()
            .into_iter()
            .filter(|command| {
                matches!(
                    command,
                    Command::Extras(ExtrasCmd::GetAutocorrectSettings { .. })
                )
            })
            .count();
        assert_eq!(reads, 1);
    }

    #[test]
    fn an_invalid_setting_is_told_apart_from_a_failed_save() {
        let mut state = State {
            settings_latest: Some(RequestId::next()),
            ..State::default()
        };
        let request = state.queue_settings(|request| ExtrasCmd::SetAutocorrectSettings {
            request,
            server_url: ServerUrl("nope".to_owned()),
            language: "xx".to_owned(),
            username: Username(String::new()),
            native_spellcheck_off: false,
        });
        state.save_request = Some(request);
        state.on_error(
            request,
            &ErrorKind::Other("invalid autocorrect setting: server".to_owned()),
        );
        assert_eq!(state.save_note, Some(SaveNote::Invalid));
    }

    #[test]
    fn settings_answers_apply_only_when_latest() {
        let mut state = State::default();
        state.read_settings();
        let stale = state.settings_latest.expect("read queued");
        let _ = state.update(Message::Save);
        let latest = state.settings_latest.expect("save queued");
        state.on_settings(stale, &settings());
        assert!(state.settings().is_none());
        state.on_settings(latest, &settings());
        assert!(state.settings().is_some());
    }

    #[test]
    fn a_key_answer_clears_the_key_field() {
        let mut state = State::default();
        state.read_settings();
        let _ = state.update(Message::KeyInput(Secret("secret-key".to_owned())));
        let _ = state.update(Message::SaveKey);
        let request = state.key_request.expect("key queued");
        state.on_settings(request, &settings());
        assert!(state.key.is_none());
        assert!(state.key_request.is_none());
    }

    #[test]
    fn a_stale_pause_sends_nothing() {
        let mut state = loaded();
        let _ = state.composer_text(ComposerSlot::Room, "teh cat is".to_owned());
        let old = state.room.generation;
        let _ = state.composer_text(ComposerSlot::Room, "teh cat was".to_owned());
        state.check_due(ComposerSlot::Room, old);
        assert!(state.take_outbox().is_empty());
        let current = state.room.generation;
        state.check_due(ComposerSlot::Room, current);
        assert_eq!(state.take_outbox().len(), 1);
    }

    #[test]
    fn nothing_is_checked_before_the_settings_are_read() {
        let mut state = State::default();
        assert!(!state.wants_text(ComposerSlot::Room));
        let _ = state.composer_text(ComposerSlot::Room, "teh cat is".to_owned());
        state.check_due(ComposerSlot::Room, state.room.generation);
        assert!(state.take_outbox().is_empty());
        assert!(state.take_paints().is_empty());
        // The read is answered: the composers now ask for their text, which is then checked.
        state.read_settings();
        let read = state.settings_latest.expect("read queued");
        state.take_outbox();
        state.on_settings(read, &settings());
        assert!(state.wants_text(ComposerSlot::Room));
        assert!(check(&mut state, ComposerSlot::Room, "teh cat is").is_some());
    }

    #[test]
    fn an_answer_after_the_text_changed_is_dropped() {
        let mut state = loaded();
        let request = check(&mut state, ComposerSlot::Room, "teh cat is").expect("sent");
        let _ = state.composer_text(ComposerSlot::Room, "ab".to_owned());
        state.take_paints();
        state.on_matches(request, vec![found(0, 3, AutocorrectKind::Spelling, "X")]);
        assert!(state.take_paints().is_empty());
        assert!(state.popover(ComposerSlot::Room, 0, "teh cat is").is_none());
    }

    #[test]
    fn a_switch_to_another_draft_forgets_the_old_matches() {
        let mut state = loaded();
        let request = check(&mut state, ComposerSlot::Room, "teh cat is").expect("sent");
        state.on_matches(request, vec![found(0, 3, AutocorrectKind::Spelling, "X")]);
        state.take_paints();
        // The draft of the room switched to is empty: its slot is reset and its marks cleared.
        let _ = state.composer_text(ComposerSlot::Room, String::new());
        let paints = state.take_paints();
        assert_eq!(paints.len(), 1);
        assert!(paints[0].items.is_empty());
        assert!(state.popover(ComposerSlot::Room, 0, "teh cat is").is_none());
    }

    #[test]
    fn feature_off_sends_nothing_to_the_core() {
        let mut state = loaded();
        state.feature_changed(false);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn a_blank_key_is_not_saved_and_the_stored_one_stays() {
        let mut state = loaded();
        let _ = state.update(Message::KeyInput(Secret(String::new())));
        let _ = state.update(Message::SaveKey);
        assert!(state.take_outbox().is_empty());
        assert!(state.key_request.is_none());
    }

    #[test]
    fn save_and_key_changes_wait_for_their_answer() {
        let mut state = loaded();
        let _ = state.update(Message::Save);
        let _ = state.update(Message::Save);
        let _ = state.update(Message::KeyInput(Secret("key".to_owned())));
        let _ = state.update(Message::SaveKey);
        let _ = state.update(Message::SaveKey);
        let _ = state.update(Message::RemoveKey);
        // One form save and one key save: the repeats were not queued.
        assert_eq!(state.take_outbox().len(), 2);
    }

    #[test]
    fn debug_shows_lengths_not_the_typed_values() {
        let typed = [
            "https://secret-server.example",
            "fr-secret",
            "marc-secret",
            "hunter2-secret",
            "teh-secret",
        ];
        let messages = [
            Message::ServerInput(typed[0].to_owned()),
            Message::LanguageInput(typed[1].to_owned()),
            Message::UsernameInput(typed[2].to_owned()),
            Message::KeyInput(Secret(typed[3].to_owned())),
            Message::IgnoreMatch {
                rule: "X".to_owned(),
                text: ComposerText(typed[4].to_owned()),
            },
        ];
        let mut state = State::default();
        for message in &messages {
            let _ = state.update(message.clone());
        }
        let mut shown = format!("{state:?}");
        for message in &messages {
            shown.push_str(&format!("{message:?}"));
        }
        for value in typed {
            assert!(!shown.contains(value), "a typed value is logged");
        }
        assert!(shown.contains("server_len"));
        assert!(shown.contains("key_len"));
    }
}
