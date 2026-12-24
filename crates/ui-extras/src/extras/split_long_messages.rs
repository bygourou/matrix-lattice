//! The Split long messages mod (W11): its settings page and the current settings for the
//! composers. The settings page is a length field with presets, the format switch and the counter
//! switch, saved together.

use crate::theme::fonts::text;
use core_api::extras::{
    SPLIT_DEFAULT_MAX_CHARS, SPLIT_DISCORD_MAX_CHARS, SPLIT_IRC_MAX_CHARS, SPLIT_MAX_CHARS_MAX,
    SPLIT_MAX_CHARS_MIN, SplitSettings,
};
use core_api::{Command, ErrorKind, ExtrasCmd, RequestId};
use iced::widget::{column, row};
use iced::{Element, Length};

use crate::t;
use crate::theme::Tokens;
use crate::widgets::button;
use crate::widgets::checkbox::checkbox;
use crate::widgets::text_field::text_field;

/// Screen state of the Split long messages mod.
#[derive(Default)]
pub struct State {
    /// Whether the SplitLongMessages feature is on.
    feature_on: bool,
    /// The settings as the core last answered, `None` until the first answer.
    settings: Option<SplitSettings>,
    /// The last settings request queued (read or save): only its answer applies.
    latest: Option<RequestId>,
    /// The save awaiting its answer.
    save_request: Option<RequestId>,
    /// Whether the last read failed.
    failed: bool,
    /// Whether the last save failed.
    error: bool,
    /// The max characters field, as typed.
    max_input: String,
    /// Whether the max characters field is not a number in range.
    invalid: bool,
    /// The keep formatting switch, as edited.
    keep_formatting: bool,
    /// The counter switch, as edited.
    show_counter: bool,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
}

impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SplitLongMessagesState")
            .field("feature_on", &self.feature_on)
            .field("settings_loaded", &self.settings.is_some())
            .field("latest", &self.latest)
            .field("save_request", &self.save_request)
            .field("failed", &self.failed)
            .field("error", &self.error)
            .field("max_len", &self.max_input.len())
            .field("invalid", &self.invalid)
            .field("keep_formatting", &self.keep_formatting)
            .field("show_counter", &self.show_counter)
            .field("outbox_len", &self.outbox.len())
            .finish()
    }
}

/// Messages of the Split long messages page.
#[derive(Clone, Debug)]
pub enum Message {
    /// The user typed the max characters field.
    MaxInput(String),
    /// The user chose the default length preset.
    PresetDefault,
    /// The user chose the Discord preset (2000).
    PresetDiscord,
    /// The user chose the IRC preset (400).
    PresetIrc,
    /// The user switched keeping the format.
    KeepFormatting(bool),
    /// The user switched the part counter.
    ShowCounter(bool),
    /// The user chose Save.
    Save,
}

impl State {
    /// Forgets the session: the settings, the form, the requests in flight and queued commands.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Called when the SplitLongMessages feature is switched on or off. On: reads the settings
    /// once.
    pub fn feature_changed(&mut self, on: bool) {
        self.feature_on = on;
        if on && self.settings.is_none() && self.latest.is_none() {
            let request = RequestId::next();
            self.latest = Some(request);
            self.outbox
                .push(Command::Extras(ExtrasCmd::GetSplitSettings { request }));
        }
    }

    /// The settings the composers use: the defaults until the answer, and only while the feature
    /// is on.
    pub fn current(&self) -> Option<SplitSettings> {
        self.feature_on
            .then(|| self.settings.unwrap_or_else(SplitSettings::default))
    }

    /// Whether `request` is a request of this mod still awaiting its answer.
    pub fn awaits(&self, request: RequestId) -> bool {
        self.latest == Some(request)
    }

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Applies the answer to a read or a save. Only the latest request applies.
    pub fn on_settings(&mut self, request: RequestId, settings: &SplitSettings) {
        if self.save_request == Some(request) {
            self.save_request = None;
        }
        if self.latest != Some(request) {
            return;
        }
        self.latest = None;
        self.failed = false;
        self.error = false;
        self.invalid = false;
        self.settings = Some(*settings);
        self.max_input = settings.max_chars.to_string();
        self.keep_formatting = settings.keep_formatting;
        self.show_counter = settings.show_counter;
    }

    /// A request failed.
    pub fn on_error(&mut self, request: RequestId, _kind: &ErrorKind) {
        if self.save_request == Some(request) {
            self.save_request = None;
            self.error = true;
        }
        if self.latest != Some(request) {
            return;
        }
        self.latest = None;
        if self.settings.is_none() {
            self.failed = true;
        } else {
            self.error = true;
        }
    }

    /// Handles a message of the page.
    pub fn update(&mut self, message: Message) {
        match message {
            Message::MaxInput(input) => {
                self.max_input = input;
                self.invalid = false;
            }
            Message::PresetDefault => {
                self.max_input = SPLIT_DEFAULT_MAX_CHARS.to_string();
                self.invalid = false;
            }
            Message::PresetDiscord => {
                self.max_input = SPLIT_DISCORD_MAX_CHARS.to_string();
                self.invalid = false;
            }
            Message::PresetIrc => {
                self.max_input = SPLIT_IRC_MAX_CHARS.to_string();
                self.invalid = false;
            }
            Message::KeepFormatting(on) => self.keep_formatting = on,
            Message::ShowCounter(on) => self.show_counter = on,
            Message::Save => self.save(),
        }
    }

    /// Queues the save of the form when the length is a number in range.
    fn save(&mut self) {
        if !self.feature_on || self.settings.is_none() {
            return;
        }
        let Ok(max_chars) = self.max_input.trim().parse::<u32>() else {
            self.invalid = true;
            return;
        };
        if !(SPLIT_MAX_CHARS_MIN..=SPLIT_MAX_CHARS_MAX).contains(&max_chars) {
            self.invalid = true;
            return;
        }
        self.invalid = false;
        self.error = false;
        let request = RequestId::next();
        self.latest = Some(request);
        self.save_request = Some(request);
        self.outbox
            .push(Command::Extras(ExtrasCmd::SetSplitSettings {
                request,
                settings: SplitSettings {
                    max_chars,
                    keep_formatting: self.keep_formatting,
                    show_counter: self.show_counter,
                },
            }));
    }

    /// Renders the settings page.
    pub fn view<'a>(&self, tokens: &Tokens) -> Element<'a, Message> {
        let colours = &tokens.colors;
        let enabled = self.feature_on && self.settings.is_some();
        let mut lines: Vec<Element<'a, Message>> = vec![
            text(t!("w11-split-intro"))
                .size(tokens.font.size_body_sm)
                .color(colours.text_secondary)
                .into(),
        ];
        if !self.feature_on {
            lines.push(
                text(t!("w11-split-off"))
                    .size(tokens.font.size_body_sm)
                    .color(colours.text_secondary)
                    .into(),
            );
        }
        if self.failed {
            lines.push(critical(tokens, t!("w11-split-failed")));
        }
        if self.feature_on && self.settings.is_none() && !self.failed {
            lines.push(
                text(t!("w11-split-loading"))
                    .size(tokens.font.size_body_sm)
                    .color(colours.text_secondary)
                    .into(),
            );
        }
        let label = t!("w11-split-max-chars");
        let mut field = text_field(
            Some(label.as_str()),
            &self.max_input,
            &label,
            Message::MaxInput,
        );
        if !enabled {
            field = field.disabled();
        }
        lines.push(field.into());
        if self.invalid {
            lines.push(critical(tokens, t!("w11-split-invalid")));
        }
        let default_label = t!(
            "w11-split-preset-default",
            chars = SPLIT_DEFAULT_MAX_CHARS.to_string()
        );
        let discord_label = t!(
            "w11-split-preset-discord",
            chars = SPLIT_DISCORD_MAX_CHARS.to_string()
        );
        let irc_label = t!(
            "w11-split-preset-irc",
            chars = SPLIT_IRC_MAX_CHARS.to_string()
        );
        lines.push(
            row![
                button::secondary(&default_label, enabled.then_some(Message::PresetDefault)),
                button::secondary(&discord_label, enabled.then_some(Message::PresetDiscord)),
                button::secondary(&irc_label, enabled.then_some(Message::PresetIrc)),
            ]
            .spacing(tokens.space.x2)
            .into(),
        );
        lines.push(
            text(t!("w11-split-irc-hint"))
                .size(tokens.font.size_body_xs)
                .color(colours.text_secondary)
                .into(),
        );
        lines.push(checkbox(
            t!("w11-split-keep-formatting"),
            self.keep_formatting,
            enabled.then_some(Message::KeepFormatting),
        ));
        lines.push(
            text(t!("w11-split-keep-formatting-hint"))
                .size(tokens.font.size_body_xs)
                .color(colours.text_secondary)
                .into(),
        );
        lines.push(
            text(t!("w11-split-html-hint"))
                .size(tokens.font.size_body_xs)
                .color(colours.text_secondary)
                .into(),
        );
        lines.push(checkbox(
            t!("w11-split-show-counter"),
            self.show_counter,
            enabled.then_some(Message::ShowCounter),
        ));
        if self.error {
            lines.push(critical(tokens, t!("w11-split-save-failed")));
        }
        let save = t!("w11-split-save");
        lines.push(button::labelled(
            button::primary(&save, enabled.then_some(Message::Save)),
            &save,
        ));
        column(lines)
            .spacing(tokens.space.x3)
            .width(Length::Fill)
            .into()
    }
}

/// A line in the error colour.
fn critical<'a>(tokens: &Tokens, line: String) -> Element<'a, Message> {
    text(line)
        .size(tokens.font.size_body_sm)
        .color(tokens.colors.text_critical_primary)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn take(state: &mut State) -> Vec<ExtrasCmd> {
        state
            .take_outbox()
            .into_iter()
            .map(|command| match command {
                Command::Extras(cmd) => cmd,
                _ => panic!("the split mod only sends extras commands"),
            })
            .collect()
    }

    #[test]
    fn feature_on_reads_settings_once() {
        let mut state = State::default();
        state.feature_changed(true);
        state.feature_changed(true);
        let sent = take(&mut state);
        assert_eq!(sent.len(), 1);
        assert!(matches!(sent[0], ExtrasCmd::GetSplitSettings { .. }));
    }

    #[test]
    fn default_settings_are_used_until_answer() {
        let mut state = State::default();
        state.feature_changed(true);
        assert_eq!(state.current(), Some(SplitSettings::default()));
        let request = match take(&mut state).remove(0) {
            ExtrasCmd::GetSplitSettings { request } => request,
            _ => panic!("expected a read"),
        };
        let saved = SplitSettings {
            max_chars: 2000,
            keep_formatting: false,
            show_counter: true,
        };
        state.on_settings(request, &saved);
        assert_eq!(state.current(), Some(saved));
        assert_eq!(state.max_input, "2000");
    }

    #[test]
    fn presets_fill_the_field_and_save_sends_settings() {
        let mut state = State::default();
        state.feature_changed(true);
        let request = match take(&mut state).remove(0) {
            ExtrasCmd::GetSplitSettings { request } => request,
            _ => panic!("expected a read"),
        };
        state.on_settings(request, &SplitSettings::default());
        state.update(Message::PresetIrc);
        assert_eq!(state.max_input, "400");
        state.update(Message::ShowCounter(true));
        state.update(Message::Save);
        let sent = take(&mut state);
        assert_eq!(sent.len(), 1);
        match &sent[0] {
            ExtrasCmd::SetSplitSettings { settings, .. } => {
                assert_eq!(settings.max_chars, 400);
                assert!(settings.keep_formatting);
                assert!(settings.show_counter);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn out_of_range_or_non_number_blocks_save() {
        let mut state = State::default();
        state.feature_changed(true);
        let request = match take(&mut state).remove(0) {
            ExtrasCmd::GetSplitSettings { request } => request,
            _ => panic!("expected a read"),
        };
        state.on_settings(request, &SplitSettings::default());
        state.update(Message::MaxInput("abc".to_owned()));
        state.update(Message::Save);
        assert!(state.invalid);
        assert!(take(&mut state).is_empty());
        state.update(Message::MaxInput("50".to_owned()));
        state.update(Message::Save);
        assert!(state.invalid);
        assert!(take(&mut state).is_empty());
    }

    #[test]
    fn feature_off_gives_no_settings_to_the_composers() {
        let mut state = State::default();
        state.feature_changed(true);
        state.feature_changed(false);
        assert!(state.current().is_none());
    }
}
