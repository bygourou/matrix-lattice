use super::*;

pub(super) fn target(id: &str) -> actions::Target {
    actions::Target {
        room: RoomId::from("!design:lattice.test"),
        key: EventKey::Remote(EventId::from(id)),
    }
}

/// A timeline item of one message, with the event ID `id`.
pub(super) fn message_item(id: &str) -> TimelineItem {
    use lattice_core::api::timeline::{
        EventItem, MessageContent, MessageKind, TimelineContent, TimelineItemId,
    };
    TimelineItem {
        id: TimelineItemId(id.to_owned()),
        kind: TimelineItemKind::Event(Box::new(EventItem {
            key: EventKey::Remote(EventId::from(id)),
            sender: UserId::from("@alice:lattice.test"),
            sender_name: Some("Alice".to_owned()),
            sender_avatar: None,
            timestamp_ms: 0,
            is_own: false,
            content: TimelineContent::Message(MessageContent {
                mentions_room: false,
                body: "Hello".to_owned(),
                formatted_html: None,
                kind: MessageKind::Text,
            }),
            reactions: Vec::new(),
            read_by: Vec::new(),
            send_state: None,
            edited: false,
            in_reply_to: None,
            thread_root: None,
            thread_summary: None,
            shield: None,
            can_edit: false,
            can_reply: true,
            redaction_pending: false,
            redaction: None,
        })),
    }
}

#[test]
fn home_buttons_queue_the_room_list_compose_intents() {
    let mut state = State::default();
    let _task = state.update(Message::StartChat);
    let _task = state.update(Message::NewRoom);
    let _task = state.update(Message::ExploreRooms);
    assert_eq!(
        state.take_intents(),
        [Intent::StartChat, Intent::NewRoom, Intent::ExploreRooms]
    );
}

#[test]
fn reply_action_shows_up_in_intents() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let _ = state.update(Message::Action(actions::Message::Reply(target("$reply"))));
    assert_eq!(
        state.take_intents(),
        vec![Intent::Reply(EventKey::Remote(EventId::from("$reply")))]
    );
}

#[test]
fn mark_read_is_private_when_receipts_off() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    state.set_prefs(DisplayPrefs {
        send_read_receipts: false,
        ..DisplayPrefs::default()
    });
    let _ = state.take_outbox();
    let _ = state.on_diff(ListDiff::Reset(vec![message_item("$one")]));
    let outbox = state.take_outbox();
    assert!(
        outbox.iter().any(|command| matches!(
            command,
            Command::Timeline(TimelineCmd::MarkRead { private: true, .. })
        )),
        "{outbox:?}"
    );
}

#[test]
fn typing_line_hidden_when_typing_display_off() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    state.set_prefs(DisplayPrefs {
        show_typing_notifications: false,
        ..DisplayPrefs::default()
    });
    let _ = state.on_event(&Event::Timeline(TimelineEvt::Typing {
        room: RoomId::from("!design:lattice.test"),
        users: vec![UserId::from("@bob:lattice.test")],
    }));
    assert!(state.typing_line_text().is_none());
    state.set_prefs(DisplayPrefs::default());
    assert!(state.typing_line_text().is_some());
}

#[test]
fn typing_line_clears_when_the_server_stops_answering() {
    use lattice_core::api::rooms::SyncStatus;
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let _ = state.on_event(&Event::Timeline(TimelineEvt::Typing {
        room: RoomId::from("!design:lattice.test"),
        users: vec![UserId::from("@bob:lattice.test")],
    }));
    assert!(state.typing_line_text().is_some());

    let _ = state.on_event(&Event::Rooms(RoomsEvt::SyncState(SyncStatus::Running)));
    assert!(
        state.typing_line_text().is_some(),
        "a healthy sync keeps it"
    );

    let _ = state.on_event(&Event::Rooms(RoomsEvt::SyncState(SyncStatus::Stalled)));
    assert!(state.typing_line_text().is_none());
}

#[test]
fn typing_line_masks_the_names_in_streamer_mode() {
    use crate::widgets::avatar::set_streamer_mode;
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let _ = state.on_event(&Event::Timeline(TimelineEvt::Typing {
        room: RoomId::from("!design:lattice.test"),
        users: vec![UserId::from("@bob:lattice.test")],
    }));
    set_streamer_mode(true);
    let masked = state.typing_line_text();
    set_streamer_mode(false);
    assert_eq!(
        masked,
        Some(format!("{} is typing…", streamer::MASK)),
        "the flag is read when the line is drawn"
    );
    assert_eq!(
        state.typing_line_text(),
        Some("@bob:lattice.test is typing…".to_owned())
    );
}

/// A local echo of a message sent in `txn`, still sending.
pub(super) fn sending_item(txn: &str) -> TimelineItem {
    use lattice_core::api::timeline::SendState;
    let mut item = message_item(txn);
    if let TimelineItemKind::Event(event) = &mut item.kind {
        event.key = EventKey::Local(txn.to_owned());
        event.is_own = true;
        event.send_state = Some(SendState::Sending);
    }
    item
}

#[test]
fn upload_progress_is_kept_for_open_room() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    state.take_outbox();
    let _ = state.on_diff(ListDiff::Reset(vec![sending_item("txn-1")]));
    let _ = state.on_event(&Event::Timeline(TimelineEvt::UploadProgress {
        room: RoomId::from("!design:lattice.test"),
        key: EventKey::Local("txn-1".to_owned()),
        sent: 40,
        total: 100,
    }));
    let progress = state.tiles.upload(&EventKey::Local("txn-1".to_owned()));
    assert_eq!(progress, Some(40));
}

#[test]
fn upload_progress_is_kept_across_a_reset_while_the_echo_sends() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    state.take_outbox();
    let _ = state.on_diff(ListDiff::Reset(vec![sending_item("txn-1")]));
    let _ = state.on_event(&Event::Timeline(TimelineEvt::UploadProgress {
        room: RoomId::from("!design:lattice.test"),
        key: EventKey::Local("txn-1".to_owned()),
        sent: 40,
        total: 100,
    }));
    let _ = state.on_diff(ListDiff::Reset(vec![sending_item("txn-1")]));
    assert_eq!(
        state.tiles.upload(&EventKey::Local("txn-1".to_owned())),
        Some(40)
    );
}

#[test]
fn upload_progress_for_an_echo_not_sending_is_ignored() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    state.take_outbox();
    let _ = state.on_event(&Event::Timeline(TimelineEvt::UploadProgress {
        room: RoomId::from("!design:lattice.test"),
        key: EventKey::Local("txn-unknown".to_owned()),
        sent: 40,
        total: 100,
    }));
    assert!(
        state
            .tiles
            .upload(&EventKey::Local("txn-unknown".to_owned()))
            .is_none()
    );
}

#[test]
fn upload_progress_other_room_is_ignored() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    state.take_outbox();
    let _ = state.on_diff(ListDiff::Reset(vec![sending_item("txn-1")]));
    let _ = state.on_event(&Event::Timeline(TimelineEvt::UploadProgress {
        room: RoomId::from("!other:lattice.test"),
        key: EventKey::Local("txn-1".to_owned()),
        sent: 40,
        total: 100,
    }));
    assert!(
        state
            .tiles
            .upload(&EventKey::Local("txn-1".to_owned()))
            .is_none()
    );
}

#[test]
fn upload_entry_dropped_when_sent() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    state.take_outbox();
    let _ = state.on_diff(ListDiff::Reset(vec![sending_item("txn-1")]));
    let _ = state.on_event(&Event::Timeline(TimelineEvt::UploadProgress {
        room: RoomId::from("!design:lattice.test"),
        key: EventKey::Local("txn-1".to_owned()),
        sent: 100,
        total: 100,
    }));
    let _ = state.on_diff(ListDiff::Reset(vec![message_item("$sent")]));
    assert!(
        state
            .tiles
            .upload(&EventKey::Local("txn-1".to_owned()))
            .is_none()
    );
}

#[test]
fn voice_toggle_becomes_intent_with_source() {
    use lattice_core::api::MxcUri;
    use lattice_core::api::timeline::{
        FileInfo, MessageContent, MessageKind, TimelineContent, VoiceInfo,
    };
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let source = MediaRef {
        uri: MxcUri::from("mxc://lattice.test/voice"),
        source_json: "{}".to_owned(),
    };
    let mut voice = message_item("$voice");
    if let TimelineItemKind::Event(event) = &mut voice.kind {
        event.content = TimelineContent::Message(MessageContent {
            mentions_room: false,
            body: "voice".to_owned(),
            formatted_html: None,
            kind: MessageKind::Voice(VoiceInfo {
                file: FileInfo {
                    source: source.clone(),
                    filename: None,
                    size: None,
                    mimetype: None,
                },
                duration_ms: Some(42_000),
                waveform: vec![0.5; 10],
            }),
        });
    }
    let _ = state.on_diff(ListDiff::Reset(vec![voice]));
    let _ = state.take_outbox();
    let key = EventKey::Remote(EventId::from("$voice"));
    let _ = state.update(Message::Tile(tiles::Message::Voice(
        key.clone(),
        tiles::VoiceAction::Toggle,
    )));
    let _ = state.update(Message::Tile(tiles::Message::Voice(
        key.clone(),
        tiles::VoiceAction::Seek(0.25),
    )));
    assert_eq!(
        state.take_intents(),
        vec![
            Intent::Voice {
                key: key.clone(),
                source: source.clone(),
                action: tiles::VoiceAction::Toggle,
            },
            Intent::Voice {
                key,
                source,
                action: tiles::VoiceAction::Seek(0.25),
            },
        ]
    );
    assert!(state.take_outbox().is_empty());
}

#[test]
fn download_click_queues_save_media_intent() {
    use lattice_core::api::MxcUri;
    use lattice_core::api::timeline::{FileInfo, MessageContent, MessageKind, TimelineContent};
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let source = MediaRef {
        uri: MxcUri::from("mxc://lattice.test/notes"),
        source_json: "{}".to_owned(),
    };
    let mut file = message_item("$file");
    if let TimelineItemKind::Event(event) = &mut file.kind {
        event.content = TimelineContent::Message(MessageContent {
            mentions_room: false,
            body: "notes".to_owned(),
            formatted_html: None,
            kind: MessageKind::File(FileInfo {
                source: source.clone(),
                filename: Some("notes.pdf".to_owned()),
                size: None,
                mimetype: None,
            }),
        });
    }
    let _ = state.on_diff(ListDiff::Reset(vec![file]));
    let _ = state.take_outbox();
    let _ = state.update(Message::Tile(tiles::Message::Download(EventKey::Remote(
        EventId::from("$file"),
    ))));
    assert_eq!(
        state.take_intents(),
        vec![Intent::SaveMedia {
            source,
            name: "notes.pdf".to_owned(),
        }]
    );
    assert!(state.take_outbox().is_empty());
}

#[test]
fn image_click_queues_open_image_intent_with_the_full_file() {
    use lattice_core::api::MxcUri;
    use lattice_core::api::timeline::{ImageInfo, MessageContent, MessageKind, TimelineContent};
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let source = MediaRef {
        uri: MxcUri::from("mxc://lattice.test/photo"),
        source_json: "{}".to_owned(),
    };
    let mut picture = message_item("$photo");
    if let TimelineItemKind::Event(event) = &mut picture.kind {
        event.content = TimelineContent::Message(MessageContent {
            mentions_room: false,
            body: "photo.png".to_owned(),
            formatted_html: None,
            kind: MessageKind::Image(ImageInfo {
                source: source.clone(),
                thumbnail: None,
                width: Some(640),
                height: Some(480),
                blurhash: None,
                mimetype: None,
            }),
        });
    }
    let _ = state.on_diff(ListDiff::Reset(vec![picture]));
    let _ = state.take_outbox();
    let _ = state.update(Message::Tile(tiles::Message::OpenImage(EventKey::Remote(
        EventId::from("$photo"),
    ))));
    let intents = state.take_intents();
    assert_eq!(intents.len(), 1);
    let Intent::OpenImage(opened) = &intents[0] else {
        panic!("an open-image intent, got {intents:?}");
    };
    assert_eq!(opened.source, source);
    assert_eq!(opened.name, "photo.png");
    assert_eq!(opened.declared, Some((640, 480)));
    assert!(state.take_outbox().is_empty());
}

#[test]
fn open_image_of_an_unknown_event_queues_nothing() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let _ = state.update(Message::Tile(tiles::Message::OpenImage(EventKey::Remote(
        EventId::from("$gone"),
    ))));
    assert!(state.take_intents().is_empty());
}

#[test]
fn video_tile_click_becomes_open_video_intent() {
    use lattice_core::api::MxcUri;
    use lattice_core::api::timeline::{
        FileInfo, MessageContent, MessageKind, TimelineContent, VideoInfo,
    };
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let source = MediaRef {
        uri: MxcUri::from("mxc://lattice.test/clip"),
        source_json: "{}".to_owned(),
    };
    let mut clip = message_item("$clip");
    if let TimelineItemKind::Event(event) = &mut clip.kind {
        event.content = TimelineContent::Message(MessageContent {
            mentions_room: false,
            body: "clip.webm".to_owned(),
            formatted_html: None,
            kind: MessageKind::Video(VideoInfo {
                file: FileInfo {
                    source: source.clone(),
                    filename: None,
                    size: None,
                    mimetype: None,
                },
                thumbnail: None,
                width: None,
                height: None,
                blurhash: None,
                duration_ms: Some(2_000),
            }),
        });
    }
    let _ = state.on_diff(ListDiff::Reset(vec![clip]));
    let _ = state.take_outbox();
    let _ = state.update(Message::Tile(tiles::Message::OpenVideo(EventKey::Remote(
        EventId::from("$clip"),
    ))));
    let intents = state.take_intents();
    assert_eq!(intents.len(), 1);
    let Intent::OpenVideo(opened) = &intents[0] else {
        panic!("an open-video intent, got {intents:?}");
    };
    assert_eq!(opened.source, source);
    assert_eq!(opened.name, "clip.webm");
    assert_eq!(opened.sender, "Alice");
    assert!(state.take_outbox().is_empty());
}

#[test]
fn download_of_an_unknown_event_queues_nothing() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let _ = state.update(Message::Tile(tiles::Message::Download(EventKey::Remote(
        EventId::from("$gone"),
    ))));
    assert!(state.take_intents().is_empty());
}

#[test]
fn thread_summary_link_queues_open_thread() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let _ = state.update(Message::Tile(tiles::Message::Decoration(
        tiles::decorations::Message::OpenThread(EventId::from("$root")),
    )));
    assert_eq!(
        state.take_intents(),
        vec![Intent::OpenThread(EventId::from("$root"))]
    );
}

#[test]
fn edited_marker_click_queues_edit_history() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let _ = state.update(Message::Tile(tiles::Message::Decoration(
        tiles::decorations::Message::EditHistory(EventId::from("$edited")),
    )));
    assert_eq!(
        state.take_intents(),
        vec![Intent::EditHistory(MessageRef {
            room: RoomId::from("!design:lattice.test"),
            event: EventId::from("$edited"),
            thread: None,
        })]
    );
}

#[test]
fn view_edit_history_action_forwards_intent() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let _ = state.update(Message::Action(actions::Message::ViewEditHistory(target(
        "$edited",
    ))));
    assert_eq!(
        state.take_intents(),
        vec![Intent::EditHistory(MessageRef {
            room: RoomId::from("!design:lattice.test"),
            event: EventId::from("$edited"),
            thread: None,
        })]
    );
}

#[test]
fn reply_in_thread_action_forwards_open_thread() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let _ = state.update(Message::Action(actions::Message::ReplyInThread(target(
        "$root",
    ))));
    assert_eq!(
        state.take_intents(),
        vec![Intent::OpenThread(EventId::from("$root"))]
    );
}

#[test]
fn pill_click_emits_open_permalink() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let _ = state.update(Message::Tile(tiles::Message::OpenPermalink(
        "https://matrix.to/#/@alice:lattice.test".to_owned(),
    )));
    assert_eq!(
        state.take_intents(),
        vec![Intent::OpenPermalink(
            "https://matrix.to/#/@alice:lattice.test".to_owned()
        )]
    );
}

#[test]
fn open_asks_the_room_settings() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let asked = state.take_outbox().into_iter().any(|command| {
        matches!(
            command,
            Command::Rooms(RoomsCmd::GetRoomSettings { room, .. })
                if room == RoomId::from("!design:lattice.test")
        )
    });
    assert!(asked);
}

#[test]
fn confirm_remove_after_ask_queues_redact() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    state.take_outbox();
    let _ = state.update(Message::Action(actions::Message::AskRemove(target(
        "$gone",
    ))));
    let _ = state.update(Message::Action(actions::Message::ConfirmRemove));
    let outbox = state.take_outbox();
    assert!(
        outbox.iter().any(|command| matches!(
            command,
            Command::Timeline(TimelineCmd::Redact { key, .. })
                if *key == EventKey::Remote(EventId::from("$gone"))
        )),
        "{outbox:?}"
    );
}

#[test]
fn close_queues_close_and_stop_watching_typing() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    state.take_outbox();
    state.close();
    let outbox = state.take_outbox();
    assert!(
        outbox
            .iter()
            .any(|command| matches!(command, Command::Timeline(TimelineCmd::StopWatchTyping)))
    );
    assert!(outbox.iter().any(|command| matches!(
        command,
        Command::Timeline(TimelineCmd::Close { room }) if room.as_str() == "!design:lattice.test"
    )));
    assert!(state.current().is_none());
}

#[test]
fn on_diff_is_ignored_when_not_joined() {
    let mut state = State::default();
    state.open(invited("!team:lattice.test"));
    state.take_outbox();
    let _ = state.on_diff(ListDiff::Reset(vec![message_item("$stale")]));
    assert!(state.list.items().is_empty());
    assert!(state.take_outbox().is_empty());
}

#[test]
fn joined_to_left_closes_the_timeline() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    state.take_outbox();
    state.set_summary(summary("!design:lattice.test", Membership::Left));
    let outbox = state.take_outbox();
    assert!(
        outbox
            .iter()
            .any(|command| matches!(command, Command::Timeline(TimelineCmd::Close { .. })))
    );
    assert!(state.timeline_room().is_none());
}

#[test]
fn paginate_error_frees_the_edge() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    state.take_outbox();
    let _ = state.on_diff(ListDiff::Append(Vec::new()));
    let request = state
        .take_outbox()
        .into_iter()
        .find_map(|command| match command {
            Command::Timeline(TimelineCmd::PaginateBackwards { request, .. }) => Some(request),
            _ => None,
        })
        .expect("a pagination request");
    let _ = state.on_event(&Event::Error {
        area: Area::Timeline,
        request: Some(request),
        kind: ErrorKind::Network,
    });
    assert!(state.paginate_request.is_none());
    let _ = state.on_diff(ListDiff::Append(Vec::new()));
    assert!(
        state.take_outbox().iter().any(|command| matches!(
            command,
            Command::Timeline(TimelineCmd::PaginateBackwards { .. })
        )),
        "a failed page can be asked again"
    );
}

#[test]
fn accept_invite_queues_command() {
    let mut state = State::default();
    state.open(invited("!team:lattice.test"));
    state.take_outbox();
    let _ = state.update(Message::Invite(invite::Message::Accept));
    let outbox = state.take_outbox();
    assert!(
        outbox.iter().any(|command| matches!(
            command,
            Command::Rooms(RoomsCmd::AcceptInvite { room, .. }) if room.as_str() == "!team:lattice.test"
        )),
        "{outbox:?}"
    );
}

#[test]
fn accept_of_a_verification_request_tile_queues_the_intent() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let flow = lattice_core::api::crypto::VerificationFlow {
        user: UserId::from("@alice:lattice.test"),
        flow_id: "$request".to_owned(),
    };
    let _ = state.update(Message::Tile(tiles::Message::AcceptVerification(
        flow.clone(),
    )));
    assert_eq!(state.take_intents(), [Intent::AcceptVerification(flow)]);
}

#[test]
fn a_batch_of_diffs_gives_the_same_list_as_the_diffs_one_by_one() {
    let diffs = || {
        vec![
            ListDiff::Reset(vec![message_item("$b")]),
            ListDiff::PushFront(message_item("$a")),
            ListDiff::PushBack(message_item("$c")),
        ]
    };
    let ids = |state: &State| -> Vec<String> {
        state
            .list
            .items()
            .iter()
            .map(|item| item.id.0.clone())
            .collect()
    };
    let mut one_by_one = State::default();
    one_by_one.open(joined("!design:lattice.test"));
    for diff in diffs() {
        let _ = one_by_one.on_diff(diff);
    }
    let mut batch = State::default();
    batch.open(joined("!design:lattice.test"));
    let _ = batch.on_diffs(diffs());
    assert_eq!(ids(&batch), ids(&one_by_one));
    assert_eq!(ids(&batch).len(), 3);
}
