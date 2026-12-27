//! Edited pictures: what the core is given is the edited file, or nothing.

use std::io::Cursor;

use image::{ImageFormat, Rgb, RgbImage};

use super::*;
use crate::image_edit::codec::{self, Refusal};
use crate::image_edit::{Edit, Ink, Mark};

/// The only colour of the pictures: none of it must be left.
const SECRET: [u8; 3] = [255, 0, 255];

fn picture() -> Vec<u8> {
    let mut data = Cursor::new(Vec::new());
    RgbImage::from_pixel(32, 24, Rgb(SECRET))
        .write_to(&mut data, ImageFormat::Png)
        .unwrap();
    data.into_inner()
}

fn hides_all() -> Arc<Edit> {
    Arc::new(Edit {
        marks: vec![Arc::new(Mark::Cover {
            area: Rectangle::new(Point::ORIGIN, iced::Size::new(32.0, 24.0)),
            ink: Ink([0, 0, 0]),
        })],
        ..Edit::default()
    })
}

/// A composer with the Image editor mod on and the picture `private.png` in it.
fn with_picture() -> (State, u64) {
    let mut state = open();
    state.set_image_editing(true);
    let _ = state.add_attachment(Attachment::new("private.png", "image/png", picture()));
    let id = state.last_editable().expect("a picture");
    (state, id)
}

/// Applies an edit that hides everything, and gives its ticket: the file is not made yet.
fn edit(state: &mut State, id: u64) -> EditTicket {
    assert!(state.apply_image_edit(id, hides_all()).is_some());
    let waiting = state.editor.attachments();
    waiting
        .iter()
        .find_map(|attachment| attachment.waiting)
        .expect("a ticket")
}

/// The file of the edit of `ticket` is made, as the task does.
fn finish(state: &mut State, ticket: EditTicket) {
    let original = Attachment::new("private.png", "image/png", picture());
    let made = codec::render(&original, &hides_all()).unwrap();
    let ready = editor::Message::EditReady(ticket, Ok(Box::new(made)));
    let _ = state.update(Message::Editor(ready));
}

fn fail(state: &mut State, ticket: EditTicket) {
    let ready = editor::Message::EditReady(ticket, Err(Refusal::Damaged));
    let _ = state.update(Message::Editor(ready));
}

/// The files given to the core, each answered so the next one goes: name, bytes, reply, thread.
type Sent = (String, Vec<u8>, Option<EventId>, Option<EventId>);

fn files(state: &mut State) -> Vec<Sent> {
    let mut files = Vec::new();
    loop {
        let before = files.len();
        for cmd in messages(state) {
            if let TimelineCmd::SendAttachment {
                request,
                name,
                bytes,
                in_reply_to,
                thread,
                ..
            } = cmd
            {
                files.push((name, bytes, in_reply_to, thread));
                let _ = state.on_event(&Event::Timeline(TimelineEvt::Queued {
                    request,
                    room: room(),
                }));
            }
        }
        if files.len() == before {
            return files;
        }
    }
}

fn is_hidden(bytes: &[u8]) -> bool {
    let image = image::load_from_memory(bytes).unwrap().into_rgb8();
    image.pixels().all(|pixel| pixel.0 == [0, 0, 0])
}

fn notices(state: &mut State) -> usize {
    other_intents(state)
        .iter()
        .filter(|intent| matches!(intent, Intent::Notify(_)))
        .count()
}

#[test]
fn an_edited_picture_replaces_the_one_picked() {
    let (mut state, id) = with_picture();
    let ticket = edit(&mut state, id);
    finish(&mut state, ticket);
    send(&mut state);
    let files = files(&mut state);
    let [(name, bytes, ..)] = files.as_slice() else {
        panic!("one file: {}", files.len());
    };
    assert_eq!(name, "private.png");
    assert!(is_hidden(bytes));
}

#[test]
fn sent_while_the_edit_runs_the_edited_picture_goes_out_alone_and_in_order() {
    let (mut state, id) = with_picture();
    let _ = state.reply_to(&event("$asked", "@bob:example.org", "Which?", false));
    let ticket = edit(&mut state, id);
    let _ = state.add_attachment(Attachment::new("after.txt", "text/plain", vec![1]));
    send(&mut state);
    assert!(
        state.editor.attachments().is_empty(),
        "the composer is free"
    );
    assert!(files(&mut state).is_empty(), "nothing goes before the edit");
    // Nor does the message written next, or the room left meanwhile, change where it goes.
    state.set_room(Some(RoomId::from("!other:example.org")));
    assert_eq!(notices(&mut state), 0);
    finish(&mut state, ticket);
    let files = files(&mut state);
    assert_eq!(files.len(), 2);
    assert!(is_hidden(&files[0].1));
    assert_eq!(files[0].2, Some(EventId::from("$asked")));
    assert_eq!((files[1].0.as_str(), &files[1].2), ("after.txt", &None));
}

#[test]
fn an_edit_that_fails_after_the_send_sends_nothing_in_its_place() {
    let (mut state, id) = with_picture();
    let _ = state.reply_to(&event("$asked", "@bob:example.org", "Which?", false));
    let ticket = edit(&mut state, id);
    let _ = state.add_attachment(Attachment::new("after.txt", "text/plain", vec![1]));
    send(&mut state);
    fail(&mut state, ticket);
    let files = files(&mut state);
    let [(name, _, reply, _)] = files.as_slice() else {
        panic!("one file: {}", files.len());
    };
    assert_eq!(name, "after.txt");
    // The reply is not lost with the picture.
    assert_eq!(*reply, Some(EventId::from("$asked")));
    assert_eq!(notices(&mut state), 1);
}

#[test]
fn an_edit_that_failed_keeps_the_message_until_it_is_made_again() {
    let (mut state, id) = with_picture();
    let ticket = edit(&mut state, id);
    fail(&mut state, ticket);
    send(&mut state);
    assert!(files(&mut state).is_empty());
    assert_eq!(notices(&mut state), 1);
    assert_eq!(state.editor.attachments().len(), 1);
    let source = state.image_to_edit(id).expect("it can be edited again");
    assert_eq!(source.edit, hides_all());
    let ticket = edit(&mut state, id);
    finish(&mut state, ticket);
    send(&mut state);
    assert!(is_hidden(&files(&mut state)[0].1));
}

#[test]
fn a_draft_never_keeps_the_picture_picked_once_it_is_edited() {
    let (mut state, id) = with_picture();
    let ticket = edit(&mut state, id);
    let _ = state.take_outbox();
    let kept = |state: &mut State| {
        state.save_now();
        let drafts = saved(state);
        assert_eq!(drafts.len(), 1);
        drafts[0].clone().map(|draft| draft.attachments)
    };
    assert_eq!(kept(&mut state), None, "not made yet");
    finish(&mut state, ticket);
    let files = kept(&mut state).expect("a draft");
    assert!(is_hidden(&files[0].data));
}

#[test]
fn an_edit_saves_the_draft_again() {
    let (mut state, id) = with_picture();
    let before = state.draft_generation;
    let ticket = edit(&mut state, id);
    let during = state.draft_generation;
    assert_ne!(before, during);
    finish(&mut state, ticket);
    assert_ne!(during, state.draft_generation);
}

#[test]
fn leaving_the_room_before_the_edit_is_made_says_the_picture_is_gone() {
    let (mut state, id) = with_picture();
    let ticket = edit(&mut state, id);
    state.set_room(Some(RoomId::from("!other:example.org")));
    assert_eq!(notices(&mut state), 1);
    finish(&mut state, ticket);
    assert!(files(&mut state).is_empty());
    assert!(state.editor.attachments().is_empty());
}

#[test]
fn a_picture_removed_while_its_edit_runs_stays_removed() {
    let (mut state, id) = with_picture();
    let ticket = edit(&mut state, id);
    let _ = state.update(Message::Editor(editor::Message::RemoveAttachment(0)));
    finish(&mut state, ticket);
    send(&mut state);
    assert!(files(&mut state).is_empty());
    assert_eq!(notices(&mut state), 0);
}

#[test]
fn an_empty_edit_gives_the_file_picked_back_untouched() {
    let (mut state, id) = with_picture();
    let ticket = edit(&mut state, id);
    finish(&mut state, ticket);
    assert!(state.apply_image_edit(id, Arc::default()).is_some());
    send(&mut state);
    assert_eq!(files(&mut state)[0].1, picture());
}

#[test]
fn a_picture_edited_twice_starts_from_the_one_picked() {
    let (mut state, id) = with_picture();
    let ticket = edit(&mut state, id);
    finish(&mut state, ticket);
    let source = state.image_to_edit(id).expect("editable");
    assert_eq!(*source.original.data, picture());
    assert_eq!(source.edit, hides_all());
}

#[test]
fn the_files_waiting_at_a_sign_out_are_not_sent_by_the_next_account() {
    let (mut state, id) = with_picture();
    let ticket = edit(&mut state, id);
    send(&mut state);
    let _ = state.on_event(&Event::Session(SessionEvt::LoggedOut { request: None }));
    assert_eq!(notices(&mut state), 1);
    finish(&mut state, ticket);
    assert!(files(&mut state).is_empty());
}

#[test]
fn an_edited_picture_goes_after_the_parts_of_a_split_message() {
    let (mut state, id) = with_picture();
    state.set_split_settings(Some(SplitSettings {
        max_chars: 100,
        ..SplitSettings::default()
    }));
    type_text(&mut state, &"word ".repeat(60));
    let ticket = edit(&mut state, id);
    send(&mut state);
    let mut sent = Vec::new();
    for _ in 0..12 {
        for cmd in messages(&mut state) {
            match cmd {
                TimelineCmd::SendAttachment { bytes, .. } => sent.push(Some(bytes)),
                cmd => {
                    let (request, _) = State::timeline_part(&cmd).expect("a part");
                    sent.push(None);
                    let queued = TimelineEvt::Queued {
                        request,
                        room: room(),
                    };
                    let _ = state.on_event(&Event::Timeline(queued));
                }
            }
        }
        if sent.len() == 2 {
            finish(&mut state, ticket);
        }
    }
    assert!(sent.len() > 3);
    let (last, parts) = sent.split_last().unwrap();
    assert!(parts.iter().all(Option::is_none));
    assert!(is_hidden(last.as_ref().expect("the picture is last")));
}

#[test]
fn the_edited_file_is_anonymised_as_any_other() {
    let (mut state, id) = with_picture();
    state.set_anonymise_uploads(true);
    let ticket = edit(&mut state, id);
    send(&mut state);
    finish(&mut state, ticket);
    let files = files(&mut state);
    assert_ne!(files[0].0, "private.png");
    assert!(is_hidden(&files[0].1));
}

#[test]
fn a_thread_keeps_its_picture() {
    let (mut state, _) = with_picture();
    let root = EventId::from("$root");
    state.set_thread(Some(room()), Some(root.clone()));
    let _ = state.take_outbox();
    let _ = state.take_intents();
    let _ = state.add_attachment(Attachment::new("private.png", "image/png", picture()));
    let id = state.last_editable().unwrap();
    let ticket = edit(&mut state, id);
    send(&mut state);
    finish(&mut state, ticket);
    assert_eq!(files(&mut state)[0].3, Some(root));
}

#[test]
fn off_there_is_nothing_to_edit() {
    let (mut state, id) = with_picture();
    state.set_image_editing(false);
    assert_eq!(state.last_editable(), None);
    let _ = state.update(Message::Editor(editor::Message::EditAttachment(id)));
    assert!(other_intents(&mut state).is_empty());
    state.set_image_editing(true);
    let _ = state.update(Message::Editor(editor::Message::EditAttachment(id)));
    assert!(matches!(
        other_intents(&mut state).as_slice(),
        [Intent::EditImage(edited)] if *edited == id
    ));
}

/// Starts a split send of a long text and refuses its first part.
fn split_send_fails(state: &mut State) {
    state.set_split_settings(Some(SplitSettings {
        max_chars: 100,
        ..SplitSettings::default()
    }));
    type_text(state, &"word ".repeat(60));
    send(state);
    let request = match messages(state).as_slice() {
        [TimelineCmd::SendText { request, .. }] => *request,
        other => panic!("one first part expected: {other:?}"),
    };
    let _ = state.on_event(&Event::Error {
        area: Area::Timeline,
        request: Some(request),
        kind: ErrorKind::Other("refused".to_owned()),
    });
}

#[test]
fn a_failed_split_send_restores_a_picture_waiting_for_its_edit() {
    let (mut state, id) = with_picture();
    let ticket = edit(&mut state, id);
    let _ = state.take_intents();
    split_send_fails(&mut state);
    let attachments = state.editor.attachments();
    assert_eq!(attachments.len(), 1);
    assert_eq!(attachments[0].waiting, Some(ticket));
    assert_eq!(attachments[0].size(), 0, "never the original");
    assert_eq!(notices(&mut state), 1, "only the split failure is told");
    // The late render result still finds the restored attachment.
    finish(&mut state, ticket);
    assert_eq!(notices(&mut state), 0);
    state.editor.set_text("");
    send(&mut state);
    let files = files(&mut state);
    let [(name, bytes, ..)] = files.as_slice() else {
        panic!("one file: {}", files.len());
    };
    assert_eq!(name, "private.png");
    assert!(is_hidden(bytes));
}

#[test]
fn a_failed_split_send_restores_an_edited_picture_with_its_edit() {
    let (mut state, id) = with_picture();
    let ticket = edit(&mut state, id);
    finish(&mut state, ticket);
    let _ = state.take_intents();
    split_send_fails(&mut state);
    let attachments = state.editor.attachments();
    assert_eq!(attachments.len(), 1);
    assert_eq!(attachments[0].waiting, None);
    assert!(is_hidden(attachments[0].data.as_slice()));
    assert_eq!(notices(&mut state), 1, "only the split failure is told");
    let restored = state.last_editable().expect("still editable");
    let source = state.image_to_edit(restored).expect("its edit is kept");
    assert_eq!(source.edit, hides_all());
    state.editor.set_text("");
    send(&mut state);
    let files = files(&mut state);
    let [(name, bytes, ..)] = files.as_slice() else {
        panic!("one file: {}", files.len());
    };
    assert_eq!(name, "private.png");
    assert!(is_hidden(bytes));
}

#[test]
fn a_failed_split_send_restores_a_picture_edited_while_deferred() {
    let (mut state, id) = with_picture();
    let ticket = edit(&mut state, id);
    let _ = state.take_intents();
    state.set_split_settings(Some(SplitSettings {
        max_chars: 100,
        ..SplitSettings::default()
    }));
    type_text(&mut state, &"word ".repeat(60));
    send(&mut state);
    let request = match messages(&mut state).as_slice() {
        [TimelineCmd::SendText { request, .. }] => *request,
        other => panic!("one first part expected: {other:?}"),
    };
    // The render ends while the files are still held behind the split parts.
    finish(&mut state, ticket);
    let _ = state.on_event(&Event::Error {
        area: Area::Timeline,
        request: Some(request),
        kind: ErrorKind::Other("refused".to_owned()),
    });
    let attachments = state.editor.attachments();
    assert_eq!(attachments.len(), 1);
    assert_eq!(attachments[0].waiting, None);
    assert!(is_hidden(attachments[0].data.as_slice()));
    assert_eq!(notices(&mut state), 1, "only the split failure is told");
    let restored = state.last_editable().expect("still editable");
    let source = state.image_to_edit(restored).expect("its edit is kept");
    assert_eq!(source.edit, hides_all());
    state.editor.set_text("");
    send(&mut state);
    let files = files(&mut state);
    let [(name, bytes, ..)] = files.as_slice() else {
        panic!("one file: {}", files.len());
    };
    assert_eq!(name, "private.png");
    assert!(is_hidden(bytes));
}

#[test]
fn leaving_the_room_does_not_stop_a_picture_held_for_a_split_message() {
    let (mut state, id) = with_picture();
    let ticket = edit(&mut state, id);
    let _ = state.take_intents();
    state.set_split_settings(Some(SplitSettings {
        max_chars: 100,
        ..SplitSettings::default()
    }));
    type_text(&mut state, &"word ".repeat(60));
    send(&mut state);
    let _ = state.take_intents();
    state.set_room(Some(RoomId::from("!other:example.org")));
    assert_eq!(notices(&mut state), 0, "nothing is lost");
    finish(&mut state, ticket);
    assert_eq!(state.splits[0].files.len(), 1);
    assert!(is_hidden(&state.splits[0].files[0].attachment().data));
}

/// Leaves the room for another tab while an edit runs, and gives what the tab keeps.
fn parked_picture() -> (State, composer::Parked, EditTicket) {
    let (mut state, id) = with_picture();
    let ticket = edit(&mut state, id);
    let parked = state.park(usize::MAX).expect("the picture is kept");
    state.set_room(Some(RoomId::from("!other:example.org")));
    assert_eq!(notices(&mut state), 0, "nothing is lost");
    (state, parked, ticket)
}

/// The edited picture the composer does not hold, given to the app.
fn handed_over(state: &mut State) -> Option<Attachment> {
    let intents = state.take_intents();
    let done = intents.into_iter().find_map(|intent| match intent {
        Intent::EditDone(_, attachment) => Some(attachment),
        _ => None,
    });
    done.expect("the app is given the picture")
}

#[test]
fn a_tab_keeps_a_picture_whose_edit_runs() {
    let (mut state, mut parked, ticket) = parked_picture();
    finish(&mut state, ticket);
    let made = handed_over(&mut state);
    assert!(parked.edit_done(ticket, made, usize::MAX).is_ok());
    state.set_room(Some(room()));
    let _ = state.unpark(parked);
    let id = state.last_editable().expect("it can be edited again");
    assert_eq!(
        state.image_to_edit(id).map(|source| source.edit),
        Some(hides_all())
    );
    let _ = state.take_outbox();
    send(&mut state);
    assert!(is_hidden(&files(&mut state)[0].1));
}

#[test]
fn a_tab_shown_again_before_the_edit_ends_gets_the_picture() {
    let (mut state, parked, ticket) = parked_picture();
    state.set_room(Some(room()));
    let request = load_request(&mut state);
    let _ = state.unpark(parked);
    finish(&mut state, ticket);
    // The draft still fills the text, and is saved with the picture.
    let before = state.draft_generation;
    let draft = Some(new_message("look"));
    let _ = state.on_event(&draft_answer(request, &room(), None, draft));
    assert_eq!(state.text(), "look");
    assert_ne!(state.draft_generation, before);
    assert!(is_hidden(&state.editor.attachments()[0].data));
}

#[test]
fn a_tab_keeps_a_picture_whose_edit_failed_without_its_original() {
    let (mut state, mut parked, ticket) = parked_picture();
    fail(&mut state, ticket);
    let made = handed_over(&mut state);
    assert!(made.is_none());
    assert!(parked.edit_done(ticket, made, usize::MAX).is_ok());
    state.set_room(Some(room()));
    let _ = state.unpark(parked);
    let attachments = state.editor.attachments();
    assert_eq!((attachments.len(), attachments[0].size()), (1, 0));
    send(&mut state);
    assert!(files(&mut state).is_empty(), "never the original");
    assert_eq!(state.editor.attachments().len(), 1);
}

#[test]
fn an_edited_picture_too_big_for_a_tab_is_a_failed_edit() {
    let original = Attachment::new("private.png", "image/png", picture());
    for (spare, kept) in [(0, false), (usize::MAX, true)] {
        let (mut state, id) = with_picture();
        let ticket = edit(&mut state, id);
        let mut parked = state.park(usize::MAX).expect("the file is kept");
        let big = Attachment::new("private.png", "image/png", vec![1; original.size() + 1]);
        assert!(parked.edit_done(ticket, Some(big), spare).is_ok());
        state.set_room(Some(RoomId::from("!other:example.org")));
        state.set_room(Some(room()));
        let _ = state.unpark(parked);
        let files = state.editor.attachments();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].waiting, None);
        let size = if kept { original.size() + 1 } else { 0 };
        assert_eq!(files[0].size(), size, "never the original");
    }
}
