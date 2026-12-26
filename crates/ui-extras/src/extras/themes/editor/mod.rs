//! The theme editor: a panel beside the app, which follows each change at once. The colours are
//! asked for in plain words (background, text, accent, links); the tokens are the Advanced part.
//!
//! What is edited is a [`Draft`]. It is shown over the other enabled themes, on top of them, so a
//! change is always seen; saving puts the theme there. Nothing is stored before Save: a cancel, a
//! logout, an account switch or a quit leaves the themes as they were.
//!
//! Its own controls are drawn with the app's standard colours, whatever the draft is (see
//! [`theme::scoped`](crate::theme::scoped)).

use std::sync::Arc;

use core_api::extras::ThemeText;
use iced::Color;

use super::*;
use crate::theme::colour::{self, TEXT_CONTRAST, contrast, opaque, over, readable};
use crate::theme::custom::ThemeBackground;
use crate::theme::custom::image::{EditorPicture, ImageColours};
use crate::theme::custom::recipe::{Part, Pick, Recipe};
use crate::widgets::colour_picker;

mod save;
mod state;
mod view;

pub(super) use self::save::Saving;
pub use self::view::PANEL;

/// The most steps Undo goes back.
const UNDO_MAX: usize = 100;
/// How see-through the panels become when a theme gets a picture or a gradient, in percent.
const TRANSPARENCY_START: u8 = 30;

/// A picture picked in the editor, with its image handles, so that a frame does not decode it.
pub(super) struct Fresh {
    picture: EditorPicture,
    sharp: Handle,
    blurred: Handle,
}

/// The picture behind the app.
#[derive(Clone)]
pub(super) enum Picture {
    /// The one stored with the theme.
    Stored(PathBuf),
    /// One picked in the editor, blurred or not.
    Picked(Arc<Fresh>, bool),
}

impl PartialEq for Picture {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Stored(a), Self::Stored(b)) => a == b,
            (Self::Picked(a, blurred), Self::Picked(b, other)) => {
                Arc::ptr_eq(a, b) && blurred == other
            }
            _ => false,
        }
    }
}

/// What the user edits, and what Undo gives back.
#[derive(Clone, PartialEq)]
pub(super) struct Draft {
    /// The colours.
    pub(super) recipe: Recipe,
    /// The gradient behind the app.
    pub(super) background: Option<ThemeBackground>,
    /// The picture behind the app: it hides the gradient.
    pub(super) picture: Option<Picture>,
    /// Whether the panels are see-through.
    pub(super) glass: bool,
}

/// A colour the picker is open on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    /// One of the four colours.
    Part(Part),
    /// The top left of the gradient.
    GradientFrom,
    /// The bottom right of the gradient.
    GradientTo,
}

/// What is behind the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackdropKind {
    /// Nothing: the background colour.
    Plain,
    /// Two colours.
    Gradient,
    /// A picture.
    Picture,
}

/// What a picked image is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageUse {
    /// It goes behind the app.
    Background,
    /// Only its colours are taken.
    Colours,
}

/// What was read from a picked image.
#[derive(Clone, Debug)]
pub enum ImageRead {
    /// See [`ImageUse::Background`].
    Background(EditorPicture),
    /// See [`ImageUse::Colours`].
    Colours(ImageColours),
}

/// The changes that belong to one step of Undo while they follow each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Colour(Slot),
    Contrast,
    Transparency,
    Token(usize),
}

/// What the user does in the editor. The typed text is not in its `Debug` form.
#[derive(Clone, Debug)]
pub enum Message {
    /// Typed the name of the theme.
    Name(ThemeText),
    /// Opened the picker of a colour, or closed it.
    Pick(Slot),
    /// Used the picker.
    Picker(colour_picker::Event),
    /// Chose a ready-made accent colour.
    Preset(Pick),
    /// Gave a colour back to the theme.
    ResetPart(Part),
    /// Moved the panel contrast.
    Contrast(u8),
    /// Gave the panel contrast back to the theme.
    ResetContrast,
    /// Moved the panel transparency.
    Transparency(u8),
    /// Let a slider go: the next move is another step.
    Released,
    /// Chose what is behind the app.
    Backdrop(BackdropKind),
    /// Asked for an image file.
    PickImage(ImageUse),
    /// The image file of the request was chosen or not, and read or not.
    Image(u64, Option<Result<ImageRead, PrepareError>>),
    /// Switched the blur of the picture.
    Blur(bool),
    /// Took the colours of the picture behind the app.
    UsePictureColours,
    /// Went back one step.
    Undo,
    /// Made the text and the links readable.
    Fix,
    /// Showed or hid the tokens.
    Advanced(bool),
    /// Typed the name of a token (row, text).
    TokenName(usize, ThemeText),
    /// Typed the colour of a token (row, text).
    TokenValue(usize, ThemeText),
    /// Removed a token row.
    RemoveToken(usize),
    /// Added a token row.
    AddToken,
    /// Saved the theme.
    Save,
    /// Pressed Escape: an open picker closes, then unsaved changes are asked about.
    Escape,
    /// Chose to go on after [`Message::Escape`].
    KeepEditing,
    /// Closed the editor without saving.
    Cancel,
}

/// A row of the Advanced part. Not `Debug`: it holds the theme text.
#[derive(Clone)]
pub(super) struct Row {
    /// The token name, as typed.
    pub(super) token: String,
    /// The colour, as typed.
    pub(super) value: String,
    /// Whether the token name is not one this app knows (it is saved, and ignored).
    pub(super) ignored: bool,
    /// Whether it was typed here: it then wins over the choices above.
    pub(super) manual: bool,
}

/// What the editor says at its foot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EditNote {
    /// A colour of the Advanced part is not understood.
    Colour,
    /// The theme sets nothing.
    Empty,
    /// The name is empty or too long.
    Name,
    /// The theme is larger than the core takes.
    TooLarge,
    /// The theme could not be saved.
    Failed,
    /// The image could not be read or used.
    Image,
    /// The image is larger than the app takes.
    ImageTooLarge,
}

/// The open editor. Not `Debug`: it holds the theme text.
pub(super) struct Editor {
    /// The theme a save writes, by its ID. `None`: it adds a new one.
    pub(super) id: Option<String>,
    /// The bundled theme the edited one is a copy of: a save switches it off, the copy takes its
    /// place.
    pub(super) replaces: Option<String>,
    /// The author, the description and the flags of the theme, without its colours.
    meta: CustomTheme,
    /// The name, as typed.
    pub(super) name: String,
    /// The name the theme had when the editor opened.
    saved_name: String,
    pub(super) draft: Draft,
    /// The draft when the editor opened.
    original: Draft,
    undo: Vec<Draft>,
    /// The step the last change belongs to, while it goes on.
    step: Option<Step>,
    /// The colour the picker is open on.
    open: Option<(Slot, colour_picker::State)>,
    /// The look the draft is shown on: the standard colours and the other enabled themes.
    under: Tokens,
    /// The look of the app with the draft.
    pub(super) preview: Tokens,
    /// Whether other themes are enabled under it.
    others: bool,
    /// Whether the draft is shown alone: the Themes feature is off, so no other theme is.
    pub(super) solo: bool,
    pub(super) rows: Vec<Row>,
    advanced: bool,
    pub(super) note: Option<EditNote>,
    /// The image request awaited.
    image: Option<u64>,
    /// Where the save is, while it runs.
    pub(super) saving: Option<Saving>,
    /// Whether the theme was added by a save that then failed: a cancel removes it.
    added: bool,
    /// Whether the user is asked about the unsaved changes.
    pub(super) asking: bool,
}

#[cfg(test)]
mod tests;
