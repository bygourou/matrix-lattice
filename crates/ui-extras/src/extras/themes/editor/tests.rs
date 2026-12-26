use super::super::tests::*;
use super::super::{Editor, Message, State};
use super::Message as Edit;
use super::Slot as At;
use super::*;
use crate::theme::colour::Hsv;
use crate::theme::colour::{TEXT_CONTRAST, contrast};
use crate::theme::custom::image::picture_of;
use crate::theme::custom::recipe::{Part, Pick};
use crate::theme::{Mode, Variant};
use crate::widgets::colour_picker::Event as Picked;

const TOKYO: &str = "tokyo-night";

/// A loaded list with the app's light colours.
fn shown(list: &[StoredTheme]) -> State {
    let mut state = loaded(list);
    state.set_base_tokens(&light());
    state
}

fn tokyo(enabled: bool) -> StoredTheme {
    let id = custom::bundled()
        .into_iter()
        .find(|theme| theme.id.contains(TOKYO))
        .expect("bundled")
        .id;
    stored(&id, "Tokyo Night", enabled, true, "")
}

fn edit(state: &mut State, message: Edit) {
    state.update(Message::Editor(message));
}

/// Types a colour in the picker of `part`.
fn paint(state: &mut State, part: Part, code: &str) {
    edit(state, Edit::Pick(At::Part(part)));
    edit(
        state,
        Edit::Picker(Picked::Typed(ThemeText(code.to_owned()))),
    );
    edit(state, Edit::Pick(At::Part(part)));
}

fn draft(state: &State) -> &Editor {
    state.editing.as_ref().expect("the editor is open")
}

fn commands(state: &mut State) -> Vec<ExtrasCmd> {
    state
        .take_outbox()
        .into_iter()
        .map(|command| match command {
            Command::Extras(cmd) => cmd,
            other => panic!("{other:?}"),
        })
        .collect()
}

#[test]
fn a_copy_of_a_bundled_theme_looks_the_same_until_a_change() {
    let mut state = shown(&[tokyo(true)]);
    let before = state.themed(light());
    state.update(Message::Customise);
    assert!(state.is_editing());
    assert_eq!(state.themed(light()), before);
    paint(&mut state, Part::Accent, "ff8800");
    assert_ne!(state.themed(light()), before);
    assert_eq!(
        state.themed(light()).colors.bg_canvas_default,
        before.colors.bg_canvas_default
    );
    // Nothing was sent to the core.
    assert!(commands(&mut state).is_empty());
}

#[test]
fn cancel_gives_the_saved_look_back() {
    let mut state = shown(&[user(true)]);
    let before = state.themed(light());
    for close in [Edit::Cancel, Edit::Escape] {
        state.update(Message::Customise);
        paint(&mut state, Part::Background, "ffffff");
        assert_ne!(state.themed(light()), before);
        if matches!(close, Edit::Escape) {
            // Escape asks first.
            edit(&mut state, Edit::Escape);
            assert!(draft(&state).asking);
        }
        edit(&mut state, close);
        assert!(!state.is_editing());
        assert_eq!(state.themed(light()), before);
        assert!(commands(&mut state).is_empty());
        assert!(state.take_intents().contains(&Intent::CloseThemeEditor));
    }
}

#[test]
fn a_reset_closes_the_editor() {
    let mut state = shown(&[user(true)]);
    state.update(Message::Customise);
    paint(&mut state, Part::Background, "ffffff");
    state.reset();
    assert!(!state.is_editing());
    assert_eq!(state.themed(light()), light());
    assert!(state.take_intents().contains(&Intent::CloseThemeEditor));
}

#[test]
fn saving_an_existing_theme_writes_it_and_keeps_the_look() {
    let mut state = shown(&[user(true)]);
    state.update(Message::EditStart("user-a".to_owned()));
    paint(&mut state, Part::Text, "ffeedd");
    let look = state.themed(light());
    edit(&mut state, Edit::Save);
    let sent = commands(&mut state);
    let [ExtrasCmd::UpdateThemeJson { request, id, json }] = sent.as_slice() else {
        panic!("{sent:?}");
    };
    assert_eq!(id, "user-a");
    let list = [stored("user-a", "Mine", true, false, &json.0)];
    assert!(state.is_editing(), "shown until the answer");
    state.on_list(Some(*request), &list);
    assert!(!state.is_editing());
    assert_eq!(state.themed(light()), look);
}

#[test]
fn a_saved_copy_takes_the_place_of_the_bundled_theme() {
    let bundled = tokyo(true);
    let mut state = shown(&[bundled.clone(), user(false)]);
    state.update(Message::Customise);
    paint(&mut state, Part::Links, "ffaa00");
    let look = state.themed(light());
    edit(&mut state, Edit::Save);
    let sent = commands(&mut state);
    let [
        ExtrasCmd::AddTheme {
            request,
            name,
            json,
        },
    ] = sent.as_slice()
    else {
        panic!("{sent:?}");
    };
    assert!(name.contains("Tokyo Night"));
    let copy = stored("user-new", name, false, false, &json.0);
    state.on_list(
        Some(*request),
        &[bundled.clone(), user(false), copy.clone()],
    );
    let sent = commands(&mut state);
    assert!(sent.iter().any(|cmd| matches!(cmd,
        ExtrasCmd::SetThemeEnabled { id, enabled: false, .. } if *id == bundled.id)));
    assert!(sent.iter().any(|cmd| matches!(cmd,
        ExtrasCmd::SetThemeEnabled { id, enabled: true, .. } if id == "user-new")));
    let off = StoredTheme {
        enabled: false,
        ..bundled
    };
    let on = StoredTheme {
        enabled: true,
        ..copy
    };
    for cmd in &sent {
        state.on_list(
            Some(request_of(cmd)),
            &[off.clone(), user(false), on.clone()],
        );
    }
    assert!(!state.is_editing());
    assert_eq!(state.themed(light()), look);
}

#[test]
fn a_failed_save_keeps_the_draft() {
    let mut state = shown(&[user(true)]);
    state.update(Message::Customise);
    paint(&mut state, Part::Text, "ffeedd");
    edit(&mut state, Edit::Save);
    let request = request_of(&commands(&mut state)[0]);
    state.on_error(request, &ErrorKind::Network);
    assert!(draft(&state).saving.is_none());
    assert_eq!(draft(&state).note, Some(EditNote::Failed));
}

#[test]
fn with_the_feature_off_the_draft_is_shown_alone_and_a_save_asks_for_it() {
    let mut state = State::default();
    state.set_base_tokens(&light());
    state.update(Message::Customise);
    assert!(draft(&state).solo);
    paint(&mut state, Part::Accent, "0088ff");
    let look = state.themed(light());
    assert_ne!(look, light());
    edit(&mut state, Edit::Save);
    assert!(state.take_feature_wish());
    state.feature_changed(true);
    let read = commands(&mut state);
    assert!(
        matches!(read.as_slice(), [ExtrasCmd::GetThemes { .. }]),
        "{read:?}"
    );
    // A theme left on from before does not come back with the new one.
    state.on_list(Some(request_of(&read[0])), &[user(true)]);
    let add = commands(&mut state);
    let [
        ExtrasCmd::AddTheme {
            request,
            name,
            json,
        },
    ] = add.as_slice()
    else {
        panic!("{add:?}");
    };
    assert_eq!(state.themed(light()), look);
    let new = stored("user-n", name, false, false, &json.0);
    state.on_list(Some(*request), &[user(true), new]);
    let sent = commands(&mut state);
    assert!(sent.iter().any(|cmd| matches!(cmd,
        ExtrasCmd::SetThemeEnabled { id, enabled: false, .. } if id == "user-a")));
}

#[test]
fn an_edited_theme_under_another_is_seen_and_goes_on_top() {
    let over = stored(
        "user-b",
        "Over",
        true,
        false,
        r##"{"id":"b","name":"Over","overrides":[{"token":"cpd-color-bg-canvas-default","value":"#333"}]}"##,
    );
    let mut state = shown(&[user(true), over]);
    state.update(Message::EditStart("user-a".to_owned()));
    paint(&mut state, Part::Background, "ffeedd");
    let canvas = state.themed(light()).colors.bg_canvas_default;
    assert_eq!(
        canvas,
        custom::parse_color(concat!("#", "ffeedd")).expect("a colour")
    );
    edit(&mut state, Edit::Save);
    assert!(
        commands(&mut state).iter().any(
            |cmd| matches!(cmd, ExtrasCmd::MoveTheme { id, position: 1, .. } if id == "user-a")
        )
    );
}

#[test]
fn the_draft_follows_a_change_of_the_standard_colours() {
    let mut state = shown(&[]);
    state.update(Message::Customise);
    paint(&mut state, Part::Accent, "0088ff");
    let dark = Tokens::for_mode(Mode::Dark, Variant::Light, false);
    state.set_base_tokens(&dark);
    let shown = state.themed(dark.clone());
    assert_eq!(
        shown.colors.bg_canvas_default,
        dark.colors.bg_canvas_default
    );
    assert_ne!(shown.colors.bg_accent_rest, dark.colors.bg_accent_rest);
}

#[test]
fn undo_goes_back_one_drag_at_a_time() {
    let mut state = shown(&[]);
    state.update(Message::Customise);
    paint(&mut state, Part::Accent, "0088ff");
    let first = state.themed(light());
    edit(&mut state, Edit::Pick(At::Part(Part::Background)));
    for tone in [[0.2, 0.4], [0.3, 0.5], [0.4, 0.6]] {
        edit(
            &mut state,
            Edit::Picker(Picked::Moved(Hsv {
                h: 200.0,
                s: tone[0],
                v: tone[1],
            })),
        );
    }
    edit(&mut state, Edit::Picker(Picked::Released));
    edit(&mut state, Edit::Undo);
    assert_eq!(state.themed(light()), first);
    edit(&mut state, Edit::Undo);
    assert_eq!(state.themed(light()), light());
    assert!(!draft(&state).can_undo());
}

#[test]
fn fix_makes_a_hard_look_readable() {
    let mut state = shown(&[]);
    state.update(Message::Customise);
    paint(&mut state, Part::Background, "ffffff");
    paint(&mut state, Part::Text, "eeeeee");
    assert!(draft(&state).hard_to_read().0);
    edit(&mut state, Edit::Fix);
    assert_eq!(draft(&state).hard_to_read(), (false, false));
    let colours = state.themed(light()).colors;
    assert!(contrast(colours.text_primary, colours.bg_canvas_default) >= TEXT_CONTRAST - 0.05);
}

#[test]
fn a_token_typed_in_advanced_wins_until_its_colour_is_chosen_again() {
    let mut state = shown(&[]);
    state.update(Message::Customise);
    paint(&mut state, Part::Background, "223344");
    edit(&mut state, Edit::AddToken);
    let token = |text: &str| ThemeText(text.to_owned());
    edit(
        &mut state,
        Edit::TokenName(0, token("cpd-color-bg-canvas-default")),
    );
    // Half a colour is not a colour: it blocks the save, and says so.
    edit(&mut state, Edit::TokenValue(0, token("#ff")));
    edit(&mut state, Edit::Save);
    assert_eq!(draft(&state).note, Some(EditNote::Colour));
    edit(&mut state, Edit::TokenValue(0, token("rgb(255, 0, 0)")));
    let canvas = |state: &State| state.themed(light()).colors.bg_canvas_default;
    assert_eq!(
        canvas(&state),
        custom::parse_color(concat!("#", "ff0000")).expect("a colour")
    );
    paint(&mut state, Part::Background, "00ff00");
    assert_eq!(
        canvas(&state),
        custom::parse_color(concat!("#", "00ff00")).expect("a colour")
    );
}

#[test]
fn a_picture_goes_behind_the_app_and_only_the_awaited_one() {
    let mut state = shown(&[]);
    state.update(Message::Customise);
    state.take_intents();
    edit(&mut state, Edit::Backdrop(BackdropKind::Picture));
    let intents = state.take_intents();
    let Some(Intent::PickThemeEditorImage {
        serial,
        image: ImageUse::Background,
    }) = intents.first()
    else {
        panic!("{intents:?}");
    };
    let rgba = image::RgbaImage::from_pixel(4, 4, image::Rgba([200, 30, 30, 255]));
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(rgba)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .expect("png");
    let read = picture_of(bytes.get_ref()).expect("a picture");
    let answer = |serial| Edit::Image(serial, Some(Ok(ImageRead::Background(read.clone()))));
    edit(&mut state, answer(serial + 1));
    assert_eq!(draft(&state).backdrop_kind(), BackdropKind::Plain);
    edit(&mut state, answer(*serial));
    assert_eq!(draft(&state).backdrop_kind(), BackdropKind::Picture);
    assert!(state.background::<()>().is_some());
    assert!(state.themed(light()).colors.bg_canvas_default.a < 1.0);
    edit(&mut state, Edit::Backdrop(BackdropKind::Plain));
    assert!(state.background::<()>().is_none());
    assert!((state.themed(light()).colors.bg_canvas_default.a - 1.0).abs() < f32::EPSILON);
}

#[test]
fn a_shared_theme_has_no_path_and_reads_the_same() {
    let path = "/home/someone/secret/bg.png";
    let json = format!(
        r##"{{"id":"p","name":"Shared","overrides":[{{"token":"cpd-color-text-primary","value":"#abc"}}],"background":{{"File":"{path}"}}}}"##
    );
    let mut state = shown(&[with_background(
        stored("user-p", "Shared", true, false, &json),
        path,
    )]);
    state.take_intents();
    state.update(Message::Copy("user-p".to_owned()));
    let intents = state.take_intents();
    let Some(Intent::CopyTheme(text)) = intents.first() else {
        panic!("{intents:?}");
    };
    assert!(!text.0.contains("secret"), "{}", text.0);
    let read = custom::from_json(&text.0).expect("reads");
    assert_eq!(read.name, "Shared");
    assert_eq!(read.overrides.len(), 1);
}

#[test]
fn a_preset_and_a_reset_go_through_the_same_colour() {
    let mut state = shown(&[]);
    state.update(Message::Customise);
    edit(&mut state, Edit::Preset(Pick([0, 120, 200])));
    assert_ne!(state.themed(light()), light());
    edit(&mut state, Edit::ResetPart(Part::Accent));
    assert_eq!(state.themed(light()), light());
}

#[test]
fn use_the_standard_colours_switches_every_theme_off() {
    let mut state = shown(&[tokyo(true), user(true)]);
    assert_eq!(state.in_use().len(), 2);
    state.update(Message::UseStandard);
    assert_eq!(commands(&mut state).len(), 2);
}

#[test]
fn a_save_goes_on_through_the_answers_of_other_requests() {
    let mut state = shown(&[user(false)]);
    state.update(Message::EditStart("user-a".to_owned()));
    paint(&mut state, Part::Text, "ffeedd");
    edit(&mut state, Edit::Save);
    let sent = commands(&mut state);
    assert_eq!(sent.len(), 2, "{sent:?}");
    // Another change of the list, and another failure, are not the ones of the save.
    let other = state.queue_change(|request| ExtrasCmd::GetThemes { request });
    let failed = RequestId::next();
    state.on_error(failed, &ErrorKind::Network);
    assert!(draft(&state).saving.is_some());
    for cmd in &sent {
        assert!(state.is_editing());
        state.on_list(Some(request_of(cmd)), &[user(true)]);
    }
    assert!(!state.is_editing());
    state.on_list(Some(other), &[user(true)]);
}

#[test]
fn a_save_of_a_theme_deleted_elsewhere_says_it_failed() {
    let mut state = shown(&[user(true)]);
    state.update(Message::Customise);
    paint(&mut state, Part::Text, "ffeedd");
    state.on_list(None, &[tokyo(false)]);
    edit(&mut state, Edit::Save);
    assert_eq!(draft(&state).note, Some(EditNote::Failed));
}

#[test]
fn undo_of_a_blank_token_row_keeps_the_colours() {
    let mut state = shown(&[]);
    state.update(Message::Customise);
    paint(&mut state, Part::Accent, "0088ff");
    let look = state.themed(light());
    edit(&mut state, Edit::AddToken);
    edit(&mut state, Edit::Undo);
    assert!(draft(&state).rows.is_empty());
    assert_eq!(state.themed(light()), look);
}
