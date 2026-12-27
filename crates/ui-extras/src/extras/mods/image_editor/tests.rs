use std::io::Cursor;

use core_api::ExtrasCmd;
use core_api::extras::ModCmd;
use iced::{Point, Rectangle, Size, Vector};
use image::{ImageFormat, Rgb, RgbImage};

use super::*;
use crate::image_edit::{Edit, Ink, Mark};
use crate::widgets::composer::Attachment;
use crate::widgets::image_surface::Event as Surface;

fn on() -> State {
    let mut state = State::default();
    state.feature_changed(true);
    state
}

/// The mod on, and a picture of 200 by 100 open with `edit`.
fn open(edit: Edit) -> State {
    let mut data = Cursor::new(Vec::new());
    RgbImage::from_pixel(200, 100, Rgb([90, 90, 90]))
        .write_to(&mut data, ImageFormat::Png)
        .unwrap();
    open_bytes(data.into_inner(), edit)
}

fn open_bytes(data: Vec<u8>, edit: Edit) -> State {
    let mut state = on();
    state.open_now(EditSource {
        original: Attachment::new("a.png", "image/png", data),
        edit: Arc::new(edit),
    });
    let _ = state.take_intents();
    state
}

fn area(x: f32, y: f32, width: f32, height: f32) -> Rectangle {
    Rectangle::new(Point::new(x, y), Size::new(width, height))
}

fn cover(area: Rectangle) -> Mark {
    Mark::Cover {
        area,
        ink: Ink([0, 0, 0]),
    }
}

fn say(state: &mut State, message: Message) {
    let _ = state.update(message);
}

fn draw(state: &mut State, mark: Mark) {
    say(state, Message::Surface(Surface::Drawn(mark)));
}

fn editor(state: &State) -> &Editor {
    match &state.session.as_ref().expect("open").phase {
        Phase::Open(editor) => editor,
        other => panic!("not open: {other:?}"),
    }
}

fn marks(state: &State) -> usize {
    editor(state).edit().marks.len()
}

/// The area of the last mark.
fn last(state: &State) -> Rectangle {
    match editor(state).edit().marks.last().expect("a mark").as_ref() {
        Mark::Cover { area, .. } | Mark::Pixelate { area, .. } | Mark::Outline { area, .. } => {
            *area
        }
        other => panic!("no area: {other:?}"),
    }
}

fn nudge(state: &mut State, x: f32, y: f32, grow: bool) {
    let step = Surface::Nudge(Vector::new(x, y), grow);
    say(state, Message::Surface(step));
}

/// The edit given to the composer, and whether the editor closed.
fn outcome(state: &mut State) -> (Option<Arc<Edit>>, bool) {
    let (mut given, mut closed) = (None, false);
    for intent in state.take_intents() {
        match intent {
            Intent::ApplyImageEdit { edit, .. } => given = Some(edit),
            Intent::CloseImageEditor(_) => closed = true,
            other => panic!("unexpected: {other:?}"),
        }
    }
    (given, closed)
}

#[test]
fn off_nothing_opens_and_the_core_is_not_asked() {
    let mut state = State::default();
    state.feature_changed(false);
    state.open_now(EditSource {
        original: Attachment::new("a.png", "image/png", vec![]),
        edit: Arc::default(),
    });
    assert!(state.view().is_none());
    assert!(state.take_intents().is_empty() && state.take_outbox().is_empty());
    assert!(!state.is_on() && !state.opens_on_paste());
}

#[test]
fn done_gives_the_edits_and_closes() {
    let mut state = open(Edit::default());
    draw(&mut state, cover(area(10.0, 10.0, 50.0, 20.0)));
    assert!(state.has_changes());
    say(&mut state, Message::Done);
    let (given, closed) = outcome(&mut state);
    assert_eq!(given.expect("the edits").marks.len(), 1);
    assert!(closed && state.view().is_none());
}

#[test]
fn done_without_a_change_leaves_the_picture_alone() {
    let mut state = open(Edit::default());
    draw(&mut state, cover(area(10.0, 10.0, 50.0, 20.0)));
    say(&mut state, Message::Undo);
    say(&mut state, Message::Done);
    assert_eq!(outcome(&mut state), (None, true));
}

#[test]
fn escape_asks_before_changes_are_lost() {
    let mut state = open(Edit::default());
    draw(&mut state, cover(area(10.0, 10.0, 50.0, 20.0)));
    say(&mut state, Message::Leave);
    assert!(editor(&state).is_asking());
    // A second press goes back to the picture rather than losing it.
    say(&mut state, Message::Leave);
    assert!(!editor(&state).is_asking() && marks(&state) == 1);
    say(&mut state, Message::Leave);
    say(&mut state, Message::KeepEditing);
    assert!(!editor(&state).is_asking());
    say(&mut state, Message::Leave);
    say(&mut state, Message::Discard);
    assert_eq!(outcome(&mut state), (None, true));
}

#[test]
fn escape_closes_at_once_when_nothing_is_lost() {
    let mut state = open(Edit::default());
    say(&mut state, Message::Leave);
    assert_eq!(outcome(&mut state), (None, true));
}

#[test]
fn undo_redo_and_reset_go_through_every_change() {
    let mut state = open(Edit::default());
    draw(&mut state, cover(area(10.0, 10.0, 50.0, 20.0)));
    say(&mut state, Message::RotateRight);
    say(
        &mut state,
        Message::Surface(Surface::Cropped(area(0.0, 0.0, 100.0, 100.0))),
    );
    let all = editor(&state).edit().clone();
    say(&mut state, Message::Reset);
    assert!(editor(&state).edit().is_empty());
    say(&mut state, Message::Undo);
    assert_eq!(*editor(&state).edit(), all);
    for _ in 0..3 {
        say(&mut state, Message::Undo);
    }
    assert!(editor(&state).edit().is_empty() && !editor(&state).can_undo());
    for _ in 0..3 {
        say(&mut state, Message::Redo);
    }
    assert_eq!(*editor(&state).edit(), all);
    // A new change forgets what was undone.
    say(&mut state, Message::Undo);
    draw(&mut state, cover(area(0.0, 0.0, 9.0, 9.0)));
    assert!(!editor(&state).can_redo());
}

#[test]
fn a_picture_opened_again_keeps_its_edits_changeable() {
    let mut state = open(Edit {
        marks: vec![Arc::new(cover(area(10.0, 10.0, 50.0, 20.0)))],
        ..Edit::default()
    });
    assert!(!state.has_changes());
    nudge(&mut state, 1.0, 0.0, false);
    assert!(last(&state).x > 10.0);
    say(&mut state, Message::Reset);
    say(&mut state, Message::Done);
    // An empty edit: the composer gives the picture back as it was picked.
    let (given, _) = outcome(&mut state);
    assert!(given.expect("a change").is_empty());
}

#[test]
fn the_keyboard_places_moves_and_sizes_a_box() {
    let mut state = open(Edit::default());
    say(&mut state, Message::Surface(Surface::Place));
    let placed = last(&state);
    nudge(&mut state, 1.0, 0.0, false);
    nudge(&mut state, 0.0, 1.0, false);
    let moved = last(&state);
    assert!(moved.x > placed.x && moved.y > placed.y);
    assert_eq!(moved.size(), placed.size());
    nudge(&mut state, 1.0, 1.0, true);
    let sized = last(&state);
    assert_eq!(sized.position(), moved.position());
    assert!(sized.width > moved.width && sized.height > moved.height);
    // The moves are one step.
    say(&mut state, Message::Undo);
    assert_eq!(last(&state), placed);
    // It never leaves the picture.
    for _ in 0..200 {
        nudge(&mut state, 1.0, 1.0, false);
    }
    let end = last(&state);
    assert!(end.x + end.width <= 200.5 && end.y + end.height <= 100.5);
}

#[test]
fn a_nudge_that_changes_nothing_does_not_swallow_the_next_undo() {
    // A box already against the right edge cannot move further right.
    let edge = area(180.0, 80.0, 20.0, 20.0);
    let mut state = open(Edit {
        marks: vec![Arc::new(cover(edge))],
        ..Edit::default()
    });
    nudge(&mut state, 1.0, 0.0, false);
    assert_eq!(last(&state), edge);
    nudge(&mut state, -1.0, 0.0, false);
    assert!(last(&state).x < edge.x);
    say(&mut state, Message::Undo);
    assert_eq!(last(&state), edge, "the real nudge is undoable on its own");
}

#[test]
fn the_arrows_follow_what_is_shown_on_a_turned_picture() {
    let mut state = open(Edit::default());
    say(&mut state, Message::RotateRight);
    say(&mut state, Message::Surface(Surface::Place));
    let placed = last(&state);
    // Turned right, down on screen is right in the file.
    nudge(&mut state, 0.0, 1.0, false);
    let moved = last(&state);
    assert!(moved.x > placed.x && (moved.y - placed.y).abs() < 0.01);
}

#[test]
fn a_shape_is_the_one_seen_on_a_turned_picture() {
    let mut state = open(Edit::default());
    say(&mut state, Message::RotateLeft);
    say(&mut state, Message::Tool(ToolKind::Crop));
    say(&mut state, Message::Ratio(Ratio::Of(16, 9)));
    let size = editor(&state).size();
    assert!(
        (size.width / size.height - 16.0 / 9.0).abs() < 0.1,
        "{size:?}"
    );
}

#[test]
fn pixelate_is_only_the_first_tool_when_it_was_chosen() {
    assert_eq!(editor(&open(Edit::default())).tool, ToolKind::Cover);
    let mut state = on();
    let request = match state.take_outbox().as_slice() {
        [
            Command::Extras(ExtrasCmd::Mod(ModCmd::ImageEditor(ImageEditorCmd::GetSettings {
                request,
            }))),
        ] => *request,
        other => panic!("expected a read, got {other:?}"),
    };
    let settings = ImageEditorSettings {
        pixelate: true,
        open_on_paste: true,
    };
    state.on_event(
        &ImageEditorEvt::Settings {
            request: Some(request),
            settings,
        }
        .into(),
    );
    assert!(state.current_settings().pixelate && state.opens_on_paste());
}

#[test]
fn a_picture_that_does_not_open_says_so_and_closes() {
    let mut state = open_bytes(b"nothing".to_vec(), Edit::default());
    assert!(matches!(
        state.session.as_ref().map(|session| &session.phase),
        Some(Phase::Refused(_))
    ));
    say(&mut state, Message::Leave);
    assert_eq!(outcome(&mut state), (None, true));
}

#[test]
fn a_late_answer_does_not_reach_the_next_picture() {
    let mut state = open(Edit::default());
    say(&mut state, Message::Discard);
    state.open_now(EditSource {
        original: Attachment::new("b.png", "image/png", vec![]),
        edit: Arc::default(),
    });
    say(&mut state, Message::Opened(0, Err(Refusal::Animated)));
    assert!(!matches!(
        state.session.as_ref().map(|session| &session.phase),
        Some(Phase::Refused(Refusal::Animated))
    ));
}

#[test]
fn switched_off_the_editor_closes() {
    let mut state = open(Edit::default());
    state.feature_changed(false);
    assert_eq!(outcome(&mut state), (None, true));
}
