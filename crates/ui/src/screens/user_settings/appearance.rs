//! User settings tab "Appearance" (6.12a): the theme (match the system, light or dark), high
//! contrast and the text size. The choices are Device settings: saved on this device, and the
//! app applies them to every view (see `App::apply_appearance`). The message layout (6.2) is an
//! Account setting, so it follows the account on every device.

use iced::Element;
use iced::widget::column;
use lattice_core::api::settings::{
    SYSTEM_FONT, SettingLevel, SettingsCmd, SettingsEvt, USE_COMPACT_LAYOUT, USE_SYSTEM_FONT,
};
use lattice_core::api::{Command, Event, RequestId};
use serde_json::{Value, json};

use super::{heading, line};
use crate::display_prefs::{LAYOUT_KEY, MessageLayout};
use crate::t;
use crate::theme::{self, Mode, Tokens, Variant};
use crate::widgets::text_field::text_field;
use crate::widgets::{dropdown, radio, toggle};

/// Device setting: the theme, `"system"`, `"light"` or `"dark"`.
pub const THEME_KEY: &str = "theme";
/// Device setting: high contrast, a boolean.
pub const HIGH_CONTRAST_KEY: &str = "high_contrast";
/// Device setting: the text size, a number (`1.0` is the default).
pub const FONT_SCALE_KEY: &str = "font_scale";
/// Device setting: the compact Modern layout, a boolean (Element's `useCompactLayout`).
pub const COMPACT_KEY: &str = USE_COMPACT_LAYOUT.key;
/// Device setting: use the system font named by [`SYSTEM_FONT_KEY`], a boolean (Element's
/// `useSystemFont`). Applied when the app starts.
pub const USE_SYSTEM_FONT_KEY: &str = USE_SYSTEM_FONT.key;
/// Device setting: the system font family, a string (Element's `systemFont`). Blank means the
/// bundled font. Applied when the app starts.
pub const SYSTEM_FONT_KEY: &str = SYSTEM_FONT;

/// The level a key of this tab is stored at: the message layout is an account setting, the
/// others are device settings.
fn level_of(key: &str) -> SettingLevel {
    if key == LAYOUT_KEY {
        SettingLevel::Account
    } else {
        SettingLevel::Device
    }
}

/// The text sizes the tab offers, as scale factors of the default size.
pub const FONT_SCALES: [f32; 5] = [0.9, 1.0, 1.1, 1.25, 1.5];

/// Two scale factors closer than this are the same size (JSON numbers are read as `f64`).
const SCALE_TOLERANCE: f64 = 1e-3;

/// The appearance settings, as the app applies them.
#[derive(Debug, Clone, PartialEq)]
pub struct Prefs {
    /// The theme choice.
    pub mode: Mode,
    /// Whether the high contrast palette is used.
    pub high_contrast: bool,
    /// The text size, a factor of the default (one of [`FONT_SCALES`]).
    pub font_scale: f32,
    /// The compact Modern layout (see [`COMPACT_KEY`]).
    pub compact_layout: bool,
    /// Whether the system font named by `system_font_name` renders the app (see
    /// [`USE_SYSTEM_FONT_KEY`]).
    pub system_font: bool,
    /// The system font family, as typed (see [`SYSTEM_FONT_KEY`]). Blank means the bundled font.
    pub system_font_name: String,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            mode: Mode::System,
            high_contrast: false,
            font_scale: 1.0,
            compact_layout: false,
            system_font: false,
            system_font_name: String::new(),
        }
    }
}

impl Prefs {
    /// Sets the field of `key` from its stored `value`. A missing or invalid value gives the
    /// default of the field; an unknown key changes nothing. Returns whether a field changed.
    pub fn apply(&mut self, key: &str, value: Option<&Value>) -> bool {
        let before = self.clone();
        let defaults = Self::default();
        match key {
            THEME_KEY => {
                self.mode = value
                    .and_then(Value::as_str)
                    .and_then(mode_of)
                    .unwrap_or(defaults.mode);
            }
            HIGH_CONTRAST_KEY => {
                self.high_contrast = value
                    .and_then(Value::as_bool)
                    .unwrap_or(defaults.high_contrast);
            }
            FONT_SCALE_KEY => {
                self.font_scale = value
                    .and_then(Value::as_f64)
                    .and_then(scale_of)
                    .unwrap_or(defaults.font_scale);
            }
            COMPACT_KEY => {
                self.compact_layout = value
                    .and_then(Value::as_bool)
                    .unwrap_or(defaults.compact_layout);
            }
            USE_SYSTEM_FONT_KEY => {
                self.system_font = value
                    .and_then(Value::as_bool)
                    .unwrap_or(defaults.system_font);
            }
            SYSTEM_FONT_KEY => {
                self.system_font_name = value
                    .and_then(Value::as_str)
                    .map_or_else(String::new, str::to_owned);
            }
            _ => return false,
        }
        *self != before
    }

    /// The font family the text draws with: the system font named, `None` (the bundled font) when
    /// the switch is off or the name is blank.
    pub fn text_family(&self) -> Option<&str> {
        self.system_font
            .then_some(self.system_font_name.as_str())
            .map(str::trim)
            .filter(|name| !name.is_empty())
    }

    /// The tokens of these settings: the theme (`system` is the OS variant), high contrast, and
    /// the text size scaled.
    pub fn tokens(&self, system: Variant) -> Tokens {
        Tokens::for_mode(self.mode, system, self.high_contrast).scaled(self.font_scale)
    }

    /// The stored value of `key`, as this state holds it. Unknown keys give `null`.
    fn value_of(&self, key: &str) -> Value {
        match key {
            THEME_KEY => json!(mode_name(self.mode)),
            HIGH_CONTRAST_KEY => json!(self.high_contrast),
            FONT_SCALE_KEY => scale_value(self.font_scale),
            COMPACT_KEY => json!(self.compact_layout),
            USE_SYSTEM_FONT_KEY => json!(self.system_font),
            SYSTEM_FONT_KEY => json!(self.system_font_name),
            _ => Value::Null,
        }
    }
}

/// The stored name of a theme choice.
fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::System => "system",
        Mode::Light => "light",
        Mode::Dark => "dark",
    }
}

/// The theme choice of a stored name, `None` for any other string.
fn mode_of(name: &str) -> Option<Mode> {
    match name {
        "system" => Some(Mode::System),
        "light" => Some(Mode::Light),
        "dark" => Some(Mode::Dark),
        _ => None,
    }
}

/// The offered text size of a stored number, `None` when it is none of [`FONT_SCALES`].
fn scale_of(stored: f64) -> Option<f32> {
    FONT_SCALES
        .into_iter()
        .find(|scale| (f64::from(*scale) - stored).abs() < SCALE_TOLERANCE)
}

/// The stored number of a text size: its shortest decimal (`0.9`, not `0.8999999761581421`).
fn scale_value(scale: f32) -> Value {
    let decimal: f64 = format!("{scale}").parse().unwrap_or(1.0);
    json!(decimal)
}

/// A text size of the dropdown, shown as a percentage of the default.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FontScale(pub f32);

impl std::fmt::Display for FontScale {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let percent = (self.0 * 100.0).round() as u64;
        write!(
            f,
            "{}",
            t!(
                "w6-user-settings-appearance-text-size-percent",
                percent = percent
            )
        )
    }
}

/// Tab state.
#[derive(Debug, Default)]
pub struct State {
    /// The settings shown by the tab: a choice shows at once, before the core answers it.
    prefs: Prefs,
    /// The settings as the core stores them, from its answers and changes only.
    confirmed: Prefs,
    /// The loads sent by [`State::load`] and not answered yet.
    loads: Vec<RequestId>,
    /// The message layout shown: a choice shows at once, before the core answers it.
    layout: MessageLayout,
    /// The message layout as the core stores it, from its answers and changes only.
    confirmed_layout: MessageLayout,
    /// The account reads of the message layout sent by [`State::load`] and not answered yet.
    layout_reads: Vec<RequestId>,
    /// The writes sent and not done yet.
    pending: Vec<Pending>,
    /// Whether the core refused a change: shows the error line.
    save_failed: bool,
}

/// A write sent and not done yet.
#[derive(Debug, Clone)]
struct Pending {
    request: RequestId,
    key: &'static str,
}

/// Tab messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// Chooses the theme.
    Theme(Mode),
    /// Chooses the message layout.
    Layout(MessageLayout),
    /// Turns high contrast on or off.
    HighContrast(bool),
    /// Chooses the text size.
    FontScale(FontScale),
    /// Turns the compact Modern layout on or off.
    Compact(bool),
    /// Turns the system font on or off.
    SystemFont(bool),
    /// Types the system font family.
    SystemFontName(String),
}

impl State {
    /// A tab with nothing loaded: the defaults.
    pub fn new() -> Self {
        Self::default()
    }

    /// Queues the reads of the device appearance settings, and the account read of the message
    /// layout (all the account settings, one request).
    pub fn load(&mut self, outbox: &mut Vec<Command>) {
        for key in [
            THEME_KEY,
            HIGH_CONTRAST_KEY,
            FONT_SCALE_KEY,
            COMPACT_KEY,
            USE_SYSTEM_FONT_KEY,
            SYSTEM_FONT_KEY,
        ] {
            let request = RequestId::next();
            self.loads.push(request);
            outbox.push(Command::Settings(SettingsCmd::Get {
                request,
                key: key.to_owned(),
                level: SettingLevel::Device,
            }));
        }
        let request = RequestId::next();
        self.layout_reads.push(request);
        outbox.push(Command::Settings(SettingsCmd::GetAll {
            request,
            level: SettingLevel::Account,
        }));
    }

    /// Applies a core event: the answers to the loads, the changes of the settings, and the
    /// outcome of the writes (a refused write shows the value the core stores).
    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::Settings(SettingsEvt::Value {
                request,
                key,
                level: SettingLevel::Device,
                value,
            }) if self.loads.contains(request) => {
                self.loads.retain(|load| load != request);
                self.confirm(key, value.as_ref());
            }
            Event::Settings(SettingsEvt::All {
                request,
                level: SettingLevel::Account,
                values,
            }) if self.layout_reads.contains(request) => {
                self.layout_reads.retain(|read| read != request);
                self.confirm_layout(values.get(LAYOUT_KEY));
            }
            Event::Settings(SettingsEvt::Changed {
                key,
                level: SettingLevel::Device,
                value,
            }) => {
                self.confirm(key, value.as_ref());
            }
            Event::Settings(SettingsEvt::Changed {
                key,
                level: SettingLevel::Account,
                value,
            }) if key == LAYOUT_KEY => {
                self.confirm_layout(value.as_ref());
            }
            Event::Settings(SettingsEvt::Done { request }) => {
                self.pending.retain(|write| write.request != *request);
            }
            Event::Error {
                request: Some(request),
                ..
            } => {
                self.loads.retain(|load| load != request);
                self.layout_reads.retain(|read| read != request);
                if let Some(index) = self
                    .pending
                    .iter()
                    .position(|write| write.request == *request)
                {
                    let refused = self.pending.remove(index);
                    let stored = self.stored_value(refused.key);
                    self.show(refused.key, Some(&stored));
                    self.save_failed = true;
                }
            }
            _ => {}
        }
    }

    /// Records a stored value. The shown choice keeps to a key whose write is still pending: it
    /// changes when the core answers that write.
    fn confirm(&mut self, key: &str, value: Option<&Value>) {
        self.confirmed.apply(key, value);
        if !self.pending.iter().any(|write| write.key == key) {
            self.prefs.apply(key, value);
        }
    }

    /// Records the stored message layout, with the same rule as [`State::confirm`].
    fn confirm_layout(&mut self, value: Option<&Value>) {
        self.confirmed_layout = MessageLayout::from_setting(value);
        if !self.pending.iter().any(|write| write.key == LAYOUT_KEY) {
            self.layout = self.confirmed_layout;
        }
    }

    /// The value the core stores for `key`, as this state holds it.
    fn stored_value(&self, key: &str) -> Value {
        if key == LAYOUT_KEY {
            json!(self.confirmed_layout.key())
        } else {
            self.confirmed.value_of(key)
        }
    }

    /// Shows the value of `key`. Returns whether the shown value changed.
    fn show(&mut self, key: &str, value: Option<&Value>) -> bool {
        if key == LAYOUT_KEY {
            let layout = MessageLayout::from_setting(value);
            let changed = layout != self.layout;
            self.layout = layout;
            changed
        } else {
            self.prefs.apply(key, value)
        }
    }

    /// Handles a message, queuing commands in `outbox`.
    pub fn update(&mut self, message: Message, outbox: &mut Vec<Command>) {
        match message {
            Message::Theme(mode) => self.choose(THEME_KEY, json!(mode_name(mode)), outbox),
            Message::Layout(layout) => self.choose(LAYOUT_KEY, json!(layout.key()), outbox),
            Message::HighContrast(on) => self.choose(HIGH_CONTRAST_KEY, json!(on), outbox),
            Message::Compact(on) => self.choose(COMPACT_KEY, json!(on), outbox),
            Message::SystemFont(on) => self.choose(USE_SYSTEM_FONT_KEY, json!(on), outbox),
            Message::SystemFontName(name) => self.choose(SYSTEM_FONT_KEY, json!(name), outbox),
            Message::FontScale(FontScale(scale)) => {
                self.choose(FONT_SCALE_KEY, scale_value(scale), outbox);
            }
        }
    }

    /// Applies a choice at once and queues its write. A choice that changes nothing queues
    /// nothing.
    fn choose(&mut self, key: &'static str, value: Value, outbox: &mut Vec<Command>) {
        if !self.show(key, Some(&value)) {
            return;
        }
        self.save_failed = false;
        let request = RequestId::next();
        self.pending.push(Pending { request, key });
        outbox.push(Command::Settings(SettingsCmd::Set {
            request,
            key: key.to_owned(),
            level: level_of(key),
            value,
        }));
    }

    /// Renders the tab.
    pub fn view(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let theme_labels = [
            t!("w6-user-settings-appearance-theme-system"),
            t!("w6-user-settings-appearance-theme-light"),
            t!("w6-user-settings-appearance-theme-dark"),
        ];
        let themes = [
            (Mode::System, theme_labels[0].as_str()),
            (Mode::Light, theme_labels[1].as_str()),
            (Mode::Dark, theme_labels[2].as_str()),
        ];
        let layout_labels = [
            t!("w10-layout-group"),
            t!("w10-layout-irc"),
            t!("w10-layout-bubble"),
        ];
        let layouts = [
            (MessageLayout::Group, layout_labels[0].as_str()),
            (MessageLayout::Irc, layout_labels[1].as_str()),
            (MessageLayout::Bubble, layout_labels[2].as_str()),
        ];
        let sizes: Vec<FontScale> = FONT_SCALES.into_iter().map(FontScale).collect();
        // The dropdown has no label of its own: its placeholder is the heading's text, so the
        // field carries the name of the setting.
        let text_size = t!("w6-user-settings-appearance-text-size-title");
        let mut items: Vec<Element<'_, Message>> = vec![
            heading(&tokens, t!("w6-user-settings-appearance-theme-title")),
            radio::radio_group(&themes, Some(self.prefs.mode), Message::Theme),
            heading(&tokens, t!("w10-layout-title")),
            radio::radio_group(&layouts, Some(self.layout), Message::Layout),
            // Element's compact option is offered by the Modern layout only.
            toggle::toggle(
                t!("w16-layout-compact"),
                self.prefs.compact_layout,
                (self.layout == MessageLayout::Group).then_some(Message::Compact),
            ),
            toggle::toggle(
                t!("w6-user-settings-appearance-high-contrast"),
                self.prefs.high_contrast,
                Some(Message::HighContrast),
            ),
            heading(&tokens, text_size.clone()),
            dropdown::dropdown(
                sizes,
                Some(FontScale(self.prefs.font_scale)),
                &text_size,
                Message::FontScale,
            ),
            heading(&tokens, t!("rel-appearance-font-title")),
            toggle::toggle(
                t!("rel-appearance-system-font"),
                self.prefs.system_font,
                Some(Message::SystemFont),
            ),
        ];
        if self.prefs.system_font {
            let label = t!("rel-appearance-system-font-name");
            let placeholder = t!("rel-appearance-system-font-placeholder");
            items.push(
                text_field(
                    Some(label.as_str()),
                    &self.prefs.system_font_name,
                    placeholder.as_str(),
                    Message::SystemFontName,
                )
                .into(),
            );
        }
        if self.save_failed {
            items.push(line(
                &tokens,
                tokens.colors.text_critical_primary,
                t!("w6-user-settings-appearance-error"),
            ));
        }
        column(items).spacing(tokens.space.x4).into()
    }
}

#[cfg(test)]
mod tests {
    use lattice_core::api::{Area, ErrorKind};

    use super::*;

    /// The reads queued by `load`: each request with its key.
    fn loads_of(outbox: &[Command]) -> Vec<(RequestId, String)> {
        outbox
            .iter()
            .filter_map(|command| match command {
                Command::Settings(SettingsCmd::Get { request, key, .. }) => {
                    Some((*request, key.clone()))
                }
                _ => None,
            })
            .collect()
    }

    /// The single write of `level` in `outbox`: its request, key and value.
    fn only_set_at(outbox: &[Command], level: SettingLevel) -> (RequestId, String, Value) {
        let sets: Vec<_> = outbox
            .iter()
            .filter_map(|command| match command {
                Command::Settings(SettingsCmd::Set {
                    request,
                    key,
                    level: written,
                    value,
                }) if *written == level => Some((*request, key.clone(), value.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(sets.len(), 1, "{outbox:?}");
        sets.into_iter().next().expect("one write")
    }

    /// The single device write in `outbox`: its request, key and value.
    fn only_set(outbox: &[Command]) -> (RequestId, String, Value) {
        only_set_at(outbox, SettingLevel::Device)
    }

    /// The answer to the account read of the message layout: every account setting.
    fn all_account(request: RequestId, values: &[(&str, Value)]) -> Event {
        Event::Settings(SettingsEvt::All {
            request,
            level: SettingLevel::Account,
            values: values
                .iter()
                .map(|(key, value)| ((*key).to_owned(), value.clone()))
                .collect(),
        })
    }

    /// The account read of the message layout queued by `load`.
    fn layout_read_of(outbox: &[Command]) -> RequestId {
        outbox
            .iter()
            .find_map(|command| match command {
                Command::Settings(SettingsCmd::GetAll {
                    request,
                    level: SettingLevel::Account,
                }) => Some(*request),
                _ => None,
            })
            .expect("a layout read")
    }

    fn answer(request: RequestId, key: &str, value: Option<Value>) -> Event {
        Event::Settings(SettingsEvt::Value {
            request,
            key: key.to_owned(),
            level: SettingLevel::Device,
            value,
        })
    }

    #[test]
    fn prefs_apply_theme_values() {
        let mut prefs = Prefs::default();

        assert!(prefs.apply(THEME_KEY, Some(&json!("dark"))));
        assert_eq!(prefs.mode, Mode::Dark);
        assert!(!prefs.apply(THEME_KEY, Some(&json!("dark"))));
        assert!(prefs.apply(THEME_KEY, Some(&json!("light"))));
        assert_eq!(prefs.mode, Mode::Light);
        assert!(prefs.apply(THEME_KEY, Some(&json!("system"))));
        assert_eq!(prefs.mode, Mode::System);

        assert!(prefs.apply(HIGH_CONTRAST_KEY, Some(&json!(true))));
        assert!(prefs.high_contrast);
        assert!(prefs.apply(FONT_SCALE_KEY, Some(&json!(1.25))));
        assert_eq!(prefs.font_scale, 1.25);
        assert!(prefs.apply(FONT_SCALE_KEY, Some(&json!(0.9))));
        assert_eq!(prefs.font_scale, 0.9);
    }

    #[test]
    fn prefs_apply_invalid_value_means_default() {
        let mut prefs = Prefs {
            mode: Mode::Dark,
            high_contrast: true,
            font_scale: 1.5,
            compact_layout: false,
            system_font: false,
            system_font_name: String::new(),
        };

        assert!(prefs.apply(THEME_KEY, Some(&json!(3))));
        assert_eq!(prefs.mode, Mode::System);
        assert!(prefs.apply(HIGH_CONTRAST_KEY, Some(&json!("yes"))));
        assert!(!prefs.high_contrast);
        assert!(prefs.apply(FONT_SCALE_KEY, Some(&json!("big"))));
        assert_eq!(prefs.font_scale, 1.0);

        let mut prefs = Prefs {
            mode: Mode::Dark,
            high_contrast: true,
            font_scale: 1.5,
            compact_layout: false,
            system_font: false,
            system_font_name: String::new(),
        };
        assert!(prefs.apply(THEME_KEY, None));
        assert!(prefs.apply(HIGH_CONTRAST_KEY, None));
        assert!(prefs.apply(FONT_SCALE_KEY, None));
        assert_eq!(prefs, Prefs::default());
        assert!(!prefs.apply(THEME_KEY, Some(&json!("nonsense"))));

        // A number that is none of the offered sizes is not a size.
        let mut prefs = Prefs::default();
        assert!(!prefs.apply(FONT_SCALE_KEY, Some(&json!(2.0))));
        assert_eq!(prefs.font_scale, 1.0);
    }

    #[test]
    fn prefs_apply_unknown_key_changes_nothing() {
        let mut prefs = Prefs::default();

        assert!(!prefs.apply("unknown_key", Some(&json!("dark"))));
        assert!(!prefs.apply("unknown_key", None));

        assert_eq!(prefs, Prefs::default());
    }

    #[test]
    fn prefs_tokens_follow_mode_and_system() {
        let system_dark = Prefs::default().tokens(Variant::Dark);
        assert_eq!(system_dark, Tokens::dark());

        let forced_light = Prefs {
            mode: Mode::Light,
            ..Prefs::default()
        };
        assert_eq!(forced_light.tokens(Variant::Dark), Tokens::light());

        let forced_dark_hc = Prefs {
            mode: Mode::Dark,
            high_contrast: true,
            font_scale: 1.0,
            compact_layout: false,
            system_font: false,
            system_font_name: String::new(),
        };
        assert_eq!(forced_dark_hc.tokens(Variant::Light), Tokens::dark_hc());
    }

    #[test]
    fn prefs_tokens_scale_font() {
        let prefs = Prefs {
            font_scale: 1.25,
            ..Prefs::default()
        };

        let tokens = prefs.tokens(Variant::Light);

        assert_eq!(
            tokens.font.size_body_md,
            Tokens::light().font.size_body_md * 1.25
        );
        assert_eq!(tokens.colors, Tokens::light().colors);
    }

    #[test]
    fn load_sends_the_device_gets() {
        let mut state = State::new();
        let mut outbox = Vec::new();

        state.load(&mut outbox);

        let loads = loads_of(&outbox);
        let keys: Vec<&str> = loads.iter().map(|(_, key)| key.as_str()).collect();
        assert_eq!(
            keys,
            [
                THEME_KEY,
                HIGH_CONTRAST_KEY,
                FONT_SCALE_KEY,
                COMPACT_KEY,
                USE_SYSTEM_FONT_KEY,
                SYSTEM_FONT_KEY,
            ]
        );
        assert!(outbox.iter().all(|command| matches!(
            command,
            Command::Settings(SettingsCmd::Get {
                level: SettingLevel::Device,
                ..
            }) | Command::Settings(SettingsCmd::GetAll {
                level: SettingLevel::Account,
                ..
            })
        )));
        // The message layout is read with the account settings, not with a Get.
        layout_read_of(&outbox);
    }

    #[test]
    fn layout_answer_sets_the_shown_layout() {
        let mut state = State::new();
        let mut outbox = Vec::new();
        state.load(&mut outbox);
        let read = layout_read_of(&outbox);

        state.on_event(&all_account(read, &[(LAYOUT_KEY, json!("irc"))]));

        assert_eq!(state.layout, MessageLayout::Irc);
        assert_eq!(state.confirmed_layout, MessageLayout::Irc);
        assert!(state.layout_reads.is_empty());
    }

    #[test]
    fn layout_absent_or_unknown_is_group() {
        let mut state = State::new();
        let mut outbox = Vec::new();
        state.load(&mut outbox);
        let read = layout_read_of(&outbox);

        state.on_event(&all_account(read, &[(LAYOUT_KEY, json!("compact"))]));
        assert_eq!(state.layout, MessageLayout::Group);

        let mut state = State::new();
        let mut outbox = Vec::new();
        state.load(&mut outbox);
        let read = layout_read_of(&outbox);
        state.on_event(&all_account(read, &[]));
        assert_eq!(state.layout, MessageLayout::Group);
    }

    #[test]
    fn layout_answer_from_other_read_is_ignored() {
        let mut state = State::new();
        let mut outbox = Vec::new();
        state.load(&mut outbox);

        state.on_event(&all_account(
            RequestId::next(),
            &[(LAYOUT_KEY, json!("bubble"))],
        ));

        assert_eq!(state.layout, MessageLayout::Group);
    }

    #[test]
    fn choose_layout_sends_account_set() {
        let mut state = State::new();
        let mut outbox = Vec::new();

        state.update(Message::Layout(MessageLayout::Bubble), &mut outbox);

        assert_eq!(state.layout, MessageLayout::Bubble);
        let (_, key, value) = only_set_at(&outbox, SettingLevel::Account);
        assert_eq!(key, LAYOUT_KEY);
        assert_eq!(value, json!("bubble"));
        assert!(outbox.iter().all(|command| !matches!(
            command,
            Command::Settings(SettingsCmd::Set {
                level: SettingLevel::Device,
                ..
            })
        )));
    }

    #[test]
    fn same_layout_choice_sends_nothing() {
        let mut state = State::new();
        let mut outbox = Vec::new();

        state.update(Message::Layout(MessageLayout::Group), &mut outbox);

        assert!(outbox.is_empty());
        assert!(state.pending.is_empty());
    }

    #[test]
    fn layout_set_error_restores_previous() {
        let mut state = State::new();
        let mut outbox = Vec::new();
        state.update(Message::Layout(MessageLayout::Irc), &mut outbox);
        let (request, _, _) = only_set_at(&outbox, SettingLevel::Account);

        state.on_event(&Event::Error {
            area: Area::Settings,
            request: Some(request),
            kind: ErrorKind::Forbidden,
        });

        assert_eq!(state.layout, MessageLayout::Group);
        assert!(state.save_failed);
        assert!(state.pending.is_empty());
    }

    #[test]
    fn layout_refusal_before_read_restores_stored_value() {
        let mut state = State::new();
        let mut outbox = Vec::new();
        state.load(&mut outbox);
        let read = layout_read_of(&outbox);
        state.update(Message::Layout(MessageLayout::Irc), &mut outbox);
        let (write, _, _) = only_set_at(&outbox, SettingLevel::Account);

        // The stored layout arrives while the choice is still being written.
        state.on_event(&all_account(read, &[(LAYOUT_KEY, json!("bubble"))]));
        assert_eq!(state.layout, MessageLayout::Irc);

        state.on_event(&Event::Error {
            area: Area::Settings,
            request: Some(write),
            kind: ErrorKind::Forbidden,
        });
        assert_eq!(state.layout, MessageLayout::Bubble);
        assert!(state.save_failed);
    }

    #[test]
    fn layout_changed_elsewhere_is_shown_when_nothing_is_pending() {
        let mut state = State::new();

        state.on_event(&Event::Settings(SettingsEvt::Changed {
            key: LAYOUT_KEY.to_owned(),
            level: SettingLevel::Account,
            value: Some(json!("irc")),
        }));
        assert_eq!(state.layout, MessageLayout::Irc);

        state.on_event(&Event::Settings(SettingsEvt::Changed {
            key: LAYOUT_KEY.to_owned(),
            level: SettingLevel::Account,
            value: None,
        }));
        assert_eq!(state.layout, MessageLayout::Group);
    }

    #[test]
    fn layout_value_after_choice_keeps_choice() {
        let mut state = State::new();
        let mut outbox = Vec::new();
        state.update(Message::Layout(MessageLayout::Bubble), &mut outbox);
        let (write, _, _) = only_set_at(&outbox, SettingLevel::Account);

        state.on_event(&Event::Settings(SettingsEvt::Changed {
            key: LAYOUT_KEY.to_owned(),
            level: SettingLevel::Account,
            value: Some(json!("irc")),
        }));
        assert_eq!(state.layout, MessageLayout::Bubble);
        assert_eq!(state.confirmed_layout, MessageLayout::Irc);

        state.on_event(&Event::Settings(SettingsEvt::Done { request: write }));
        assert_eq!(state.layout, MessageLayout::Bubble);
        assert!(state.pending.is_empty());
    }

    #[test]
    fn compact_applies_the_device_value() {
        let mut prefs = Prefs::default();
        assert!(!prefs.compact_layout);
        assert!(prefs.apply(COMPACT_KEY, Some(&json!(true))));
        assert!(prefs.compact_layout);
        assert!(prefs.apply(COMPACT_KEY, None));
        assert!(!prefs.compact_layout);
        assert!(!prefs.apply(COMPACT_KEY, Some(&json!(false))));
    }

    #[test]
    fn choose_compact_persists_on_this_device() {
        let mut state = State::new();
        let mut outbox = Vec::new();

        state.update(Message::Compact(true), &mut outbox);

        assert!(state.prefs.compact_layout);
        let (request, key, value) = only_set(&outbox);
        assert_eq!(key, COMPACT_KEY);
        assert_eq!(value, json!(true));
        assert_eq!(
            state.pending.first().map(|write| write.request),
            Some(request)
        );
        assert!(outbox.iter().all(|command| !matches!(
            command,
            Command::Settings(SettingsCmd::Set {
                level: SettingLevel::Account,
                ..
            })
        )));
    }

    #[test]
    fn compact_answer_from_load_is_shown() {
        let mut state = State::new();
        let mut outbox = Vec::new();
        state.load(&mut outbox);
        let request = loads_of(&outbox)
            .into_iter()
            .find(|(_, key)| key == COMPACT_KEY)
            .map(|(request, _)| request)
            .expect("a compact read");

        state.on_event(&answer(request, COMPACT_KEY, Some(json!(true))));

        assert!(state.prefs.compact_layout);
        assert!(state.confirmed.compact_layout);
    }

    #[test]
    fn value_answer_sets_prefs() {
        let mut state = State::new();
        let mut outbox = Vec::new();
        state.load(&mut outbox);
        let loads = loads_of(&outbox);
        let (theme_request, _) = &loads[0];
        let (contrast_request, _) = &loads[1];

        state.on_event(&answer(*theme_request, THEME_KEY, Some(json!("dark"))));
        state.on_event(&answer(
            *contrast_request,
            HIGH_CONTRAST_KEY,
            Some(json!(true)),
        ));

        assert_eq!(state.prefs.mode, Mode::Dark);
        assert!(state.prefs.high_contrast);
        assert_eq!(
            state.loads.len(),
            4,
            "the font size, the compact layout and the system font are still awaited"
        );
    }

    #[test]
    fn choose_theme_sends_set() {
        let mut state = State::new();
        let mut outbox = Vec::new();

        state.update(Message::Theme(Mode::Dark), &mut outbox);

        assert_eq!(state.prefs.mode, Mode::Dark);
        let (_, key, value) = only_set(&outbox);
        assert_eq!(key, THEME_KEY);
        assert_eq!(value, json!("dark"));
    }

    #[test]
    fn same_choice_sends_nothing() {
        let mut state = State::new();
        let mut outbox = Vec::new();

        state.update(Message::Theme(Mode::System), &mut outbox);
        state.update(Message::HighContrast(false), &mut outbox);

        assert!(outbox.is_empty());
        assert!(state.pending.is_empty());
    }

    #[test]
    fn set_error_restores_previous() {
        let mut state = State::new();
        let mut outbox = Vec::new();
        state.update(Message::Theme(Mode::Dark), &mut outbox);
        let (request, _, _) = only_set(&outbox);

        state.on_event(&Event::Error {
            area: Area::Settings,
            request: Some(request),
            kind: ErrorKind::Forbidden,
        });

        assert_eq!(state.prefs.mode, Mode::System);
        assert!(state.save_failed);
        assert!(state.pending.is_empty());
    }

    #[test]
    fn done_clears_pending() {
        let mut state = State::new();
        let mut outbox = Vec::new();
        state.update(Message::HighContrast(true), &mut outbox);
        let (request, _, _) = only_set(&outbox);

        state.on_event(&Event::Settings(SettingsEvt::Done { request }));
        assert!(state.pending.is_empty());

        // A late error for the same write has nothing to restore.
        state.on_event(&Event::Error {
            area: Area::Settings,
            request: Some(request),
            kind: ErrorKind::Forbidden,
        });
        assert!(state.prefs.high_contrast);
        assert!(!state.save_failed);
    }

    #[test]
    fn refusal_before_load_restores_stored_value() {
        let mut state = State::new();
        let mut outbox = Vec::new();
        state.load(&mut outbox);
        let (theme_request, _) = loads_of(&outbox)[0].clone();
        state.update(Message::Theme(Mode::Dark), &mut outbox);
        let (write, _, _) = only_set(&outbox);

        // The stored theme arrives while the choice is still being written.
        state.on_event(&answer(theme_request, THEME_KEY, Some(json!("light"))));
        assert_eq!(state.prefs.mode, Mode::Dark);

        state.on_event(&Event::Error {
            area: Area::Settings,
            request: Some(write),
            kind: ErrorKind::Forbidden,
        });
        assert_eq!(state.prefs.mode, Mode::Light);
        assert!(state.save_failed);
    }

    #[test]
    fn value_after_choice_keeps_choice() {
        let mut state = State::new();
        let mut outbox = Vec::new();
        state.load(&mut outbox);
        let (theme_request, _) = loads_of(&outbox)[0].clone();
        state.update(Message::Theme(Mode::Dark), &mut outbox);
        let (write, _, _) = only_set(&outbox);

        state.on_event(&answer(theme_request, THEME_KEY, Some(json!("light"))));

        assert_eq!(
            state.prefs.mode,
            Mode::Dark,
            "the pending choice stays shown"
        );
        assert_eq!(state.confirmed.mode, Mode::Light);

        state.on_event(&Event::Settings(SettingsEvt::Done { request: write }));
        assert_eq!(state.prefs.mode, Mode::Dark);
        assert!(state.pending.is_empty());
    }

    #[test]
    fn prefs_apply_system_font_values() {
        let mut prefs = Prefs::default();
        assert!(!prefs.system_font);
        assert_eq!(prefs.system_font_name, "");

        assert!(prefs.apply(USE_SYSTEM_FONT_KEY, Some(&json!(true))));
        assert!(prefs.system_font);
        assert!(!prefs.apply(USE_SYSTEM_FONT_KEY, Some(&json!(true))));
        assert!(prefs.apply(SYSTEM_FONT_KEY, Some(&json!("Atkinson Hyperlegible"))));
        assert_eq!(prefs.system_font_name, "Atkinson Hyperlegible");
        // A value of the wrong type is the default.
        assert!(prefs.apply(USE_SYSTEM_FONT_KEY, Some(&json!("yes"))));
        assert!(!prefs.system_font);
        assert!(prefs.apply(SYSTEM_FONT_KEY, None));
        assert_eq!(prefs.system_font_name, "");
    }

    #[test]
    fn system_font_answers_show_the_stored_font() {
        let mut state = State::new();
        let mut outbox = Vec::new();
        state.load(&mut outbox);
        let request_of = |key: &str| {
            loads_of(&outbox)
                .into_iter()
                .find(|(_, read)| read == key)
                .map(|(request, _)| request)
                .expect("a read of the key")
        };
        let font = request_of(SYSTEM_FONT_KEY);
        let switch = request_of(USE_SYSTEM_FONT_KEY);

        state.on_event(&answer(switch, USE_SYSTEM_FONT_KEY, Some(json!(true))));
        state.on_event(&answer(
            font,
            SYSTEM_FONT_KEY,
            Some(json!("Atkinson Hyperlegible")),
        ));

        assert!(state.prefs.system_font);
        assert_eq!(state.prefs.system_font_name, "Atkinson Hyperlegible");
    }

    #[test]
    fn text_family_needs_the_switch_and_a_name() {
        let mut prefs = Prefs::default();
        assert_eq!(prefs.text_family(), None);
        prefs.apply(SYSTEM_FONT_KEY, Some(&json!("  Atkinson ")));
        assert_eq!(prefs.text_family(), None, "the switch is off");
        prefs.apply(USE_SYSTEM_FONT_KEY, Some(&json!(true)));
        assert_eq!(prefs.text_family(), Some("Atkinson"));
        prefs.apply(SYSTEM_FONT_KEY, Some(&json!(" ")));
        assert_eq!(
            prefs.text_family(),
            None,
            "a blank name is the bundled font"
        );
    }

    #[test]
    fn choose_system_font_persists_on_this_device() {
        let mut state = State::new();
        let mut outbox = Vec::new();

        state.update(Message::SystemFont(true), &mut outbox);
        let (write, key, value) = only_set(&outbox);

        assert_eq!(key, USE_SYSTEM_FONT_KEY);
        assert_eq!(value, json!(true));
        assert!(state.prefs.system_font);
        state.on_event(&Event::Settings(SettingsEvt::Done { request: write }));
        assert!(state.pending.is_empty());
    }

    #[test]
    fn typing_the_system_font_name_persists_it() {
        let mut state = State::new();
        let mut outbox = Vec::new();

        state.update(Message::SystemFontName("Atkinson".to_owned()), &mut outbox);
        let (_, key, value) = only_set(&outbox);

        assert_eq!(key, SYSTEM_FONT_KEY);
        assert_eq!(value, json!("Atkinson"));
        assert_eq!(state.prefs.system_font_name, "Atkinson");
        // The same text again changes nothing, so nothing is written.
        outbox.clear();
        state.update(Message::SystemFontName("Atkinson".to_owned()), &mut outbox);
        assert!(outbox.is_empty());
    }
}
