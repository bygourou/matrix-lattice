//! Image editor: the settings of the editor that opens on a picture before it is sent.

use super::*;

/// The settings of the Image editor mod. `serde(default)`: a store from before a field was added
/// reads.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImageEditorSettings {
    /// Whether the editor opens by itself on a pasted picture.
    pub open_on_paste: bool,
    /// Whether the editor starts with the tool that pixelates, rather than the solid box.
    pub pixelate: bool,
}

/// Commands of the Image editor mod. The pictures and their edits never leave the UI: they are
/// sent as any other attachment.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ImageEditorCmd {
    /// Reads the settings: answered with [`ImageEditorEvt::Settings`].
    GetSettings {
        /// Correlates the answer.
        request: RequestId,
    },
    /// Stores the settings: answered with [`ImageEditorEvt::Settings`].
    SetSettings {
        /// Correlates the answer.
        request: RequestId,
        /// The new settings.
        settings: ImageEditorSettings,
    },
}

/// Events of the Image editor mod.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ImageEditorEvt {
    /// The settings of the account. `request` is `None` when they are pushed: after login, and at
    /// logout with the defaults.
    Settings {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The settings.
        settings: ImageEditorSettings,
    },
}
