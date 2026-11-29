//! The Themes mod (W10.13b): the account's themes in list order, each with its switch, its
//! position, and for a user theme a rename, an edit of its token overrides and a delete. The
//! import takes a theme from a file, a URL or pasted text (JSON or CSS).
//!
//! The applied themes are stacked over the base tokens by [`State::themed`]. A theme is parsed
//! when the list arrives, not at each use: a bundled theme is resolved by its ID from
//! [`custom::bundled`], a user theme is read from its stored text. [`State::set_base_tokens`]
//! keeps the stacked result for the base the app uses, so a frame does not stack again.
//!
//! The background of a theme is its image file (the core gives its path, see
//! [`StoredTheme::background`]) or, failing that, its gradient. The last enabled theme with a
//! background gives the one shown. The image is decoded once per path, into a handle kept by the
//! state. A file background set on the theme JSON itself is not shown.
//!
//! A theme from an image is added with its palette, then its background file is set on it: the
//! core answers the add with the list, and the new theme is the last user theme of that list.
//!
//! The theme text is never logged: [`StoredTheme`] and [`ThemeText`] print their length only,
//! and the messages and state of this module print lengths for the typed text.

use std::fmt;
use std::path::PathBuf;

use crate::theme::fonts::text;
use iced::gradient::Linear;
use iced::widget::image::Handle;
use iced::widget::{column, container, row};
use iced::{Alignment, Background, ContentFit, Element, Gradient, Length};
use lattice_core::api::extras::{
    StoredTheme, THEME_MAX_BYTES, THEME_NAME_MAX_CHARS, ThemeImage, ThemeText, ThemeUrl,
};
use lattice_core::api::{Command, ErrorKind, ExtrasCmd, RequestId};

use super::Intent;
use crate::t;
use crate::theme::Tokens;
use crate::theme::custom::image::{PrepareError, Prepared};
use crate::theme::custom::{self, CustomTheme, ThemeError, TokenOverride, css, element};
use crate::widgets::button;
use crate::widgets::checkbox::checkbox;
use crate::widgets::scroll;
use crate::widgets::text_field::text_field;
use crate::widgets::toggle::toggle;

mod state;
mod update;
mod view;

use self::state::{is_known, rows_of, usable_name};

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
    /// The image cannot be read as a picture, or its theme cannot be made.
    ImageInvalid,
    /// The image file is larger than the app takes.
    ImageTooLarge,
    /// The theme of the image was added, but its background was not saved.
    ImageBackgroundFailed,
    /// No image was chosen in the dialog.
    ImageCancelled,
    /// The theme of the image was not saved (its add failed): nothing was added.
    ImageAddFailed,
}

/// Where the "From image" import is. One image at a time: while it is not idle, and while the
/// theme it made (or its background) is being saved, another image is not taken.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ImageState {
    /// No image is being taken.
    #[default]
    Idle,
    /// The file dialog is open.
    Picking,
    /// The chosen file is being read and prepared.
    Preparing,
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
    /// Whether the image taken next is blurred for the background.
    blurred: bool,
}

impl fmt::Debug for Import {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Import")
            .field("paste_len", &self.paste.len())
            .field("url_len", &self.url.len())
            .field("fetch", &self.fetch)
            .field("note", &self.note)
            .field("blurred", &self.blurred)
            .finish()
    }
}

/// A theme made from an image, waiting for its background. The add is answered first; then the
/// background is set on the theme the add made.
struct Staged {
    /// The request of the add.
    add: RequestId,
    /// The IDs of the themes the list had when the add was sent.
    before: Vec<String>,
    /// The background to set. Its `Debug` prints the size only.
    image: ThemeImage,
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
    /// The theme made from an image whose add is in flight, until its background is set.
    staged: Option<Staged>,
    /// The request of the background being set on a theme made from an image.
    background: Option<RequestId>,
    /// Where the "From image" import is (see [`ImageState`]).
    image: ImageState,
    /// The stacked tokens of the base the app last gave to [`State::set_base_tokens`].
    applied: Option<(Tokens, Tokens)>,
    /// The background images of the themes, one handle per path, kept so a frame does not decode
    /// the file again.
    images: Vec<(PathBuf, Handle)>,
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
            .field("staged", &self.staged.as_ref().map(|staged| staged.add))
            .field("background", &self.background)
            .field("image", &self.image)
            .field("applied", &self.applied.is_some())
            .field("images_len", &self.images.len())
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
    /// The user chose From image: the image dialog opens.
    PickImage,
    /// The user switched the blurred background on or off for the next image.
    BlurToggle(bool),
    /// The image chosen was prepared (or could not be): its theme is added.
    ImagePrepared(Result<Prepared, PrepareError>),
    /// The file dialog returned an image, which is being prepared.
    ImageStarted,
    /// The file dialog returned nothing: no image is taken.
    ImageCancelled,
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
            Message::PickImage => f.write_str("PickImage"),
            Message::BlurToggle(on) => f.debug_tuple("BlurToggle").field(on).finish(),
            Message::ImagePrepared(result) => f.debug_tuple("ImagePrepared").field(result).finish(),
            Message::ImageStarted => f.write_str("ImageStarted"),
            Message::ImageCancelled => f.write_str("ImageCancelled"),
        }
    }
}

/// The background shown behind the shell: the image file of a theme, or its gradient.
enum Backdrop<'a> {
    /// The background file of a theme, as the core stores it.
    Image(&'a PathBuf),
    /// The two colours of a gradient.
    Gradient(&'a str, &'a str),
}

#[cfg(test)]
mod tests;
