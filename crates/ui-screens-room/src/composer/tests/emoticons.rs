use super::*;

pub(super) fn zorb() -> Emoticon {
    Emoticon {
        shortcode: "zorb".to_owned(),
        mxc: MxcUri::from("mxc://h/zorb"),
        body: None,
    }
}

pub(super) fn zorb_pack() -> ImagePack {
    ImagePack {
        id: "user".to_owned(),
        name: "Zorbs".to_owned(),
        avatar: Some(MxcUri::from("mxc://h/avatar")),
        emoticons: vec![zorb()],
    }
}

/// The request of the image packs listing in the outbox.
pub(super) fn packs_request(state: &mut State) -> RequestId {
    timeline(state)
        .into_iter()
        .find_map(|cmd| match cmd {
            TimelineCmd::GetImagePacks { request, .. } => Some(request),
            _ => None,
        })
        .expect("a pack listing")
}

/// Answers the listing `request` of the open room with `packs`.
pub(super) fn answer_packs(state: &mut State, request: RequestId, packs: Vec<ImagePack>) {
    let _ = state.on_event(&Event::Timeline(TimelineEvt::ImagePacks {
        request,
        room: Some(room()),
        packs,
    }));
}

/// A composer open on the room, whose packs are answered with `zorb_pack`.
pub(super) fn open_with_packs() -> State {
    let mut state = State::default();
    state.set_room(Some(room()));
    let request = packs_request(&mut state);
    answer_packs(&mut state, request, vec![zorb_pack()]);
    state
}

/// The custom emoji of the text sent last.
pub(super) fn sent_emoticons(state: &mut State) -> Vec<Emoticon> {
    messages(state)
        .into_iter()
        .find_map(|cmd| match cmd {
            TimelineCmd::SendText { emoticons, .. }
            | TimelineCmd::SendThreadText { emoticons, .. } => Some(emoticons),
            _ => None,
        })
        .expect("a sent text")
}

/// Picks `zorb` in the emoji picker, as the user does.
pub(super) fn pick_zorb(state: &mut State) {
    let _ = state.update(Message::TogglePicker);
    let _ = state.update(Message::Picker(emoji_picker::Message::PickCustom(zorb())));
}

#[test]
fn composer_requests_packs_on_room_switch() {
    let mut state = State::default();
    state.set_room(Some(room()));
    assert!(timeline(&mut state).iter().any(|cmd| matches!(
        cmd,
        TimelineCmd::GetImagePacks { room: Some(r), .. } if *r == room()
    )));
}

#[test]
fn composer_ignores_other_pack_answers() {
    let mut state = State::default();
    state.set_room(Some(room()));
    let request = packs_request(&mut state);
    answer_packs(&mut state, RequestId::next(), vec![zorb_pack()]);
    assert!(state.packs.is_empty(), "an answer to another request");
    answer_packs(&mut state, request, vec![zorb_pack()]);
    assert_eq!(state.packs, vec![zorb_pack()]);
}

/// The media fetches in the outbox. Drains the outbox.
pub(super) fn fetch_count(state: &mut State) -> usize {
    state
        .take_outbox()
        .into_iter()
        .filter(|cmd| matches!(cmd, Command::Media(MediaCmd::Fetch { .. })))
        .count()
}

/// Opens the room on a composer, and returns it with the requests of its pack listing and
/// of its draft load, both queued by the opening.
pub(super) fn opened_room() -> (State, RequestId, RequestId) {
    let mut state = State::default();
    state.set_room(Some(room()));
    let commands = state.take_outbox();
    let packs = commands
        .iter()
        .find_map(|cmd| match cmd {
            Command::Timeline(TimelineCmd::GetImagePacks { request, .. }) => Some(*request),
            _ => None,
        })
        .expect("a pack listing");
    let load = commands
        .iter()
        .find_map(|cmd| match cmd {
            Command::Timeline(TimelineCmd::LoadDraft { request, .. }) => Some(*request),
            _ => None,
        })
        .expect("a draft load");
    (state, packs, load)
}

#[test]
fn packs_arrival_asks_only_the_avatars() {
    let mut state = State::default();
    state.set_room(Some(room()));
    let request = packs_request(&mut state);
    answer_packs(&mut state, request, vec![zorb_pack()]);
    assert_eq!(fetch_count(&mut state), 1, "the avatar, not the emoticon");
}

#[test]
fn a_pack_of_300_emoticons_asks_only_the_avatars_on_arrival() {
    let mut state = State::default();
    state.set_room(Some(room()));
    let request = packs_request(&mut state);
    let big = ImagePack {
        id: "big".to_owned(),
        name: "Big".to_owned(),
        avatar: Some(MxcUri::from("mxc://h/big-avatar")),
        emoticons: (0..300)
            .map(|n| Emoticon {
                shortcode: format!("e{n}"),
                mxc: MxcUri::from(format!("mxc://h/e{n}")),
                body: None,
            })
            .collect(),
    };
    answer_packs(&mut state, request, vec![big]);
    assert_eq!(fetch_count(&mut state), 1, "only the avatar is asked");
}

#[test]
fn opening_a_pack_tab_asks_its_emoticons() {
    let mut state = open_with_packs();
    let _ = state.take_outbox();
    let _ = state.update(Message::TogglePicker);
    let _ = state.take_outbox();
    let _ = state.update(Message::Picker(emoji_picker::Message::Select(
        emoji_picker::Category::Pack(0),
    )));
    assert_eq!(fetch_count(&mut state), 1, "the tab shows the emoticon");
}

#[test]
fn the_popup_asks_the_emoticons_it_lists() {
    let mut state = open_with_packs();
    let _ = state.take_outbox();
    type_text(&mut state, ":zo");
    assert_eq!(fetch_count(&mut state), 1, "the popup lists the emoticon");
}

#[test]
fn a_stale_pack_answer_is_ignored_after_switching_back() {
    let mut state = State::default();
    state.set_room(Some(room()));
    let first = packs_request(&mut state);
    state.set_room(Some(RoomId::from("!other:example.org")));
    let second = packs_request(&mut state);
    state.set_room(Some(room()));
    let third = packs_request(&mut state);
    answer_packs(&mut state, first, vec![zorb_pack()]);
    answer_packs(&mut state, second, vec![zorb_pack()]);
    assert!(state.packs.is_empty(), "the answers of the other visits");
    answer_packs(&mut state, third, vec![zorb_pack()]);
    assert_eq!(state.packs, vec![zorb_pack()]);
}

#[test]
fn switching_room_forgets_the_used_emoticons() {
    let mut state = open_with_packs();
    pick_zorb(&mut state);
    assert_eq!(state.emoticons, vec![zorb()]);
    state.set_room(Some(RoomId::from("!other:example.org")));
    assert!(state.emoticons.is_empty());
}

#[test]
fn an_emptied_editor_forgets_the_used_emoticons() {
    let mut state = open_with_packs();
    pick_zorb(&mut state);
    state.set_text_unchecked("");
    state.settle_emoji();
    assert!(state.emoticons.is_empty());
}

#[test]
fn a_restored_draft_records_the_emoticons_it_uses() {
    let (mut state, packs, load) = opened_room();
    answer_packs(&mut state, packs, vec![zorb_pack()]);
    let _ = state.on_event(&draft_answer(
        load,
        &room(),
        None,
        Some(new_message(":zorb: hi")),
    ));
    assert_eq!(state.emoticons, vec![zorb()]);
    send(&mut state);
    assert_eq!(sent_emoticons(&mut state), vec![zorb()]);
}

#[test]
fn packs_arriving_after_a_draft_record_its_emoticons() {
    let (mut state, packs, load) = opened_room();
    let _ = state.on_event(&draft_answer(
        load,
        &room(),
        None,
        Some(new_message(":zorb: hi")),
    ));
    assert!(state.emoticons.is_empty(), "no pack is listed yet");
    answer_packs(&mut state, packs, vec![zorb_pack()]);
    assert_eq!(state.emoticons, vec![zorb()]);
}

#[test]
fn composer_sends_used_emoticons() {
    let mut state = open_with_packs();
    pick_zorb(&mut state);
    assert_eq!(state.text(), ":zorb:");
    send(&mut state);
    assert_eq!(sent_emoticons(&mut state), vec![zorb()]);
}

#[test]
fn composer_drops_emoticon_removed_from_body() {
    let mut state = open_with_packs();
    pick_zorb(&mut state);
    state.set_text_unchecked("no emoji now");
    send(&mut state);
    assert!(sent_emoticons(&mut state).is_empty());
}

#[test]
fn effect_command_sends_its_custom_emoji_as_an_image() {
    // The effect keeps its plain trigger emoji (the other clients start the effect from it), and
    // the custom emoji of the text goes with the message as an image.
    let mut state = open_with_packs();
    pick_zorb(&mut state);
    state.set_text_unchecked("/confetti :zorb:");
    send(&mut state);
    let sent = messages(&mut state).into_iter().find_map(|cmd| match cmd {
        TimelineCmd::SendText {
            body, emoticons, ..
        } => Some((body, emoticons)),
        _ => None,
    });
    let trigger = crate::widgets::effects::Kind::Confetti.emoji();
    assert_eq!(sent, Some((format!(":zorb: {trigger}"), vec![zorb()])));
}

#[test]
fn composer_thread_send_carries_emoticons() {
    let mut state = State::default();
    state.set_thread(Some(room()), Some(EventId::from("$root")));
    let request = packs_request(&mut state);
    answer_packs(&mut state, request, vec![zorb_pack()]);
    pick_zorb(&mut state);
    send(&mut state);
    assert_eq!(sent_emoticons(&mut state), vec![zorb()]);
}

#[test]
fn thread_mode_sends_thread_text() {
    let mut state = open();
    state.set_thread(Some(room()), Some(EventId::from("$root")));
    type_text(&mut state, "hi");
    send(&mut state);
    let cmds = messages(&mut state);
    assert!(
        matches!(
            cmds.as_slice(),
            [TimelineCmd::SendThreadText { root, body, in_reply_to: None, .. }]
                if *root == EventId::from("$root") && body == "hi"
        ),
        "{cmds:?}"
    );
}

#[test]
fn thread_mode_reply_sets_in_reply_to() {
    let mut state = open();
    state.set_thread(Some(room()), Some(EventId::from("$root")));
    let _ = state.reply_to(&event("$inside", "@alice:example.org", "Hi", false));
    type_text(&mut state, "fine");
    send(&mut state);
    let cmds = messages(&mut state);
    assert!(
        matches!(
            cmds.as_slice(),
            [TimelineCmd::SendThreadText { in_reply_to: Some(to), body, .. }]
                if *to == EventId::from("$inside") && body == "fine"
        ),
        "{cmds:?}"
    );
}

#[test]
fn thread_mode_sends_attachments_as_thread_replies() {
    let mut state = open();
    state.set_thread(Some(room()), Some(EventId::from("$root")));
    two_files(&mut state);
    send(&mut state);
    let cmds = messages(&mut state);
    assert!(
        matches!(
            cmds.as_slice(),
            [TimelineCmd::SendAttachment { name, thread: Some(root), .. }]
                if name == "a.txt" && *root == EventId::from("$root")
        ),
        "{cmds:?}"
    );
    assert!(other_intents(&mut state).is_empty());
}

/// The request of the first attachment sent.
pub(super) fn attachment_request(state: &mut State) -> RequestId {
    messages(state)
        .into_iter()
        .find_map(|cmd| match cmd {
            TimelineCmd::SendAttachment { request, .. } => Some(request),
            _ => None,
        })
        .expect("an attachment was sent")
}

#[test]
fn refused_attachment_notifies_with_its_name() {
    let mut state = open();
    let _ = state.add_attachment(Attachment::new("video.mp4", "video/mp4", vec![1, 2]));
    send(&mut state);
    let request = attachment_request(&mut state);
    let _ = state.on_event(&Event::Error {
        area: Area::Timeline,
        request: Some(request),
        kind: ErrorKind::Other("file too large: 60 MiB, the limit is 50 MiB".to_owned()),
    });
    let intents = other_intents(&mut state);
    assert!(
        matches!(
            intents.as_slice(),
            [Intent::Notify(text)]
                if text.contains("video.mp4") && text.contains("file too large")
        ),
        "{intents:?}"
    );
}

#[test]
fn queued_attachment_is_forgotten() {
    let mut state = open();
    let _ = state.add_attachment(Attachment::new("notes.txt", "text/plain", vec![1]));
    send(&mut state);
    let request = attachment_request(&mut state);
    let _ = state.on_event(&Event::Timeline(TimelineEvt::Queued {
        request,
        room: room(),
    }));
    let _ = state.on_event(&Event::Error {
        area: Area::Timeline,
        request: Some(request),
        kind: ErrorKind::Other("late".to_owned()),
    });
    assert!(other_intents(&mut state).is_empty());
}

#[test]
fn set_room_other_room_clears_thread() {
    let mut state = open();
    state.set_thread(Some(room()), Some(EventId::from("$root")));
    assert_eq!(state.thread(), Some(&EventId::from("$root")));
    state.set_room(Some(RoomId::from("!other:example.org")));
    assert!(state.thread().is_none());
}

#[test]
fn cancel_edit_clears_the_text_and_cancel_reply_keeps_it() {
    let mut state = open();
    let _ = state.edit(&event("$own", "@em:example.org", "Fine", true));
    let _ = state.update(Message::CancelMode);
    assert_eq!(state.mode, Mode::Normal);
    assert!(state.editor.is_empty());

    let _ = state.reply_to(&event("$alice", "@alice:example.org", "Hi", false));
    type_text(&mut state, "ok");
    let _ = state.update(Message::CancelMode);
    assert_eq!(state.mode, Mode::Normal);
    assert_eq!(state.editor.text(), "ok");
}

#[test]
fn escape_leaves_the_edit_and_the_reply_like_cancel() {
    let mut state = open();
    let _ = state.edit(&event("$own", "@em:example.org", "Fine", true));
    assert!(state.leave_mode().is_some());
    assert_eq!(state.mode, Mode::Normal);
    assert!(state.editor.is_empty());
    assert!(
        state.leave_mode().is_none(),
        "a new message has nothing to leave"
    );

    let _ = state.reply_to(&event("$alice", "@alice:example.org", "Hi", false));
    type_text(&mut state, "ok");
    assert!(state.leave_mode().is_some());
    assert_eq!(state.mode, Mode::Normal);
    assert_eq!(state.editor.text(), "ok");
}

#[test]
fn reply_after_edit_drops_the_edit_text() {
    let mut state = open();
    let _ = state.edit(&event("$own", "@em:example.org", "Fine", true));
    let _ = state.reply_to(&event("$alice", "@alice:example.org", "Hi", false));
    assert!(state.editor.is_empty());
    type_text(&mut state, "ok");
    send(&mut state);
    let cmds = messages(&mut state);
    assert!(
        matches!(
            cmds.as_slice(),
            [TimelineCmd::Reply { body, .. }] if body == "ok"
        ),
        "{cmds:?}"
    );
}

#[test]
fn quote_prepends_to_an_existing_draft() {
    let mut state = open();
    state.set_text_unchecked("hi");
    let _ = state.quote("> a\n\n");
    assert_eq!(state.text(), "> a\n\nhi");
}

#[test]
fn quote_in_an_empty_composer_gives_the_quote_alone() {
    let mut state = open();
    let _ = state.quote("> a\n> b\n\n");
    assert_eq!(state.text(), "> a\n> b\n\n");
}

#[test]
fn edit_is_refused_while_attachments_are_pending() {
    let mut state = open();
    let _ = state.add_attachment(Attachment::new(
        "notes.bin",
        "application/octet-stream",
        vec![1, 2],
    ));
    let _ = state.edit(&event("$own", "@em:example.org", "Fine", true));
    assert_eq!(state.mode, Mode::Normal);
    assert!(state.editor.is_empty());
    assert_eq!(state.editor.attachments().len(), 1);
}

#[test]
fn edit_of_an_emote_prefills_me() {
    let mut state = open();
    let mut emote = event("$own", "@em:example.org", "waves", true);
    if let TimelineContent::Message(content) = &mut emote.content {
        content.kind = MessageKind::Emote;
    }
    let _ = state.edit(&emote);
    assert_eq!(state.editor.text(), "/me waves");
}

#[test]
fn emoji_picker_counts_as_an_open_popup() {
    let mut state = State::default();
    state.set_room(Some(room()));
    assert!(!state.popup_open());
    let _ = state.update(Message::TogglePicker);
    assert!(state.popup_open());
    let _ = state.update(Message::TogglePicker);
    assert!(!state.popup_open());
}
