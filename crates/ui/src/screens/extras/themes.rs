//! The Themes mod (W10.13b): the account's themes in list order, each with its switch, its
//! position, and for a user theme a rename, an edit of its token overrides and a delete. The
//! import takes a theme from a file, a URL or pasted text (JSON or CSS).
//!
//! The applied themes are stacked over the base tokens by [`State::themed`]. A theme is parsed
//! when the list arrives, not at each use: a bundled theme is resolved by its ID from
//! [`custom::bundled`], a user theme is read from its stored text. [`State::set_base_tokens`]
//! keeps the stacked result for the base the app uses, so a frame does not stack again.
//!
//! File backgrounds are not shown: the UI has no data folder to check them against, so a theme
//! with a file background is applied for its tokens only. Gradient backgrounds are shown.
//!
//! The theme text is never logged: [`StoredTheme`] and [`ThemeText`] print their length only,
//! and the messages and state of this module print lengths for the typed text.

use std::fmt;

use iced::gradient::Linear;
use iced::widget::{column, container, row, scrollable, text};
use iced::{Background, Element, Gradient, Length};
use lattice_core::api::extras::{
    StoredTheme, THEME_MAX_BYTES, THEME_NAME_MAX_CHARS, ThemeText, ThemeUrl,
};
use lattice_core::api::{Command, ErrorKind, ExtrasCmd, RequestId};

use super::Intent;
use crate::t;
use crate::theme::Tokens;
use crate::theme::custom::{self, CustomTheme, ThemeError, TokenOverride, css};
use crate::widgets::button;
use crate::widgets::text_field::text_field;
use crate::widgets::toggle::toggle;

/// The alpha of the panels of a glass theme: the background shows through them.
const GLASS_ALPHA: f32 = 0.85;

/// A theme of the store, with its parsed form. The parsed form is kept with the list, so a
/// theme is parsed once, when the list arrives.
struct Slot {
    /// The theme as the core stores it.
    stored: StoredTheme,
    /// The theme as applied: the bundled one, or the user's text read once. `None` when a user
    /// text does not read (it is then not applied).
    parsed: Option<CustomTheme>,
}

impl Slot {
    /// Parses a stored theme. A bundled theme is resolved by its ID.
    fn new(stored: StoredTheme) -> Self {
        let parsed = if stored.bundled {
            custom::bundled()
                .into_iter()
                .find(|theme| theme.id == stored.id)
        } else {
            match custom::from_json(&stored.json.0) {
                Ok(theme) => Some(theme),
                Err(err) => {
                    tracing::warn!(id = %stored.id, %err, "stored theme does not read, not applied");
                    None
                }
            }
        };
        Self { stored, parsed }
    }
}

/// The token rows of the edit page. Not `Debug`: the rows hold the theme text.
#[derive(Clone)]
struct Row {
    /// The token name, as typed.
    token: String,
    /// The colour, as typed.
    value: String,
    /// Whether the token name is not one this app knows (it is saved, and ignored).
    ignored: bool,
}

/// Why the edit page did not save.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EditNote {
    /// A colour is not understood.
    Colour,
    /// No token is set.
    Empty,
    /// The theme is larger than the core takes.
    TooLarge,
    /// The theme could not be written as JSON.
    Failed,
}

/// The token editor of a user theme. Not `Debug`: it holds the theme text.
#[derive(Clone)]
struct Editor {
    /// The theme edited.
    id: String,
    /// The theme as read, kept for its name, background and flags.
    base: CustomTheme,
    /// The token rows, in order.
    rows: Vec<Row>,
    /// The note under the rows, after a failed save.
    note: Option<EditNote>,
}

/// Why an import did not start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ImportNote {
    /// The text is not a theme.
    Invalid,
    /// The text is larger than the core takes.
    TooLarge,
    /// The file could not be read.
    Read,
    /// The URL could not be fetched.
    Fetch,
    /// The text was read and added: `count` of its tokens are unknown and ignored. `css` is set
    /// when the text was CSS, which keeps only its colour tokens.
    Ignored { count: usize, css: bool },
}

/// The import fields and their state.
#[derive(Default)]
struct Import {
    /// The pasted text, as typed.
    paste: String,
    /// The URL field, as typed.
    url: String,
    /// The fetch awaiting its answer.
    fetch: Option<RequestId>,
    /// The note under the import fields.
    note: Option<ImportNote>,
}

impl fmt::Debug for Import {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Import")
            .field("paste_len", &self.paste.len())
            .field("url_len", &self.url.len())
            .field("fetch", &self.fetch)
            .field("note", &self.note)
            .finish()
    }
}

/// Screen state of the Themes mod.
#[derive(Default)]
pub struct State {
    /// Whether the Themes feature is on. Off: no theme is applied.
    feature_on: bool,
    /// The themes in list order, as the core last answered (or as changed since). `None` until
    /// the first answer.
    themes: Option<Vec<Slot>>,
    /// Whether the last read of the themes failed: the list is then not known.
    failed: bool,
    /// The change requests awaiting an answer.
    pending: Vec<RequestId>,
    /// The last request queued (a read or a change): only its answer replaces the list.
    latest: Option<RequestId>,
    /// The read queued after a failed change, to show the stored list again.
    refetch: Option<RequestId>,
    /// Whether the last change failed.
    error: bool,
    /// The user theme whose Delete was chosen: the next Confirm deletes it.
    confirm_delete: Option<String>,
    /// The theme being renamed, with the name typed.
    renaming: Option<(String, String)>,
    /// Whether the name typed for the rename is not a usable name.
    rename_invalid: bool,
    /// The token editor, when open.
    editing: Option<Editor>,
    /// The import fields.
    import: Import,
    /// The stacked tokens of the base the app last gave to [`State::set_base_tokens`].
    applied: Option<(Tokens, Tokens)>,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
    /// Requests of the themes waiting for the app to act on them.
    intents: Vec<Intent>,
}

impl fmt::Debug for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("State")
            .field("feature_on", &self.feature_on)
            .field("themes_loaded", &self.themes.is_some())
            .field("themes_len", &self.themes.as_ref().map(Vec::len))
            .field("failed", &self.failed)
            .field("pending", &self.pending)
            .field("latest", &self.latest)
            .field("refetch", &self.refetch)
            .field("error", &self.error)
            .field("editing", &self.editing.as_ref().map(|editor| &editor.id))
            .field("import", &self.import)
            .field("applied", &self.applied.is_some())
            .field("outbox_len", &self.outbox.len())
            .field("intents_len", &self.intents.len())
            .finish()
    }
}

/// Messages of the Themes mod. Not derived `Debug`: the typed text is printed as its length (see
/// the manual `Debug` below).
#[derive(Clone)]
pub enum Message {
    /// The user switched a theme on or off.
    ToggleEnabled(String, bool),
    /// The user moved a theme up the list.
    MoveUp(String),
    /// The user moved a theme down the list.
    MoveDown(String),
    /// The user chose Rename on a user theme.
    RenameStart(String),
    /// The user typed the new name.
    RenameInput(String),
    /// The user chose Save on the rename.
    RenameSave,
    /// The user chose Cancel on the rename.
    RenameCancel,
    /// The user chose Edit on a user theme: its token editor opens.
    EditStart(String),
    /// The user typed a token name of the editor (row, text).
    TokenName(usize, String),
    /// The user typed a colour of the editor (row, text).
    TokenValue(usize, String),
    /// The user chose Remove on a token row.
    RemoveToken(usize),
    /// The user chose Add token.
    AddToken,
    /// The user chose Save on the token editor.
    SaveEdit,
    /// The user chose Cancel on the token editor.
    CloseEdit,
    /// The user chose Delete on a user theme: the next Confirm deletes it.
    DeleteAsk(String),
    /// The user confirmed the delete.
    DeleteConfirm,
    /// The user cancelled the delete.
    DeleteCancel,
    /// The user typed the pasted theme.
    PasteInput(ThemeText),
    /// The user chose Import on the pasted theme.
    ImportPaste,
    /// The user typed the URL of a theme.
    UrlInput(ThemeUrl),
    /// The user chose Fetch on the URL.
    FetchUrl,
    /// The user chose Import from file: the file dialog opens.
    PickFile,
    /// The text of the chosen file, `None` when it could not be read.
    File(Option<ThemeText>),
}

impl fmt::Debug for Message {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Message::ToggleEnabled(id, enabled) => f
                .debug_tuple("ToggleEnabled")
                .field(id)
                .field(enabled)
                .finish(),
            Message::MoveUp(id) => f.debug_tuple("MoveUp").field(id).finish(),
            Message::MoveDown(id) => f.debug_tuple("MoveDown").field(id).finish(),
            Message::RenameStart(id) => f.debug_tuple("RenameStart").field(id).finish(),
            Message::RenameInput(name) => f.debug_tuple("RenameInput").field(&name.len()).finish(),
            Message::RenameSave => f.write_str("RenameSave"),
            Message::RenameCancel => f.write_str("RenameCancel"),
            Message::EditStart(id) => f.debug_tuple("EditStart").field(id).finish(),
            Message::TokenName(index, token) => f
                .debug_tuple("TokenName")
                .field(index)
                .field(&token.len())
                .finish(),
            Message::TokenValue(index, value) => f
                .debug_tuple("TokenValue")
                .field(index)
                .field(&value.len())
                .finish(),
            Message::RemoveToken(index) => f.debug_tuple("RemoveToken").field(index).finish(),
            Message::AddToken => f.write_str("AddToken"),
            Message::SaveEdit => f.write_str("SaveEdit"),
            Message::CloseEdit => f.write_str("CloseEdit"),
            Message::DeleteAsk(id) => f.debug_tuple("DeleteAsk").field(id).finish(),
            Message::DeleteConfirm => f.write_str("DeleteConfirm"),
            Message::DeleteCancel => f.write_str("DeleteCancel"),
            Message::PasteInput(text) => f.debug_tuple("PasteInput").field(text).finish(),
            Message::ImportPaste => f.write_str("ImportPaste"),
            Message::UrlInput(url) => f.debug_tuple("UrlInput").field(url).finish(),
            Message::FetchUrl => f.write_str("FetchUrl"),
            Message::PickFile => f.write_str("PickFile"),
            Message::File(text) => f
                .debug_tuple("File")
                .field(&text.as_ref().map(|text| text.0.len()))
                .finish(),
        }
    }
}

/// The stacking of the enabled themes over the base tokens (see [`State::themed`]).
fn stack(base: &Tokens, themes: &[&CustomTheme]) -> Tokens {
    let mut tokens = custom::apply(base, themes);
    if themes.iter().any(|theme| theme.glass) {
        let colours = &mut tokens.colors;
        for colour in [
            &mut colours.bg_canvas_default,
            &mut colours.bg_subtle_primary,
            &mut colours.bg_subtle_secondary,
            &mut colours.bg_subtle_tertiary,
        ] {
            colour.a = GLASS_ALPHA;
        }
    }
    tokens
}

/// A name, trimmed, when it is usable: 1 to [`THEME_NAME_MAX_CHARS`] characters.
fn usable_name(name: &str) -> Option<String> {
    let name = name.trim();
    let count = name.chars().count();
    (1..=THEME_NAME_MAX_CHARS)
        .contains(&count)
        .then(|| name.to_owned())
}

/// A theme with the given overrides and no other settings, to ask about its token names.
fn with_overrides(overrides: Vec<TokenOverride>) -> CustomTheme {
    CustomTheme {
        id: String::new(),
        name: String::new(),
        author: String::new(),
        description: String::new(),
        overrides,
        background: None,
        glass: false,
        blurred_background: false,
    }
}

/// Whether the token name is one this app knows.
fn is_known(token: &str) -> bool {
    let theme = with_overrides(vec![TokenOverride {
        token: token.to_owned(),
        value: String::new(),
    }]);
    custom::unknown_tokens(&theme).is_empty()
}

/// The rows of the editor of a theme.
fn rows_of(theme: &CustomTheme) -> Vec<Row> {
    theme
        .overrides
        .iter()
        .map(|part| Row {
            token: part.token.clone(),
            value: part.value.clone(),
            ignored: !is_known(&part.token),
        })
        .collect()
}

/// The colour swatch of a token row: its colour, or none when the colour is not understood.
fn swatch<'a>(tokens: &Tokens, value: &str) -> Element<'a, Message> {
    let colour = custom::parse_color(value);
    let size = tokens.font.size_body_md;
    container(text(""))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .style(move |_| container::Style {
            background: colour.map(Background::Color),
            ..container::Style::default()
        })
        .into()
}

fn critical<'a>(tokens: &Tokens, line: String) -> Element<'a, Message> {
    text(line)
        .size(tokens.font.size_body_md)
        .color(tokens.colors.text_critical_primary)
        .into()
}

impl State {
    /// Called when the shell is entered (after login): forgets the previous session. The list is
    /// read when the Themes feature is on (see [`State::feature_changed`]).
    pub fn init(&mut self) {
        self.reset();
    }

    /// Forgets the session: the themes, the editor, the import and the requests in flight. The
    /// commands waiting to be sent are kept. A theme that was applied stops being applied.
    pub fn reset(&mut self) {
        let was_applying = self.is_applying();
        self.feature_on = false;
        self.themes = None;
        self.failed = false;
        self.pending.clear();
        self.latest = None;
        self.refetch = None;
        self.error = false;
        self.confirm_delete = None;
        self.renaming = None;
        self.rename_invalid = false;
        self.editing = None;
        self.import = Import::default();
        self.applied = None;
        if was_applying {
            self.intents.push(Intent::ThemeChanged);
        }
    }

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Takes the intents for the app.
    pub fn take_intents(&mut self) -> Vec<Intent> {
        std::mem::take(&mut self.intents)
    }

    /// Called when the Themes feature is switched on or off. The themes are read when it is on
    /// (the core refuses the theme commands while it is off). The applied themes change at once.
    pub fn feature_changed(&mut self, on: bool) {
        self.feature_on = on;
        if on {
            self.read();
        }
        self.changed();
    }

    /// Whether any theme is applied: the feature is on and an enabled theme reads.
    fn is_applying(&self) -> bool {
        self.feature_on
            && self
                .themes
                .iter()
                .flatten()
                .any(|slot| slot.stored.enabled && slot.parsed.is_some())
    }

    /// The applied themes changed: the stacked result is stale, and the app is told.
    fn changed(&mut self) {
        self.applied = None;
        self.intents.push(Intent::ThemeChanged);
    }

    /// Gives the base tokens the app uses, and keeps their stacked result. Called by the app
    /// whenever its appearance changes, and at start.
    pub fn set_base_tokens(&mut self, base: &Tokens) {
        self.applied = self
            .is_applying()
            .then(|| (base.clone(), self.stack_over(base)));
    }

    /// The tokens to show for `base`: the base with the enabled themes stacked over it, in list
    /// order. The base itself when the feature is off or no enabled theme reads.
    pub fn themed(&self, base: Tokens) -> Tokens {
        if !self.is_applying() {
            return base;
        }
        match &self.applied {
            Some((cached, tokens)) if *cached == base => tokens.clone(),
            _ => self.stack_over(&base),
        }
    }

    /// The enabled themes stacked over `base`.
    fn stack_over(&self, base: &Tokens) -> Tokens {
        let enabled: Vec<&CustomTheme> = self
            .themes
            .iter()
            .flatten()
            .filter(|slot| slot.stored.enabled)
            .filter_map(|slot| slot.parsed.as_ref())
            .collect();
        stack(base, &enabled)
    }

    /// The background of the applied themes: the last enabled theme with a gradient. File
    /// backgrounds are not shown (see the module note). `None` when no gradient applies.
    ///
    /// The app paints this gradient behind the shell. The shell paints its panes with
    /// `bg_canvas_default`, so the gradient shows only through translucent glass tokens: a
    /// glass theme sets that token's alpha below 1 (see `stack`), and the gradient then
    /// shows through the panes. An opaque theme hides it.
    pub fn background<'a, M: 'a>(&self) -> Option<Element<'a, M>> {
        if !self.is_applying() {
            return None;
        }
        let (from, to) = self
            .themes
            .iter()
            .flatten()
            .filter(|slot| slot.stored.enabled)
            .filter_map(|slot| slot.parsed.as_ref())
            .filter_map(|theme| match &theme.background {
                Some(custom::ThemeBackground::Gradient { from, to }) => {
                    Some((from.as_str(), to.as_str()))
                }
                _ => None,
            })
            .next_back()?;
        let from = custom::parse_color(from)?;
        let to = custom::parse_color(to)?;
        let linear = Linear::new(std::f32::consts::FRAC_PI_4 * 3.0)
            .add_stop(0.0, from)
            .add_stop(1.0, to);
        Some(
            container(text(""))
                .width(Length::Fill)
                .height(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(Background::Gradient(Gradient::Linear(linear))),
                    ..container::Style::default()
                })
                .into(),
        )
    }

    /// Whether `request` is a request of this mod still awaiting its answer.
    pub fn awaits(&self, request: RequestId) -> bool {
        self.pending.contains(&request)
            || self.latest == Some(request)
            || self.refetch == Some(request)
            || self.import.fetch == Some(request)
    }

    /// Queues the read of the themes; its answer is the latest request.
    fn read(&mut self) {
        let request = RequestId::next();
        self.latest = Some(request);
        self.outbox
            .push(Command::Extras(ExtrasCmd::GetThemes { request }));
    }

    /// Queues a change; its answer replaces the list when it is the latest request.
    fn queue_change(&mut self, make: impl FnOnce(RequestId) -> ExtrasCmd) {
        let request = RequestId::next();
        self.pending.push(request);
        self.latest = Some(request);
        self.error = false;
        self.outbox.push(Command::Extras(make(request)));
    }

    /// The identity of the applied themes: their order, switches and texts. A rename does not
    /// change it.
    fn applied_key(&self) -> Vec<(String, bool, String)> {
        self.themes
            .iter()
            .flatten()
            .map(|slot| {
                (
                    slot.stored.id.clone(),
                    slot.stored.enabled,
                    slot.stored.json.0.clone(),
                )
            })
            .collect()
    }

    /// Replaces the list. The applied themes are told to the app when they changed.
    fn set_list(&mut self, list: &[StoredTheme]) {
        let before = self.applied_key();
        self.themes = Some(list.iter().cloned().map(Slot::new).collect());
        self.failed = false;
        if self.applied_key() != before {
            self.changed();
        }
    }

    /// Answer to a read or a change of the themes. Only the latest request's answer replaces
    /// the list. A push (no request) replaces it only while no change is in flight, and an empty
    /// push (logout) always does.
    pub fn on_list(&mut self, request: Option<RequestId>, list: &[StoredTheme]) {
        match request {
            Some(request) => {
                self.pending.retain(|pending| *pending != request);
                if self.latest != Some(request) {
                    return;
                }
                if self.refetch == Some(request) {
                    self.refetch = None;
                }
            }
            None => {
                if !self.pending.is_empty() && !list.is_empty() {
                    return;
                }
            }
        }
        self.set_list(list);
    }

    /// Answer to a fetch of a theme URL: the text is imported.
    pub fn on_text(&mut self, request: RequestId, json: &ThemeText) {
        if self.import.fetch == Some(request) {
            self.import.fetch = None;
            self.import_text(&json.0);
        }
    }

    /// A request failed. A failed fetch shows its note. A failed change shows its error and
    /// queues one read, to show the stored list again; a failed read of that kind shows the list
    /// as not loaded.
    pub fn on_error(&mut self, request: RequestId, _kind: &ErrorKind) {
        self.pending.retain(|pending| *pending != request);
        if self.import.fetch == Some(request) {
            self.import.fetch = None;
            self.import.note = Some(ImportNote::Fetch);
            return;
        }
        if self.refetch == Some(request) {
            self.refetch = None;
            self.themes = None;
            self.failed = true;
            // The list is not known any more: nothing is applied, the app shows the base.
            self.changed();
            return;
        }
        if self.latest == Some(request) {
            self.error = true;
            self.read();
            self.refetch = self.latest;
        }
    }

    /// The slot of a theme, by ID.
    fn slot_mut(&mut self, id: &str) -> Option<&mut Slot> {
        self.themes
            .as_mut()?
            .iter_mut()
            .find(|slot| slot.stored.id == id)
    }

    /// Whether `id` is a user theme (not bundled, so it can be renamed, edited and deleted).
    fn is_user(&self, id: &str) -> bool {
        self.themes
            .iter()
            .flatten()
            .any(|slot| slot.stored.id == id && !slot.stored.bundled)
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) {
        match message {
            Message::ToggleEnabled(id, enabled) => self.set_enabled(id, enabled),
            Message::MoveUp(id) => self.move_theme(id, true),
            Message::MoveDown(id) => self.move_theme(id, false),
            Message::RenameStart(id) => {
                if let Some(slot) = self
                    .themes
                    .iter()
                    .flatten()
                    .find(|slot| slot.stored.id == id && !slot.stored.bundled)
                {
                    self.renaming = Some((id, slot.stored.name.clone()));
                    self.rename_invalid = false;
                }
            }
            Message::RenameInput(name) => {
                if let Some((_, typed)) = &mut self.renaming {
                    *typed = name;
                }
            }
            Message::RenameSave => self.save_rename(),
            Message::RenameCancel => {
                self.renaming = None;
                self.rename_invalid = false;
            }
            Message::EditStart(id) => self.open_editor(&id),
            Message::TokenName(index, token) => {
                if let Some(row) = self.editing.as_mut().and_then(|e| e.rows.get_mut(index)) {
                    row.ignored = !token.trim().is_empty() && !is_known(token.trim());
                    row.token = token;
                }
            }
            Message::TokenValue(index, value) => {
                if let Some(row) = self.editing.as_mut().and_then(|e| e.rows.get_mut(index)) {
                    row.value = value;
                }
            }
            Message::RemoveToken(index) => {
                if let Some(editor) = &mut self.editing
                    && index < editor.rows.len()
                {
                    editor.rows.remove(index);
                }
            }
            Message::AddToken => {
                if let Some(editor) = &mut self.editing {
                    editor.rows.push(Row {
                        token: String::new(),
                        value: String::new(),
                        ignored: false,
                    });
                }
            }
            Message::SaveEdit => self.save_edit(),
            Message::CloseEdit => self.editing = None,
            Message::DeleteAsk(id) => {
                if self.is_user(&id) {
                    self.confirm_delete = Some(id);
                }
            }
            Message::DeleteConfirm => {
                if let Some(id) = self.confirm_delete.take() {
                    self.delete(id);
                }
            }
            Message::DeleteCancel => self.confirm_delete = None,
            Message::PasteInput(text) => self.import.paste = text.0,
            Message::ImportPaste => {
                let text = self.import.paste.clone();
                self.import_text(&text);
            }
            Message::UrlInput(url) => self.import.url = url.0,
            Message::FetchUrl => self.fetch_url(),
            Message::PickFile => self.intents.push(Intent::PickThemeFile),
            Message::File(Some(text)) => self.import_text(&text.0),
            Message::File(None) => self.import.note = Some(ImportNote::Read),
        }
    }

    /// Switches a theme on or off. The change shows at once and is sent.
    fn set_enabled(&mut self, id: String, enabled: bool) {
        let Some(slot) = self.slot_mut(&id) else {
            return;
        };
        if slot.stored.enabled == enabled {
            return;
        }
        slot.stored.enabled = enabled;
        self.changed();
        self.queue_change(|request| ExtrasCmd::SetThemeEnabled {
            request,
            id,
            enabled,
        });
    }

    /// Moves a theme one place up or down. The change shows at once and is sent.
    fn move_theme(&mut self, id: String, up: bool) {
        let Some(list) = self.themes.as_mut() else {
            return;
        };
        let Some(index) = list.iter().position(|slot| slot.stored.id == id) else {
            return;
        };
        let target = if up {
            index.checked_sub(1)
        } else {
            index.checked_add(1).filter(|target| *target < list.len())
        };
        let Some(target) = target else {
            return;
        };
        list.swap(index, target);
        self.changed();
        let position = u32::try_from(target).unwrap_or(u32::MAX);
        self.queue_change(|request| ExtrasCmd::MoveTheme {
            request,
            id,
            position,
        });
    }

    /// Saves the rename typed. A name that is not usable is kept on the form, with a note.
    fn save_rename(&mut self) {
        let Some((id, typed)) = self.renaming.clone() else {
            return;
        };
        let Some(name) = usable_name(&typed) else {
            self.rename_invalid = true;
            return;
        };
        self.renaming = None;
        self.rename_invalid = false;
        self.queue_change(|request| ExtrasCmd::RenameTheme { request, id, name });
    }

    /// Opens the token editor of a user theme that reads.
    fn open_editor(&mut self, id: &str) {
        if !self.is_user(id) {
            return;
        }
        let Some(base) = self
            .themes
            .iter()
            .flatten()
            .find(|slot| slot.stored.id == id)
            .and_then(|slot| slot.parsed.clone())
        else {
            return;
        };
        self.editing = Some(Editor {
            id: id.to_owned(),
            rows: rows_of(&base),
            base,
            note: None,
        });
        self.renaming = None;
        self.confirm_delete = None;
    }

    /// Saves the token editor: every colour must be understood, and a token name this app does
    /// not know is saved and ignored. Nothing is sent when a colour is wrong.
    fn save_edit(&mut self) {
        let Some(editor) = self.editing.as_mut() else {
            return;
        };
        let mut overrides = Vec::new();
        for row in &editor.rows {
            let token = row.token.trim();
            let value = row.value.trim();
            if token.is_empty() && value.is_empty() {
                continue;
            }
            if token.is_empty() || custom::parse_color(value).is_none() {
                editor.note = Some(EditNote::Colour);
                return;
            }
            overrides.push(TokenOverride {
                token: token.to_owned(),
                value: value.to_owned(),
            });
        }
        if overrides.is_empty() {
            editor.note = Some(EditNote::Empty);
            return;
        }
        let theme = CustomTheme {
            overrides,
            ..editor.base.clone()
        };
        let id = editor.id.clone();
        match custom::to_json(&theme) {
            Ok(json) if json.len() > THEME_MAX_BYTES => {
                editor.note = Some(EditNote::TooLarge);
            }
            Ok(json) => {
                self.editing = None;
                self.queue_change(|request| ExtrasCmd::UpdateThemeJson {
                    request,
                    id,
                    json: ThemeText(json),
                });
            }
            Err(ThemeError::Write(_)) => editor.note = Some(EditNote::Failed),
            // `to_json` only fails by writing: no other error reaches here.
            Err(_) => editor.note = Some(EditNote::Failed),
        }
    }

    /// Deletes a user theme. Its editor, rename and confirm are closed with it.
    fn delete(&mut self, id: String) {
        if !self.is_user(&id) {
            return;
        }
        if let Some(list) = self.themes.as_mut() {
            list.retain(|slot| slot.stored.id != id);
        }
        if self.editing.as_ref().is_some_and(|editor| editor.id == id) {
            self.editing = None;
        }
        if self
            .renaming
            .as_ref()
            .is_some_and(|(renamed, _)| *renamed == id)
        {
            self.renaming = None;
        }
        self.changed();
        self.queue_change(|request| ExtrasCmd::DeleteTheme { request, id });
    }

    /// Reads the text of a theme and adds it, disabled, after the others. JSON is read as it is;
    /// CSS is read for its colour tokens, and converted to JSON.
    fn import_text(&mut self, text: &str) {
        self.import.note = None;
        match read_text(text) {
            Ok((json, theme)) => {
                let name =
                    usable_name(&theme.name).unwrap_or_else(|| t!("w10-themes-default-name"));
                self.import.note = Some(ImportNote::Ignored {
                    count: custom::unknown_tokens(&theme).len(),
                    css: !is_json(text),
                });
                self.import.paste.clear();
                self.queue_change(|request| ExtrasCmd::AddTheme {
                    request,
                    name,
                    json: ThemeText(json),
                });
            }
            Err(note) => self.import.note = Some(note),
        }
    }

    /// Fetches the theme at the URL typed. Only an `https://` URL is sent.
    fn fetch_url(&mut self) {
        let url = self.import.url.trim().to_owned();
        if !url.starts_with("https://") {
            self.import.note = Some(ImportNote::Fetch);
            return;
        }
        let request = RequestId::next();
        self.import.fetch = Some(request);
        self.import.note = None;
        self.outbox.push(Command::Extras(ExtrasCmd::FetchThemeUrl {
            request,
            url: ThemeUrl(url),
        }));
    }

    /// Renders the Themes page: the list, or the token editor when open.
    pub fn view<'a>(&self, tokens: &Tokens) -> Element<'a, Message> {
        if let Some(editor) = &self.editing {
            return self.editor_view(tokens, editor);
        }
        let colours = &tokens.colors;
        let mut lines: Vec<Element<'a, Message>> = vec![
            text(t!("w10-themes-intro"))
                .size(tokens.font.size_body_md)
                .color(colours.text_secondary)
                .into(),
        ];
        match &self.themes {
            Some(list) if list.is_empty() => lines.push(
                text(t!("w10-themes-empty"))
                    .size(tokens.font.size_body_md)
                    .color(colours.text_secondary)
                    .into(),
            ),
            Some(list) => {
                for (index, slot) in list.iter().enumerate() {
                    lines.push(self.theme_block(tokens, index, list.len(), slot));
                }
            }
            None if self.failed => lines.push(critical(tokens, t!("w10-themes-failed"))),
            None => lines.push(
                text(t!("w10-themes-loading"))
                    .size(tokens.font.size_body_md)
                    .color(colours.text_secondary)
                    .into(),
            ),
        }
        if self.error {
            lines.push(critical(tokens, t!("w10-themes-action-failed")));
        }
        lines.push(self.import_view(tokens));
        scrollable(column(lines).spacing(tokens.space.x4).width(Length::Fill))
            .width(Length::Fill)
            .into()
    }

    /// One theme of the list: its switch, its move buttons, and for a user theme its actions.
    fn theme_block<'a>(
        &self,
        tokens: &Tokens,
        index: usize,
        count: usize,
        slot: &Slot,
    ) -> Element<'a, Message> {
        let id = slot.stored.id.clone();
        let switch_id = id.clone();
        let switch = toggle(
            slot.stored.name.clone(),
            slot.stored.enabled,
            Some(move |on: bool| Message::ToggleEnabled(switch_id.clone(), on)),
        );
        let up = t!("w10-themes-up");
        let down = t!("w10-themes-down");
        let mut actions: Vec<Element<'a, Message>> = vec![
            button::labelled(
                button::secondary(&up, (index > 0).then(|| Message::MoveUp(id.clone()))),
                &up,
            ),
            button::labelled(
                button::secondary(
                    &down,
                    (index + 1 < count).then(|| Message::MoveDown(id.clone())),
                ),
                &down,
            ),
        ];
        let mut lines: Vec<Element<'a, Message>> = vec![switch];
        if slot.stored.bundled {
            lines.push(
                text(t!("w10-themes-bundled"))
                    .size(tokens.font.size_body_sm)
                    .color(tokens.colors.text_secondary)
                    .into(),
            );
        } else {
            let edit = t!("w10-themes-edit");
            let rename = t!("w10-themes-rename");
            let delete = t!("w10-themes-delete");
            actions.push(button::labelled(
                button::secondary(
                    &edit,
                    slot.parsed.as_ref().map(|_| Message::EditStart(id.clone())),
                ),
                &edit,
            ));
            actions.push(button::labelled(
                button::secondary(&rename, Some(Message::RenameStart(id.clone()))),
                &rename,
            ));
            actions.push(button::labelled(
                button::destructive_secondary(&delete, Some(Message::DeleteAsk(id.clone()))),
                &delete,
            ));
            if slot.parsed.is_none() {
                lines.push(critical(tokens, t!("w10-themes-unreadable")));
            }
            if let Some((renamed, typed)) = &self.renaming
                && *renamed == id
            {
                let label = t!("w10-themes-name");
                lines.push(
                    text_field(Some(label.as_str()), typed, &label, Message::RenameInput).into(),
                );
                if self.rename_invalid {
                    lines.push(critical(tokens, t!("w10-themes-rename-invalid")));
                }
                let save = t!("w10-themes-save");
                let cancel = t!("w10-themes-cancel");
                lines.push(
                    row![
                        button::labelled(button::primary(&save, Some(Message::RenameSave)), &save),
                        button::labelled(
                            button::secondary(&cancel, Some(Message::RenameCancel)),
                            &cancel
                        ),
                    ]
                    .spacing(tokens.space.x2)
                    .into(),
                );
            }
            if self.confirm_delete.as_deref() == Some(id.as_str()) {
                let yes = t!("w10-themes-delete-yes");
                let no = t!("w10-themes-cancel");
                lines.push(
                    text(t!("w10-themes-delete-confirm"))
                        .size(tokens.font.size_body_sm)
                        .color(tokens.colors.text_critical_primary)
                        .into(),
                );
                lines.push(
                    row![
                        button::labelled(
                            button::destructive_primary(&yes, Some(Message::DeleteConfirm)),
                            &yes
                        ),
                        button::labelled(button::secondary(&no, Some(Message::DeleteCancel)), &no),
                    ]
                    .spacing(tokens.space.x2)
                    .into(),
                );
            }
        }
        lines.push(row(actions).spacing(tokens.space.x2).into());
        if let Some(theme) = &slot.parsed
            && !theme.description.is_empty()
        {
            lines.push(
                text(theme.description.clone())
                    .size(tokens.font.size_body_sm)
                    .color(tokens.colors.text_secondary)
                    .width(Length::Fill)
                    .into(),
            );
        }
        column(lines)
            .spacing(tokens.space.x1)
            .width(Length::Fill)
            .into()
    }

    /// The token editor: the rows, Add token, the note, Save and Cancel.
    fn editor_view<'a>(&self, tokens: &Tokens, editor: &Editor) -> Element<'a, Message> {
        let colours = &tokens.colors;
        let mut lines: Vec<Element<'a, Message>> = vec![
            text(t!("w10-themes-edit-title"))
                .size(tokens.font.size_heading_sm)
                .color(colours.text_primary)
                .into(),
            text(t!("w10-themes-edit-intro"))
                .size(tokens.font.size_body_sm)
                .color(colours.text_secondary)
                .into(),
        ];
        let token_placeholder = t!("w10-themes-token-placeholder");
        let value_placeholder = t!("w10-themes-value-placeholder");
        let ignored = t!("w10-themes-ignored");
        for (index, row_data) in editor.rows.iter().enumerate() {
            let mut cells: Vec<Element<'a, Message>> = vec![
                text_field(None, &row_data.token, &token_placeholder, move |token| {
                    Message::TokenName(index, token)
                })
                .width(Length::FillPortion(3))
                .into(),
                text_field(None, &row_data.value, &value_placeholder, move |value| {
                    Message::TokenValue(index, value)
                })
                .width(Length::FillPortion(2))
                .into(),
                swatch(tokens, &row_data.value),
            ];
            if row_data.ignored {
                cells.push(
                    text(ignored.clone())
                        .size(tokens.font.size_body_sm)
                        .color(colours.text_secondary)
                        .into(),
                );
            }
            let remove = t!("w10-themes-remove-token");
            cells.push(button::labelled(
                button::secondary(&remove, Some(Message::RemoveToken(index))),
                &remove,
            ));
            lines.push(row(cells).spacing(tokens.space.x2).into());
        }
        let add = t!("w10-themes-add-token");
        lines.push(button::labelled(
            button::secondary(&add, Some(Message::AddToken)),
            &add,
        ));
        match editor.note {
            Some(EditNote::Colour) => lines.push(critical(tokens, t!("w10-themes-err-colour"))),
            Some(EditNote::Empty) => lines.push(critical(tokens, t!("w10-themes-err-empty"))),
            Some(EditNote::TooLarge) => {
                lines.push(critical(tokens, t!("w10-themes-err-too-large")))
            }
            Some(EditNote::Failed) => lines.push(critical(tokens, t!("w10-themes-err-save"))),
            None => {}
        }
        let save = t!("w10-themes-save");
        let cancel = t!("w10-themes-cancel");
        lines.push(
            row![
                button::labelled(button::primary(&save, Some(Message::SaveEdit)), &save),
                button::labelled(
                    button::secondary(&cancel, Some(Message::CloseEdit)),
                    &cancel
                ),
            ]
            .spacing(tokens.space.x2)
            .into(),
        );
        scrollable(column(lines).spacing(tokens.space.x4).width(Length::Fill))
            .width(Length::Fill)
            .into()
    }

    /// The import: the note on what is used from a CSS theme, the pasted text, the file, and
    /// the URL, with the note of the last import.
    fn import_view<'a>(&self, tokens: &Tokens) -> Element<'a, Message> {
        let colours = &tokens.colors;
        let mut lines: Vec<Element<'a, Message>> = vec![
            text(t!("w10-themes-import-title"))
                .size(tokens.font.size_heading_sm)
                .color(colours.text_primary)
                .into(),
            text(t!("w10-themes-css-note"))
                .size(tokens.font.size_body_sm)
                .color(colours.text_secondary)
                .into(),
        ];
        let paste_placeholder = t!("w10-themes-paste-placeholder");
        lines.push(
            text_field(None, &self.import.paste, &paste_placeholder, |text| {
                Message::PasteInput(ThemeText(text))
            })
            .into(),
        );
        let import = t!("w10-themes-import");
        let pick = t!("w10-themes-pick-file");
        lines.push(
            row![
                button::labelled(
                    button::primary(&import, Some(Message::ImportPaste)),
                    &import
                ),
                button::labelled(button::secondary(&pick, Some(Message::PickFile)), &pick),
            ]
            .spacing(tokens.space.x2)
            .into(),
        );
        let url_label = t!("w10-themes-url");
        let url_placeholder = t!("w10-themes-url-placeholder");
        lines.push(
            text_field(
                Some(url_label.as_str()),
                &self.import.url,
                &url_placeholder,
                |url| Message::UrlInput(ThemeUrl(url)),
            )
            .into(),
        );
        let fetch = t!("w10-themes-fetch");
        lines.push(button::labelled(
            button::secondary(&fetch, Some(Message::FetchUrl)),
            &fetch,
        ));
        let note = match self.import.note {
            Some(ImportNote::Invalid) => Some(t!("w10-themes-import-invalid")),
            Some(ImportNote::TooLarge) => Some(t!("w10-themes-import-too-large")),
            Some(ImportNote::Read) => Some(t!("w10-themes-import-read")),
            Some(ImportNote::Fetch) => Some(t!("w10-themes-import-fetch")),
            Some(ImportNote::Ignored { .. }) | None => None,
        };
        if let Some(note) = note {
            lines.push(critical(tokens, note));
        }
        if let Some(ImportNote::Ignored { count, css }) = self.import.note {
            lines.push(
                text(t!("w10-themes-import-ignored", count = count.to_string()))
                    .size(tokens.font.size_body_sm)
                    .color(colours.text_secondary)
                    .into(),
            );
            if css {
                lines.push(
                    text(t!("w10-themes-css-note"))
                        .size(tokens.font.size_body_sm)
                        .color(colours.text_secondary)
                        .into(),
                );
            }
        }
        column(lines)
            .spacing(tokens.space.x2)
            .width(Length::Fill)
            .into()
    }
}

/// Whether an imported text is JSON (it starts with `{`); otherwise it is read as CSS.
fn is_json(text: &str) -> bool {
    text.trim_start().starts_with('{')
}

/// Reads an imported text as a theme: JSON when it starts with `{`, else CSS. Returns the JSON
/// text to store and the theme read. A CSS theme keeps only its colour tokens.
fn read_text(text: &str) -> Result<(String, CustomTheme), ImportNote> {
    if text.len() > THEME_MAX_BYTES {
        return Err(ImportNote::TooLarge);
    }
    if is_json(text) {
        let theme = custom::from_json(text).map_err(|_| ImportNote::Invalid)?;
        return Ok((text.to_owned(), theme));
    }
    let theme = css::from_css(text, String::new()).map_err(|_| ImportNote::Invalid)?;
    let json = custom::to_json(&theme).map_err(|_| ImportNote::Invalid)?;
    Ok((json, theme))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{Mode, Variant};
    use lattice_core::api::extras::is_bundled_theme;

    fn light() -> Tokens {
        Tokens::for_mode(Mode::Light, Variant::Light, false)
    }

    const USER_JSON: &str = r##"{"id":"user-a","name":"Mine","overrides":[{"token":"cpd-color-bg-canvas-default","value":"#111"}]}"##;
    const GLASS_JSON: &str = r##"{"id":"user-g","name":"Glass","glass":true,"overrides":[{"token":"cpd-color-bg-canvas-default","value":"#222"}]}"##;

    fn stored(id: &str, name: &str, enabled: bool, bundled: bool, json: &str) -> StoredTheme {
        StoredTheme {
            id: id.to_owned(),
            name: name.to_owned(),
            enabled,
            bundled,
            json: ThemeText(json.to_owned()),
        }
    }

    fn user(enabled: bool) -> StoredTheme {
        stored("user-a", "Mine", enabled, false, USER_JSON)
    }

    fn on_feature() -> State {
        let mut state = State::default();
        state.feature_changed(true);
        state
    }

    fn loaded(list: &[StoredTheme]) -> State {
        let mut state = on_feature();
        state.on_list(None, list);
        state.take_intents();
        state.take_outbox();
        state
    }

    fn last_command(state: &mut State) -> ExtrasCmd {
        let mut outbox = state.take_outbox();
        let Some(Command::Extras(cmd)) = outbox.pop() else {
            panic!("a command was expected");
        };
        cmd
    }

    fn request_of(cmd: &ExtrasCmd) -> RequestId {
        match cmd {
            ExtrasCmd::SetThemeEnabled { request, .. }
            | ExtrasCmd::MoveTheme { request, .. }
            | ExtrasCmd::RenameTheme { request, .. }
            | ExtrasCmd::UpdateThemeJson { request, .. }
            | ExtrasCmd::DeleteTheme { request, .. }
            | ExtrasCmd::AddTheme { request, .. }
            | ExtrasCmd::GetThemes { request }
            | ExtrasCmd::FetchThemeUrl { request, .. } => *request,
            other => panic!("no request in {other:?}"),
        }
    }

    #[test]
    fn themed_is_the_base_when_the_feature_is_off() {
        let mut state = loaded(&[user(true)]);
        state.feature_changed(false);
        let base = light();
        assert_eq!(state.themed(base.clone()), base);
    }

    #[test]
    fn themed_is_the_base_without_an_enabled_theme() {
        let state = loaded(&[user(false)]);
        let base = light();
        assert_eq!(state.themed(base.clone()), base);
    }

    #[test]
    fn an_enabled_theme_changes_its_token() {
        let state = loaded(&[user(true)]);
        let base = light();
        let tokens = state.themed(base.clone());
        assert_eq!(
            tokens.colors.bg_canvas_default,
            custom::parse_color("#111").expect("a colour")
        );
        assert_ne!(tokens, base);
    }

    #[test]
    fn the_cached_stacking_equals_a_fresh_one() {
        let mut state = loaded(&[user(true)]);
        let base = light();
        let fresh = state.themed(base.clone());
        state.set_base_tokens(&base);
        assert_eq!(state.themed(base), fresh);
    }

    #[test]
    fn glass_sets_the_panels_alpha() {
        let state = loaded(&[stored("user-g", "Glass", true, false, GLASS_JSON)]);
        let tokens = state.themed(light());
        assert_eq!(tokens.colors.bg_canvas_default.a, GLASS_ALPHA);
        assert_eq!(tokens.colors.bg_subtle_primary.a, GLASS_ALPHA);
        assert!(tokens.colors.bg_canvas_default.a < 1.0);
    }

    #[test]
    fn switching_a_theme_pushes_the_change_once() {
        let mut state = loaded(&[user(false)]);
        state.feature_changed(true);
        state.take_intents();
        state.update(Message::ToggleEnabled("user-a".to_owned(), true));
        assert_eq!(state.take_intents(), vec![Intent::ThemeChanged]);
        assert!(state.themes.is_some());
        let request = request_of(&last_command(&mut state));
        state.on_list(Some(request), &[user(true)]);
        assert!(state.take_intents().is_empty());
    }

    #[test]
    fn a_rename_pushes_nothing() {
        let mut state = loaded(&[user(true)]);
        state.update(Message::RenameStart("user-a".to_owned()));
        state.update(Message::RenameInput("Other".to_owned()));
        state.update(Message::RenameSave);
        assert!(state.take_intents().is_empty());
    }

    #[test]
    fn a_push_waits_while_a_change_is_in_flight() {
        let mut state = loaded(&[user(false)]);
        state.update(Message::ToggleEnabled("user-a".to_owned(), true));
        state.on_list(None, &[user(false)]);
        assert!(state.themed(light()) != light());
    }

    #[test]
    fn an_older_answer_is_ignored() {
        let mut state = loaded(&[user(false)]);
        state.update(Message::ToggleEnabled("user-a".to_owned(), true));
        let first = request_of(&last_command(&mut state));
        state.update(Message::ToggleEnabled("user-a".to_owned(), false));
        state.take_outbox();
        state.on_list(Some(first), &[user(true)]);
        assert!(!state.is_applying());
    }

    #[test]
    fn a_failed_change_queues_one_read_and_a_failed_read_stops() {
        let mut state = loaded(&[user(false)]);
        state.update(Message::ToggleEnabled("user-a".to_owned(), true));
        let failed = request_of(&last_command(&mut state));
        state.on_error(failed, &ErrorKind::Other(String::new()));
        let refetch = request_of(&last_command(&mut state));
        assert!(state.outbox.is_empty());
        state.on_error(refetch, &ErrorKind::Other(String::new()));
        assert!(state.outbox.is_empty());
        assert!(state.themes.is_none());
    }

    #[test]
    fn a_failed_refetch_falls_back_to_the_base_and_pushes_the_change() {
        let mut state = loaded(&[user(false)]);
        state.update(Message::ToggleEnabled("user-a".to_owned(), true));
        state.take_intents();
        let failed = request_of(&last_command(&mut state));
        state.on_error(failed, &ErrorKind::Other(String::new()));
        let refetch = request_of(&last_command(&mut state));
        state.on_error(refetch, &ErrorKind::Other(String::new()));
        assert!(state.take_intents().contains(&Intent::ThemeChanged));
        assert_eq!(state.themed(light()), light());
    }

    #[test]
    fn an_import_reports_the_unknown_tokens_it_ignores() {
        let json = r##"{"id":"x","name":"Pasted","overrides":[{"token":"cpd-color-bg-canvas-default","value":"#111"},{"token":"cpd-color-nope","value":"#111"}]}"##;
        let mut state = loaded(&[]);
        state.update(Message::PasteInput(ThemeText(json.to_owned())));
        state.update(Message::ImportPaste);
        assert!(matches!(
            state.import.note,
            Some(ImportNote::Ignored {
                count: 1,
                css: false
            })
        ));
    }

    #[test]
    fn a_css_import_is_flagged_for_the_css_note() {
        let css = "/* @name Warm */\n:root { --cpd-color-bg-canvas-default: #123; }";
        let mut state = loaded(&[]);
        state.update(Message::PasteInput(ThemeText(css.to_owned())));
        state.update(Message::ImportPaste);
        assert!(matches!(
            state.import.note,
            Some(ImportNote::Ignored { css: true, .. })
        ));
    }

    #[test]
    fn a_bundled_theme_has_no_editor() {
        let mut state = loaded(&[stored("bundled:oled", "OLED", true, true, "")]);
        state.update(Message::EditStart("bundled:oled".to_owned()));
        assert!(state.editing.is_none());
        state.update(Message::DeleteAsk("bundled:oled".to_owned()));
        assert!(state.confirm_delete.is_none());
        assert!(is_bundled_theme("bundled:oled"));
    }

    #[test]
    fn delete_needs_a_second_confirm() {
        let mut state = loaded(&[user(false)]);
        state.update(Message::DeleteAsk("user-a".to_owned()));
        assert_eq!(state.themes.as_ref().map(Vec::len), Some(1));
        state.update(Message::DeleteConfirm);
        assert_eq!(state.themes.as_ref().map(Vec::len), Some(0));
    }

    #[test]
    fn a_wrong_colour_is_not_saved() {
        let mut state = loaded(&[user(true)]);
        state.update(Message::EditStart("user-a".to_owned()));
        state.update(Message::TokenValue(0, "not a colour".to_owned()));
        state.update(Message::SaveEdit);
        assert!(state.editing.is_some());
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn an_unknown_token_is_saved_and_flagged() {
        let mut state = loaded(&[user(true)]);
        state.update(Message::EditStart("user-a".to_owned()));
        state.update(Message::TokenName(0, "cpd-color-nope".to_owned()));
        assert!(state.editing.as_ref().is_some_and(|e| e.rows[0].ignored));
        state.update(Message::SaveEdit);
        assert!(matches!(
            last_command(&mut state),
            ExtrasCmd::UpdateThemeJson { .. }
        ));
    }

    #[test]
    fn a_css_paste_is_read_as_a_theme() {
        let css = "/* @name Warm */\n:root { --cpd-color-bg-canvas-default: #123; }";
        let (json, theme) = read_text(css).expect("a CSS theme");
        assert!(!json.is_empty());
        assert_eq!(theme.name, "Warm");
    }

    #[test]
    fn a_text_that_is_not_a_theme_is_refused() {
        assert_eq!(read_text("hello"), Err(ImportNote::Invalid));
        let big = " ".repeat(THEME_MAX_BYTES + 1);
        assert_eq!(read_text(&big), Err(ImportNote::TooLarge));
    }

    #[test]
    fn logout_forgets_the_list_and_stops_applying() {
        let mut state = loaded(&[user(true)]);
        assert!(state.is_applying());
        state.reset();
        assert!(!state.is_applying());
        assert!(state.themes.is_none());
    }

    #[test]
    fn the_debug_output_shows_no_theme_text() {
        let state = loaded(&[user(true)]);
        let shown = format!("{state:?}");
        assert!(!shown.contains("Mine"), "{shown}");
        assert!(!shown.contains("#111"), "{shown}");
    }

    #[test]
    fn the_message_debug_shows_no_typed_text() {
        let secret = "secret-typed-text";
        let messages = [
            Message::PasteInput(ThemeText(secret.to_owned())),
            Message::UrlInput(ThemeUrl(secret.to_owned())),
            Message::RenameInput(secret.to_owned()),
            Message::TokenName(0, secret.to_owned()),
            Message::TokenValue(0, secret.to_owned()),
            Message::File(Some(ThemeText(secret.to_owned()))),
        ];
        for message in messages {
            let shown = format!("{message:?}");
            assert!(!shown.contains(secret), "{shown}");
        }
    }
}
