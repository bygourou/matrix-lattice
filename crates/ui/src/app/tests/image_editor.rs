//! The image editor over the app: how it opens, who has the keys, how it closes.

use core_api::app_lock::{AppLock, LockError, LockLoad, LockPolicy, Passcode};
use core_api::extras::{ImageEditorEvt, ImageEditorSettings};

use super::*;
use crate::screens::extras::mods::image_editor::Message as Editor;
use crate::widgets::image_surface::Event as Surface;

const ROOM: &str = "!room:lattice.test";

fn features(enabled: Vec<FeatureId>) -> Message {
    core_event(Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled,
    }))
}

fn png() -> Vec<u8> {
    encode_png(ClipboardImage {
        width: 40,
        height: 20,
        rgba: vec![200; 40 * 20 * 4],
    })
    .expect("a PNG")
}

/// An app in a room, with the mod on or off and its editor opening on a pasted picture or not.
fn app(on: bool, open_on_paste: bool) -> (App, core_api::CoreEndpoint) {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    app.screen = Screen::Shell;
    app.room.open(room_summary(ROOM, Membership::Joined));
    app.composer.set_room(Some(RoomId::from(ROOM)));
    let _ = app.update(features(if on {
        vec![FeatureId::ImageEditor]
    } else {
        Vec::new()
    }));
    let request = sent(&mut endpoint).into_iter().find_map(|cmd| match cmd {
        Command::Extras(core_api::ExtrasCmd::Mod(core_api::extras::ModCmd::ImageEditor(
            core_api::extras::ImageEditorCmd::GetSettings { request },
        ))) => Some(request),
        _ => None,
    });
    assert_eq!(request.is_some(), on, "asked only while the mod is on");
    if on {
        let settings = ImageEditorSettings {
            open_on_paste,
            ..ImageEditorSettings::default()
        };
        let _ = app.update(core_event(
            ImageEditorEvt::Settings { request, settings }.into(),
        ));
    }
    (app, endpoint)
}

fn paste(app: &mut App) {
    let _ = app.update(Message::ClipboardImage(Some(png())));
}

fn say(app: &mut App, message: Editor) {
    let _ = app.update(Message::Extras(message.into()));
}

/// The picture is read, as the task does, and a box is put on it.
fn hide_something(app: &mut App) {
    let (_, id) = app.extras.mods().image_editor.target().expect("open");
    let source = app.composer.image_to_edit(id).expect("a picture");
    let opened = crate::image_edit::codec::open(&source.original.data).unwrap();
    let preview =
        crate::image_edit::codec::preview(&opened, &source.original.data, &source.edit, false)
            .unwrap();
    say(app, Editor::Opened(0, Ok(Box::new((opened, preview)))));
    say(app, Editor::Surface(Surface::Place));
    assert!(app.extras.mods().image_editor.has_changes());
}

#[test]
fn a_pasted_picture_opens_the_editor_only_when_the_user_chose_so() {
    for (on, open_on_paste, opens) in [
        (true, true, true),
        (true, false, false),
        (false, true, false),
    ] {
        let (mut app, _endpoint) = app(on, open_on_paste);
        paste(&mut app);
        assert_eq!(app.overlay == Some(Overlay::ImageEditor), opens);
        assert_eq!(app.composer.last_editable().is_some(), on);
    }
}

#[test]
fn a_second_paste_leaves_the_picture_open_alone() {
    let (mut app, _endpoint) = app(true, true);
    paste(&mut app);
    let first = app.extras.mods().image_editor.target();
    paste(&mut app);
    assert_eq!(app.extras.mods().image_editor.target(), first);
}

#[test]
fn escape_asks_first_and_the_picture_stays_in_the_composer() {
    let (mut app, _endpoint) = app(true, true);
    paste(&mut app);
    hide_something(&mut app);
    // Escape during a drag only gives the drag up.
    let _ = app.update(Message::Escape { captured: true });
    let _ = app.update(Message::Escape { captured: false });
    assert_eq!(app.overlay, Some(Overlay::ImageEditor));
    assert!(app.extras.mods().image_editor.has_changes());
    say(&mut app, Editor::Discard);
    assert_eq!(app.overlay, None);
    assert!(app.composer.last_editable().is_some());
}

#[test]
fn done_makes_the_composer_wait_for_the_edited_file() {
    let (mut app, _endpoint) = app(true, true);
    paste(&mut app);
    hide_something(&mut app);
    let before = app.composer.last_editable();
    say(&mut app, Editor::Done);
    assert_eq!(app.overlay, None);
    assert!(before.is_some());
    assert_eq!(
        app.composer.last_editable(),
        None,
        "not editable while the file is made"
    );
}

#[test]
fn the_editor_closes_when_its_room_is_left() {
    let (mut app, _endpoint) = app(true, true);
    paste(&mut app);
    hide_something(&mut app);
    let toasts = app.next_toast_id;
    app.composer
        .set_room(Some(RoomId::from("!other:lattice.test")));
    let _ = app.flush();
    assert_eq!(app.overlay, None);
    assert_eq!(app.extras.mods().image_editor.target(), None);
    assert_eq!(app.next_toast_id, toasts + 1, "said once");
    let _ = app.flush();
    assert_eq!(app.next_toast_id, toasts + 1);
}

#[test]
fn switching_the_mod_off_closes_the_editor() {
    let (mut app, _endpoint) = app(true, true);
    paste(&mut app);
    let _ = app.update(features(Vec::new()));
    assert_eq!(app.overlay, None);
    assert_eq!(app.composer.last_editable(), None);
}

struct LockStore;

impl AppLock for LockStore {
    fn load(&self) -> LockLoad {
        LockLoad::Off
    }
    fn unlock(&self, _: &Passcode) -> Result<(), LockError> {
        Err(LockError::Keyring)
    }
    fn set(&self, _: &Passcode, _: &Passcode) -> Result<LockPolicy, LockError> {
        Err(LockError::Keyring)
    }
    fn clear(&self, _: &Passcode) -> Result<(), LockError> {
        Err(LockError::Keyring)
    }
    fn set_policy(&self, _: LockPolicy) -> Result<(), LockError> {
        Err(LockError::Keyring)
    }
    fn note_locked(&self) {}
    fn mark_locked(&self) -> Result<(), LockError> {
        Ok(())
    }
    fn forget(&self) -> Result<(), LockError> {
        Ok(())
    }
}

#[test]
fn closing_the_editor_when_its_room_is_gone_focuses_the_composer() {
    let (mut app, _endpoint) = app(true, true);
    paste(&mut app);
    app.composer
        .set_room(Some(RoomId::from("!other:lattice.test")));
    let task = app.sync_image_editor();
    assert_eq!(app.overlay, None);
    assert_eq!(app.extras.mods().image_editor.target(), None);
    assert!(task.units() > 0, "the composer gets the focus back");
}

#[test]
fn closing_the_editor_does_not_steal_the_focus_from_another_overlay() {
    let (mut app, _endpoint) = app(true, true);
    paste(&mut app);
    app.composer
        .set_room(Some(RoomId::from("!other:lattice.test")));
    app.overlay = Some(Overlay::UserSettings);
    let task = app.sync_image_editor();
    assert_eq!(app.overlay, Some(Overlay::UserSettings));
    assert_eq!(app.extras.mods().image_editor.target(), None);
    assert_eq!(task.units(), 0, "another overlay keeps the focus");
}

#[test]
fn closing_the_editor_does_not_steal_the_focus_behind_the_lock() {
    let (mut app, _endpoint) = app(true, true);
    paste(&mut app);
    app.host.app_lock = Some(std::sync::Arc::new(LockStore));
    let _ = app.update(Message::Lock(LockMessage::Loaded(LockLoad::Set {
        policy: LockPolicy::default(),
        locked: true,
        wait: std::time::Duration::ZERO,
    })));
    assert!(app.lock.covers());
    app.composer
        .set_room(Some(RoomId::from("!other:lattice.test")));
    let task = app.sync_image_editor();
    assert_eq!(app.overlay, None);
    assert_eq!(app.extras.mods().image_editor.target(), None);
    assert_eq!(task.units(), 0, "the lock screen keeps the focus");
}
