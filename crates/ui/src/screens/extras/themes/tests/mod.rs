mod background;
mod debug;
mod edit;
mod import;
mod logout;
mod pictures;
mod stacking;
mod sync;

use super::*;
use crate::theme::{Mode, Variant};
use lattice_core::api::extras::is_bundled_theme;

pub(super) fn light() -> Tokens {
    Tokens::for_mode(Mode::Light, Variant::Light, false)
}

pub(super) const USER_JSON: &str = r##"{"id":"user-a","name":"Mine","overrides":[{"token":"cpd-color-bg-canvas-default","value":"#111"}]}"##;
pub(super) const GLASS_JSON: &str = r##"{"id":"user-g","name":"Glass","glass":true,"overrides":[{"token":"cpd-color-bg-canvas-default","value":"#222"}]}"##;

pub(super) fn stored(
    id: &str,
    name: &str,
    enabled: bool,
    bundled: bool,
    json: &str,
) -> StoredTheme {
    StoredTheme {
        id: id.to_owned(),
        name: name.to_owned(),
        enabled,
        bundled,
        json: ThemeText(json.to_owned()),
        background: None,
    }
}

pub(super) fn user(enabled: bool) -> StoredTheme {
    stored("user-a", "Mine", enabled, false, USER_JSON)
}

pub(super) fn on_feature() -> State {
    let mut state = State::default();
    state.feature_changed(true);
    state
}

pub(super) fn loaded(list: &[StoredTheme]) -> State {
    let mut state = on_feature();
    state.on_list(None, list);
    state.take_intents();
    state.take_outbox();
    state
}

pub(super) fn last_command(state: &mut State) -> ExtrasCmd {
    let mut outbox = state.take_outbox();
    let Some(Command::Extras(cmd)) = outbox.pop() else {
        panic!("a command was expected");
    };
    cmd
}

pub(super) fn request_of(cmd: &ExtrasCmd) -> RequestId {
    match cmd {
        ExtrasCmd::SetThemeEnabled { request, .. }
        | ExtrasCmd::MoveTheme { request, .. }
        | ExtrasCmd::RenameTheme { request, .. }
        | ExtrasCmd::UpdateThemeJson { request, .. }
        | ExtrasCmd::DeleteTheme { request, .. }
        | ExtrasCmd::AddTheme { request, .. }
        | ExtrasCmd::GetThemes { request }
        | ExtrasCmd::FetchThemeUrl { request, .. }
        | ExtrasCmd::SetThemeBackground { request, .. } => *request,
        other => panic!("no request in {other:?}"),
    }
}

/// A stored theme with the background file `path`.
pub(super) fn with_background(mut stored: StoredTheme, path: &str) -> StoredTheme {
    stored.background = Some(PathBuf::from(path));
    stored
}

/// Takes an image as the app does: the dialog returns one, and its preparing starts.
pub(super) fn started(state: &mut State) {
    state.update(Message::PickImage);
    state.update(Message::ImageStarted);
    state.take_intents();
}

/// A real picture prepared as the app prepares a picked image.
pub(super) fn prepared() -> Prepared {
    let rgba = image::RgbaImage::from_pixel(4, 4, image::Rgba([200, 30, 30, 255]));
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgba8(rgba)
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .expect("png");
    crate::theme::custom::image::prepare(&bytes, "Red", false).expect("prepared")
}
