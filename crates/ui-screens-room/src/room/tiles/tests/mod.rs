use core_api::media::MediaRef;
use core_api::timeline::{
    FileInfo, ImageInfo, MembershipChange, MembershipKind, MessageContent, MessageKind, Poll,
    PollAnswer, PollKind, ProfileChange, StateChange, TimelineContent, VirtualItem,
};
use std::path::PathBuf;

use core_api::rooms::{Member, MemberState};
use core_api::{Area, ErrorKind, MediaCmd, MediaEvt, MxcUri, RequestId, UserId};

use super::testing::{item, item_with_id};
use super::*;
use crate::widgets::media::image::Status;

fn joined(user: &str) -> TimelineItem {
    item(
        "@actor:x",
        None,
        TimelineContent::Membership(MembershipChange {
            user: UserId::from(user),
            change: MembershipKind::Joined,
            reason: None,
            user_name: None,
        }),
    )
}

fn items() -> Vec<TimelineItem> {
    vec![joined("@a:x"), joined("@b:x"), joined("@c:x")]
}

fn message() -> TimelineItem {
    item("@carol:x", None, TimelineContent::Redacted)
}

/// A membership change of `user` made by `sender`.
fn membership(sender: &str, user: &str, change: MembershipKind) -> TimelineItem {
    item(
        sender,
        None,
        TimelineContent::Membership(MembershipChange {
            user: UserId::from(user),
            change,
            reason: None,
            user_name: None,
        }),
    )
}

/// A display name change of `user`.
fn renamed(user: &str) -> TimelineItem {
    item(
        user,
        None,
        TimelineContent::ProfileChange(ProfileChange {
            user: UserId::from(user),
            display_name: Some((Some("Old".to_owned()), Some("New".to_owned()))),
            avatar: None,
        }),
    )
}

/// A state of the timeline with the display settings `prefs`.
fn with_prefs(prefs: DisplayPrefs, rows: &[TimelineItem]) -> State {
    let mut state = State::default();
    state.set_prefs(prefs, rows);
    state
}

#[test]
fn join_leave_hidden_when_switch_off() {
    let rows = vec![
        joined("@a:x"),
        membership("@b:x", "@b:x", MembershipKind::Left),
        message(),
        membership("@mod:x", "@c:x", MembershipKind::Kicked),
    ];
    let state = with_prefs(DisplayPrefs::default(), &rows);
    assert!(!state.is_hidden(&rows[0]));
    assert!(!state.is_hidden(&rows[3]));

    let off = DisplayPrefs {
        show_join_leaves: false,
        ..DisplayPrefs::default()
    };
    let state = with_prefs(off, &rows);
    assert!(state.is_hidden(&rows[0]));
    assert!(state.is_hidden(&rows[1]));
    // Another user's leave (a kick) is always shown.
    assert!(!state.is_hidden(&rows[3]));
}

#[test]
fn knock_accepted_is_hidden_as_a_join() {
    let rows = vec![membership("@mod:x", "@c:x", MembershipKind::KnockAccepted)];
    let off = DisplayPrefs {
        show_join_leaves: false,
        ..DisplayPrefs::default()
    };
    assert!(!with_prefs(DisplayPrefs::default(), &rows).is_hidden(&rows[0]));
    assert!(with_prefs(off, &rows).is_hidden(&rows[0]));
}

#[test]
fn redacted_hidden_when_switch_off() {
    let rows = vec![message()];
    let off = DisplayPrefs {
        show_redactions: false,
        ..DisplayPrefs::default()
    };
    assert!(!with_prefs(DisplayPrefs::default(), &rows).is_hidden(&rows[0]));
    assert!(with_prefs(off, &rows).is_hidden(&rows[0]));
}

#[test]
fn profile_changes_hidden_by_their_own_switch() {
    let rows = vec![renamed("@a:x")];
    let no_names = DisplayPrefs {
        show_displayname_changes: false,
        ..DisplayPrefs::default()
    };
    let no_avatars = DisplayPrefs {
        show_avatar_changes: false,
        ..DisplayPrefs::default()
    };
    assert!(with_prefs(no_names, &rows).is_hidden(&rows[0]));
    assert!(!with_prefs(no_avatars, &rows).is_hidden(&rows[0]));
}

#[test]
fn space_relations_are_never_shown() {
    let relation = |content| item("@a:x", None, content);
    let rows = vec![
        relation(TimelineContent::Invalid {
            event_type: "m.space.parent".to_owned(),
            error: "empty content".to_owned(),
        }),
        relation(TimelineContent::Unsupported {
            description: "m.space.child".to_owned(),
        }),
        relation(TimelineContent::State(StateChange::Other(
            "m.space.child".to_owned(),
        ))),
        relation(TimelineContent::Invalid {
            event_type: "m.broken".to_owned(),
            error: "bad json".to_owned(),
        }),
    ];
    let state = with_prefs(DisplayPrefs::default(), &rows);
    assert!(state.is_hidden(&rows[0]));
    assert!(state.is_hidden(&rows[1]));
    assert!(state.is_hidden(&rows[2]));
    assert!(!state.is_hidden(&rows[3]));
}

#[test]
fn clear_keeps_the_display_prefs() {
    let rows = vec![message()];
    let off = DisplayPrefs {
        show_redactions: false,
        ..DisplayPrefs::default()
    };
    let mut state = with_prefs(off, &rows);
    state.clear();
    state.regroup(&rows);
    assert!(state.is_hidden(&rows[0]));
}

/// A text row of `id` with `body`, from alice.
fn text_row(id: &str, body: &str) -> TimelineItem {
    item_with_id(
        id,
        "@alice:x",
        None,
        TimelineContent::Message(MessageContent {
            mentions_room: false,
            body: body.to_owned(),
            formatted_html: None,
            kind: MessageKind::Text,
        }),
    )
}

/// The link preview requests the tiles queued since the last call.
fn preview_requests(state: &mut State) -> usize {
    state
        .take_outbox()
        .iter()
        .filter(|command| {
            matches!(
                command,
                Command::Media(core_api::MediaCmd::UrlPreview { .. })
            )
        })
        .count()
}

#[test]
fn previews_asked_when_the_settings_and_the_room_allow() {
    let rows = vec![text_row("a", "https://a.example/x")];
    let mut state = with_prefs(DisplayPrefs::default(), &rows);
    state.set_room_previews(true);
    assert_eq!(preview_requests(&mut state), 1);
}

#[test]
fn previews_not_asked_when_the_account_turns_them_off() {
    let rows = vec![text_row("a", "https://a.example/x")];
    let off = DisplayPrefs {
        url_previews: false,
        ..DisplayPrefs::default()
    };
    let mut state = with_prefs(off, &rows);
    state.set_room_previews(true);
    assert_eq!(preview_requests(&mut state), 0);
}

#[test]
fn previews_in_an_encrypted_room_need_the_e2ee_setting() {
    let rows = vec![text_row("a", "https://a.example/x")];
    let mut state = State::default();
    state.set_room_previews(true);
    state.set_encrypted(true);
    state.set_prefs(DisplayPrefs::default(), &rows);
    assert_eq!(preview_requests(&mut state), 0);
    let e2ee = DisplayPrefs {
        url_previews_e2ee: true,
        ..DisplayPrefs::default()
    };
    state.set_prefs(e2ee, &rows);
    assert_eq!(preview_requests(&mut state), 1);
}

#[test]
fn no_preview_asked_before_the_room_settings_answer() {
    let rows = vec![text_row("a", "https://a.example/x")];
    let mut state = with_prefs(DisplayPrefs::default(), &rows);
    assert_eq!(preview_requests(&mut state), 0);
    state.set_room_previews(false);
    assert_eq!(preview_requests(&mut state), 0);
    state.set_room_previews(true);
    assert_eq!(preview_requests(&mut state), 1);
}

#[test]
fn clear_resets_the_room_answer_but_keeps_the_fetched_previews() {
    let rows = vec![text_row("a", "https://a.example/x")];
    let mut state = with_prefs(DisplayPrefs::default(), &rows);
    state.set_room_previews(true);
    assert_eq!(preview_requests(&mut state), 1);
    state.clear();
    state.set_prefs(DisplayPrefs::default(), &rows);
    assert_eq!(preview_requests(&mut state), 0);
    state.set_room_previews(true);
    assert_eq!(preview_requests(&mut state), 0);
}

/// An image of `sender`, 640 by 480 pixels, with no thumbnail.
fn image(id: &str) -> TimelineItem {
    item_with_id(
        id,
        "@alice:x",
        Some("Alice"),
        TimelineContent::Message(MessageContent {
            mentions_room: false,
            body: "photo.png".to_owned(),
            formatted_html: None,
            kind: MessageKind::Image(ImageInfo {
                source: MediaRef {
                    uri: MxcUri::from("mxc://example.org/photo"),
                    source_json: "{}".to_owned(),
                },
                thumbnail: None,
                width: Some(640),
                height: Some(480),
                blurhash: None,
                mimetype: None,
                is_animated: None,
            }),
        }),
    )
}

fn event_of(item: &TimelineItem) -> &EventItem {
    match &item.kind {
        TimelineItemKind::Event(event) => event,
        TimelineItemKind::Virtual(_) => panic!("not an event"),
    }
}

fn room() -> RoomId {
    RoomId::from("!room:example.org")
}

#[test]
fn open_link_pushes_open_url() {
    let mut state = State::default();
    let _ = state.update(Message::OpenLink("https://example.org/a".into()));
    assert!(matches!(
        state.take_outbox().as_slice(),
        [Command::Session(SessionCmd::OpenUrl { url })] if url == "https://example.org/a"
    ));
}

#[test]
fn open_link_keeps_permalinks_in_app() {
    let mut state = State::default();
    let _ = state.update(Message::OpenLink("https://matrix.to/#/@a:b.c".into()));
    let _ = state.update(Message::OpenLink("matrix:u/a:b.c".into()));
    assert!(state.take_outbox().is_empty());
}

#[test]
fn toggle_expands_then_collapses() {
    let items = items();
    let mut state = State::default();
    state.regroup(&items);
    let first = items[0].id.clone();
    let _ = state.update(Message::ToggleGroup(first.clone()));
    assert!(state.expanded.contains(&first));
    let _ = state.update(Message::ToggleGroup(first.clone()));
    assert!(!state.expanded.contains(&first));
}

#[test]
fn collapsed_group_hides_all_but_its_first_row() {
    let items = items();
    let mut state = State::default();
    state.regroup(&items);
    assert!(!state.is_hidden(&items[0]));
    assert!(state.is_hidden(&items[1]));
    assert!(state.is_hidden(&items[2]));
    let _ = state.update(Message::ToggleGroup(items[0].id.clone()));
    assert!(!state.is_hidden(&items[1]));
    assert!(!state.is_hidden(&items[2]));
}

#[test]
fn regroup_drops_the_expanded_groups_that_are_gone() {
    let items = items();
    let mut state = State::default();
    state.regroup(&items);
    let _ = state.update(Message::ToggleGroup(items[0].id.clone()));
    // None of the rows is left: the group no longer exists.
    state.regroup(&[message()]);
    assert!(state.expanded.is_empty());
}

#[test]
fn regroup_keeps_an_expanded_group_that_grew() {
    let items = items();
    let mut state = State::default();
    state.regroup(&items[..2]);
    let _ = state.update(Message::ToggleGroup(items[0].id.clone()));
    state.regroup(&items);
    assert!(state.expanded.contains(&items[0].id));
    assert!(state.expanded.contains(&items[2].id));
}

#[test]
fn prepend_to_an_expanded_run_keeps_it_expanded() {
    // Back-pagination adds a row above the expanded run.
    let items = items();
    let mut state = State::default();
    state.regroup(&items[1..]);
    let _ = state.update(Message::ToggleGroup(items[1].id.clone()));
    state.regroup(&items);
    assert!(state.expanded.contains(&items[0].id));
    assert!(!state.is_hidden(&items[0]));
    assert!(!state.is_hidden(&items[1]));
    assert!(!state.is_hidden(&items[2]));
}

#[test]
fn a_message_splitting_an_expanded_run_keeps_both_parts_expanded() {
    let items = vec![
        joined("@a:x"),
        joined("@b:x"),
        joined("@c:x"),
        joined("@d:x"),
    ];
    let mut state = State::default();
    state.regroup(&items);
    let _ = state.update(Message::ToggleGroup(items[0].id.clone()));
    let split = vec![
        items[0].clone(),
        items[1].clone(),
        message(),
        items[2].clone(),
        items[3].clone(),
    ];
    state.regroup(&split);
    for row in [&items[0], &items[1], &items[2], &items[3]] {
        assert!(!state.is_hidden(row), "{:?} hidden", row.id);
    }
}

#[test]
fn notice_text_dispatches_the_non_message_contents() {
    let unsupported = item(
        "@a:x",
        None,
        TimelineContent::Unsupported {
            description: "m.custom".to_owned(),
        },
    );
    let invalid = item(
        "@a:x",
        None,
        TimelineContent::Invalid {
            event_type: "m.broken".to_owned(),
            error: "bad json".to_owned(),
        },
    );
    let utd = item(
        "@a:x",
        None,
        TimelineContent::UnableToDecrypt {
            reason: "no key".to_owned(),
            cause: core_api::crypto::UtdReason::Unknown,
        },
    );
    let text_message = item(
        "@a:x",
        None,
        TimelineContent::Message(MessageContent {
            mentions_room: false,
            body: "hi".to_owned(),
            formatted_html: None,
            kind: MessageKind::Text,
        }),
    );
    assert_eq!(
        notice_text(event_of(&unsupported), &HashMap::new()),
        Some((t!("w6-tile-unsupported"), Some("m.custom".to_owned())))
    );
    assert_eq!(
        notice_text(event_of(&invalid), &HashMap::new()),
        Some((t!("w6-tile-unsupported"), Some("m.broken".to_owned())))
    );
    assert_eq!(
        notice_text(event_of(&utd), &HashMap::new()),
        Some((t!("w6-tile-utd"), Some("no key".to_owned())))
    );
    assert_eq!(notice_text(event_of(&text_message), &HashMap::new()), None);
}

/// A redacted row of `sender`, removed by `by` (with its name and reason, when known).
fn removed(sender: &str, by: Option<(&str, Option<&str>, Option<&str>)>) -> TimelineItem {
    let mut row = item(sender, None, TimelineContent::Redacted);
    if let TimelineItemKind::Event(event) = &mut row.kind {
        event.redaction = by.map(|(by, by_name, reason)| core_api::timeline::Redaction {
            by: UserId::from(by),
            by_name: by_name.map(str::to_owned),
            reason: reason.map(str::to_owned),
        });
    }
    row
}

#[test]
fn redaction_and_call_lines_hide_the_names_in_streamer_mode() {
    let answered = item("@a:x", Some("Alice"), TimelineContent::Redacted);
    let row = removed("@a:x", Some(("@mod:x", Some("Mod"), None)));
    crate::widgets::avatar::set_streamer_mode(true);
    let line = notice_text(event_of(&row), &HashMap::new());
    let call = call_line(event_of(&answered), CallNotice::Answered);
    crate::widgets::avatar::set_streamer_mode(false);
    assert_eq!(call, t!("w16-call-answered", name = streamer::MASK));
    let expected = format!("Message removed by {}", streamer::MASK);
    assert_eq!(line, Some((expected, None)));
}

#[test]
fn redacted_line_follows_element_wording() {
    let line = |row: &TimelineItem| notice_text(event_of(row), &HashMap::new());
    let deleted = Some(("Message deleted".to_owned(), None));
    // No redaction known, or the sender removed it without a reason: plain "Message deleted".
    assert_eq!(line(&removed("@a:x", None)), deleted);
    assert_eq!(line(&removed("@a:x", Some(("@a:x", None, None)))), deleted);
    // A moderator, named or not, with and without a reason.
    assert_eq!(
        line(&removed(
            "@a:x",
            Some(("@mod:x", Some("Mod"), Some("spam")))
        )),
        Some(("Message removed by Mod: spam".to_owned(), None))
    );
    assert_eq!(
        line(&removed("@a:x", Some(("@mod:x", None, None)))),
        Some(("Message removed by @mod:x".to_owned(), None))
    );
    // The sender removed it with a reason: it is no longer a plain deletion.
    assert_eq!(
        line(&removed("@a:x", Some(("@a:x", None, Some("oops"))))),
        Some(("Message removed by @a:x: oops".to_owned(), None))
    );
}

#[test]
fn redacted_line_names_the_redactor_from_the_members() {
    let names = HashMap::from([("@mod:x".to_owned(), "Mod Name".to_owned())]);
    let line = |row: &TimelineItem| notice_text(event_of(row), &names);
    // A member's name replaces the ID, with and without a reason.
    assert_eq!(
        line(&removed("@a:x", Some(("@mod:x", None, Some("spam"))))),
        Some(("Message removed by Mod Name: spam".to_owned(), None))
    );
    assert_eq!(
        line(&removed("@a:x", Some(("@mod:x", None, None)))),
        Some(("Message removed by Mod Name".to_owned(), None))
    );
    // A name the redaction carries wins over the members.
    assert_eq!(
        line(&removed("@a:x", Some(("@mod:x", Some("Carried"), None)))),
        Some(("Message removed by Carried".to_owned(), None))
    );
    // Not a member: the ID, as before.
    assert_eq!(
        line(&removed("@a:x", Some(("@gone:x", None, None)))),
        Some(("Message removed by @gone:x".to_owned(), None))
    );
}

#[test]
fn set_member_names_keeps_the_members_with_a_display_name() {
    let member = |id: &str, name: Option<&str>, avatar: Option<&str>| Member {
        id: UserId::from(id),
        display_name: name.map(str::to_owned),
        avatar: avatar.map(MxcUri::from),
        power_level: 0,
        state: MemberState::Joined,
    };
    let mut state = State::default();
    state.set_member_names(&[
        member("@mod:x", Some("Mod Name"), Some("mxc://h/mod")),
        member("@b:x", None, None),
    ]);
    assert_eq!(
        state.member_names,
        HashMap::from([("@mod:x".to_owned(), "Mod Name".to_owned())])
    );
    assert_eq!(
        state.member_avatars,
        HashMap::from([("@mod:x".to_owned(), MxcUri::from("mxc://h/mod"))])
    );
}

#[test]
fn a_removed_user_is_named_from_the_names_the_rows_carried() {
    let room = RoomId::from("!r:x");
    // sprb joined (the row carries the name), then spra removed sprb (it does not).
    let join = item(
        "@sprb:x",
        Some("sprb"),
        TimelineContent::Membership(MembershipChange {
            user: UserId::from("@sprb:x"),
            change: MembershipKind::Joined,
            reason: None,
            user_name: Some("sprb".to_owned()),
        }),
    );
    let kick = {
        let mut row = membership("@spra:x", "@sprb:x", MembershipKind::Kicked);
        if let TimelineItemKind::Event(event) = &mut row.kind {
            event.sender_name = Some("spra".to_owned());
        }
        row
    };
    let mut state = State::default();
    let _ = state.sync(&[join, kick.clone()], &room);
    assert_eq!(
        notice_text(event_of(&kick), &state.member_names),
        Some(("spra removed sprb".to_owned(), None))
    );
    // The member list is the newer source: it wins over a name seen on a row.
    state.set_member_names(&[Member {
        id: UserId::from("@sprb:x"),
        display_name: Some("Sprb Renamed".to_owned()),
        avatar: None,
        power_level: 0,
        state: MemberState::Joined,
    }]);
    assert_eq!(
        notice_text(event_of(&kick), &state.member_names),
        Some(("spra removed Sprb Renamed".to_owned(), None))
    );
}

#[test]
fn a_separator_is_not_grouped_and_not_hidden() {
    let separator = TimelineItem {
        id: TimelineItemId("start".to_owned()),
        kind: TimelineItemKind::Virtual(VirtualItem::TimelineStart),
    };
    let items = vec![joined("@a:x"), separator, joined("@b:x")];
    let mut state = State::default();
    state.regroup(&items);
    assert!(!state.is_hidden(&items[1]));
}

#[test]
fn sync_queues_one_fetch_per_image() {
    let items = vec![image("img")];
    let mut state = State::default();
    let _ = state.sync(&items, &room());
    let _ = state.sync(&items, &room());
    let commands = state.take_outbox();
    assert_eq!(commands.len(), 1, "{commands:?}");
    assert!(matches!(
        &commands[0],
        Command::Media(MediaCmd::Fetch {
            thumbnail: Some(_),
            ..
        })
    ));
}

#[test]
fn fetched_bytes_for_unknown_request_is_ignored() {
    let items = vec![image("img")];
    let mut state = State::default();
    let _ = state.sync(&items, &room());
    let unknown = Event::Media(MediaEvt::FetchedBytes {
        request: RequestId(u64::MAX),
        bytes: b"not a picture".to_vec(),
    });
    let _ = state.on_event(&unknown);
    let id = TimelineItemId("img".to_owned());
    assert_eq!(
        state.media.view(&id).map(|view| view.status()),
        Some(Status::Loading)
    );
}

#[test]
fn run_of_messages_shows_the_sender_on_its_first_row_only() {
    let items = vec![
        item_with_id(
            "a",
            "@alice:x",
            Some("Alice"),
            TimelineContent::Message(MessageContent {
                mentions_room: false,
                body: "one".to_owned(),
                formatted_html: None,
                kind: MessageKind::Text,
            }),
        ),
        item_with_id(
            "b",
            "@alice:x",
            Some("Alice"),
            TimelineContent::Message(MessageContent {
                mentions_room: false,
                body: "two".to_owned(),
                formatted_html: None,
                kind: MessageKind::Text,
            }),
        ),
    ];
    let mut state = State::default();
    state.regroup(&items);
    assert!(!state.continuations.contains(&items[0].id));
    assert!(state.continuations.contains(&items[1].id));
}

/// The request of the first fetch in `commands`.
fn fetch_request(commands: &[Command]) -> RequestId {
    match commands.first() {
        Some(Command::Media(MediaCmd::Fetch { request, .. })) => *request,
        other => panic!("no fetch: {other:?}"),
    }
}

#[test]
fn error_for_a_media_request_shows_the_failed_frame() {
    let items = vec![image("img")];
    let mut state = State::default();
    let _ = state.sync(&items, &room());
    let request = fetch_request(&state.take_outbox());
    assert_eq!(state.media.counts(), (1, 1));
    let error = Event::Error {
        area: Area::Media,
        request: Some(request),
        kind: ErrorKind::Network,
    };
    let _ = state.on_event(&error);
    // The failed fetch is no longer in flight: its picture is the failed frame.
    assert_eq!(state.media.counts(), (1, 0));
    // A second answer for the same request changes nothing.
    let _ = state.on_event(&error);
    assert_eq!(state.media.counts(), (1, 0));
}

#[test]
fn fetched_path_answer_is_routed_once() {
    let items = vec![image("img")];
    let mut state = State::default();
    let _ = state.sync(&items, &room());
    let request = fetch_request(&state.take_outbox());
    let fetched = Event::Media(MediaEvt::Fetched {
        request,
        path: PathBuf::from("/nonexistent/cache-file"),
    });
    let _ = state.on_event(&fetched);
    assert_eq!(state.media.counts().1, 0);
    // The same answer again is ignored: the request is already answered.
    let _ = state.on_event(&fetched);
    assert_eq!(state.media.counts().1, 0);
}

#[test]
fn clear_forgets_requests_and_tiles() {
    let items = vec![image("img")];
    let mut state = State::default();
    let _ = state.sync(&items, &room());
    assert_eq!(state.media.counts(), (1, 1));
    state.clear();
    assert_eq!(state.media.counts(), (0, 0));
}

fn notes_source() -> MediaRef {
    MediaRef {
        uri: MxcUri::from("mxc://example.org/notes"),
        source_json: "{}".to_owned(),
    }
}

/// A file message of alice with the event ID `id`, named `filename` when given.
fn file(id: &str, filename: Option<&str>) -> TimelineItem {
    item_with_id(
        id,
        "@alice:x",
        Some("Alice"),
        TimelineContent::Message(MessageContent {
            mentions_room: false,
            body: "notes".to_owned(),
            formatted_html: None,
            kind: MessageKind::File(FileInfo {
                source: notes_source(),
                filename: filename.map(str::to_owned),
                size: Some(12),
                mimetype: None,
            }),
        }),
    )
}

/// An audio file message of alice, named `filename` when given.
fn audio(id: &str, filename: Option<&str>) -> TimelineItem {
    item_with_id(
        id,
        "@alice:x",
        Some("Alice"),
        TimelineContent::Message(MessageContent {
            mentions_room: false,
            body: "interview".to_owned(),
            formatted_html: None,
            kind: MessageKind::Audio(FileInfo {
                source: notes_source(),
                filename: filename.map(str::to_owned),
                size: Some(4_404_019),
                mimetype: Some("audio/mpeg".to_owned()),
            }),
        }),
    )
}

#[test]
fn audio_toggle_becomes_voice_message() {
    // The app plays an audio file from its source, as a voice message: the same source, and
    // the same download name as a file.
    let track = audio("a1", Some("interview.mp3"));
    assert_eq!(voice_of(event_of(&track)), Some(notes_source()));
    assert_eq!(
        download_of(event_of(&track)),
        Some((notes_source(), "interview.mp3".to_owned()))
    );
    assert!(voice_of(event_of(&file("f1", None))).is_none());
}

#[test]
fn download_of_a_file_is_its_source_and_name() {
    let named = file("f1", Some("report.pdf"));
    assert_eq!(
        download_of(event_of(&named)),
        Some((notes_source(), "report.pdf".to_owned()))
    );
    // Without a file name, the body names the file.
    let unnamed = file("f2", None);
    assert_eq!(
        download_of(event_of(&unnamed)),
        Some((notes_source(), "notes".to_owned()))
    );
    assert!(download_of(event_of(&image("img"))).is_none());
}

#[test]
fn lightbox_of_an_image_is_its_full_file_and_declared_size() {
    let picture = lightbox_of(event_of(&image("img"))).expect("an image opens");
    assert_eq!(picture.source.uri, MxcUri::from("mxc://example.org/photo"));
    assert_eq!(picture.declared, Some((640, 480)));
    assert_eq!(picture.sender, "Alice");
    assert_eq!(picture.name, "photo.png");
    assert!(lightbox_of(event_of(&file("f1", None))).is_none());
}

#[test]
fn lightbox_of_a_sticker_is_its_image_named_by_its_alt_text() {
    let sticker = item_with_id(
        "st1",
        "@alice:x",
        Some("Alice"),
        TimelineContent::Sticker {
            body: "wave".to_owned(),
            source: MediaRef {
                uri: MxcUri::from("mxc://example.org/wave"),
                source_json: "{}".to_owned(),
            },
        },
    );
    let picture = lightbox_of(event_of(&sticker)).expect("a sticker opens");
    assert_eq!(picture.source.uri, MxcUri::from("mxc://example.org/wave"));
    assert_eq!(picture.name, "wave");
    assert_eq!(picture.declared, None);
}

#[test]
fn upload_percent_is_99_until_everything_is_sent() {
    let key = EventKey::Local("txn-1".to_owned());
    let mut state = State::default();
    state.set_upload(key.clone(), 995, 1000);
    assert_eq!(state.upload(&key), Some(99));
    state.set_upload(key.clone(), 1000, 1000);
    assert_eq!(state.upload(&key), Some(100));
    // Sent is clamped to the total.
    state.set_upload(key.clone(), 2000, 1000);
    assert_eq!(state.upload(&key), Some(100));
    state.set_upload(key.clone(), 0, 0);
    assert_eq!(state.upload(&key), Some(0));
}

#[test]
fn clear_keeps_the_thread_view_flag() {
    let mut state = State::default();
    state.set_thread_view(true);
    state.clear();
    assert!(state.thread_view);
}

#[test]
fn clear_keeps_the_map_config_and_asks_the_loading_tiles_again() {
    let mut state = State::default();
    state.set_map_tiles(Some(crate::host::MapTiles {
        url_template: "https://tiles.example.org/{z}/{x}/{y}.png".to_owned(),
        attribution: "© Example".to_owned(),
    }));
    let place = "geo:48.8566,2.3522";
    assert_eq!(state.maps.sync([place]).len(), 1);
    state.clear();
    assert_eq!(
        state.maps.sync([place]).len(),
        1,
        "the config is kept and the loading tile is asked again"
    );
    assert!(state.maps.picture(place).is_some());
}

#[test]
fn blurred_tile_hides_picture_until_revealed() {
    let mut state = State::default();
    state.set_blur(true);
    let picture = image("$photo");
    assert!(state.is_blurred(&picture, event_of(&picture)));
    let _ = state.update(Message::RevealMedia(picture.id.clone()));
    assert!(!state.is_blurred(&picture, event_of(&picture)));
}

#[test]
fn blur_off_draws_the_picture() {
    let state = State::default();
    let picture = image("$photo");
    assert!(!state.is_blurred(&picture, event_of(&picture)));
}

#[test]
fn reveal_pruned_when_item_gone() {
    let mut state = State::default();
    state.set_blur(true);
    let picture = image("$photo");
    let _ = state.update(Message::RevealMedia(picture.id.clone()));
    let _ = state.sync(std::slice::from_ref(&picture), &room());
    assert!(state.revealed_media.contains(&picture.id));
    let _ = state.sync(&[], &room());
    assert!(state.revealed_media.is_empty());
}

#[test]
fn clear_keeps_the_blur_and_forgets_the_reveals() {
    let mut state = State::default();
    state.set_blur(true);
    let picture = image("$photo");
    let _ = state.update(Message::RevealMedia(picture.id.clone()));
    state.clear();
    assert!(state.blur);
    assert!(state.is_blurred(&picture, event_of(&picture)));
}

#[test]
fn text_is_never_blurred_but_stickers_are() {
    let mut state = State::default();
    state.set_blur(true);
    let text_item = item_with_id(
        "$text",
        "@alice:x",
        Some("Alice"),
        TimelineContent::Message(MessageContent {
            mentions_room: false,
            body: "hello".to_owned(),
            formatted_html: None,
            kind: MessageKind::Text,
        }),
    );
    assert!(!state.is_blurred(&text_item, event_of(&text_item)));
    let sticker = item_with_id(
        "$sticker",
        "@alice:x",
        Some("Alice"),
        TimelineContent::Sticker {
            body: "wave".to_owned(),
            source: MediaRef {
                uri: MxcUri::from("mxc://example.org/wave"),
                source_json: "{}".to_owned(),
            },
        },
    );
    assert!(state.is_blurred(&sticker, event_of(&sticker)));
}

#[test]
fn turning_the_blur_on_hides_the_clicked_pictures_again() {
    let mut state = State::default();
    let picture = image("$photo");
    state.set_blur(true);
    let _ = state.update(Message::RevealMedia(picture.id.clone()));
    state.set_blur(true);
    assert!(!state.is_blurred(&picture, event_of(&picture)));
    state.set_blur(false);
    state.set_blur(true);
    assert!(state.is_blurred(&picture, event_of(&picture)));
}

/// A poll of three answers (`a`, `b`, `c`) with the user's `own` choice.
fn poll_of(own: &[&str]) -> Poll {
    let answer = |id: &str| PollAnswer {
        id: id.to_owned(),
        text: id.to_owned(),
        votes: 0,
    };
    Poll {
        question: "Lunch?".to_owned(),
        kind: PollKind::Disclosed,
        max_selections: 1,
        answers: vec![answer("a"), answer("b"), answer("c")],
        total_votes: 0,
        own_votes: own.iter().map(|id| (*id).to_owned()).collect(),
        ended: false,
        edited: false,
    }
}

/// The row of the poll `p`, with the user's `own` choice.
fn poll_row(own: &[&str]) -> TimelineItem {
    item_with_id("p", "@alice:x", None, TimelineContent::Poll(poll_of(own)))
}

/// The `VotePoll` commands of the outbox: their poll and answers.
fn votes_of(state: &mut State) -> Vec<(EventKey, Vec<String>)> {
    state
        .take_outbox()
        .into_iter()
        .filter_map(|command| match command {
            Command::Timeline(TimelineCmd::VotePoll { poll, answers, .. }) => Some((poll, answers)),
            _ => None,
        })
        .collect()
}

/// A state of the room with the poll row `items`, whose key is returned.
fn poll_state(items: &[TimelineItem]) -> (State, EventKey) {
    let mut state = State {
        room: Some(room()),
        ..State::default()
    };
    state.regroup(items);
    let key = event_of(&items[0]).key.clone();
    (state, key)
}

/// The row of the ended poll `p`, with the user's `own` choice.
fn ended_poll_row(own: &[&str]) -> TimelineItem {
    let mut poll = poll_of(own);
    poll.ended = true;
    item_with_id("p", "@alice:x", None, TimelineContent::Poll(poll))
}

fn vote(key: &EventKey, answers: &[&str]) -> Message {
    Message::Poll(poll::Message::Vote {
        poll: key.clone(),
        answers: answers.iter().map(|id| (*id).to_owned()).collect(),
    })
}

#[test]
fn vote_is_sent_and_shown_until_the_poll_shows_it() {
    let (mut state, key) = poll_state(&[poll_row(&[])]);
    let _ = state.update(vote(&key, &["b"]));
    assert_eq!(
        votes_of(&mut state),
        vec![(key.clone(), vec!["b".to_owned()])]
    );
    assert_eq!(
        state.votes.get(&key).map(|v| v.answers.clone()),
        Some(vec!["b".to_owned()])
    );

    // The poll shows the choice sent: the pending vote is over.
    state.regroup(&[poll_row(&["b"])]);
    assert!(state.votes.is_empty());
}

#[test]
fn pending_vote_is_kept_while_the_poll_shows_the_old_choice() {
    let (mut state, key) = poll_state(&[poll_row(&["a"])]);
    let _ = state.update(vote(&key, &["b"]));
    state.regroup(&[poll_row(&["a"])]);
    assert_eq!(state.votes.len(), 1);
}

#[test]
fn same_choice_in_another_order_ends_the_pending_vote() {
    let (mut state, key) = poll_state(&[poll_row(&[])]);
    let _ = state.update(vote(&key, &["b", "a"]));
    state.regroup(&[poll_row(&["a", "b"])]);
    assert!(state.votes.is_empty());
}

#[test]
fn ended_poll_drops_the_pending_vote() {
    let (mut state, key) = poll_state(&[poll_row(&[])]);
    let _ = state.update(vote(&key, &["b"]));
    state.regroup(&[ended_poll_row(&[])]);
    assert!(state.votes.is_empty());
}

#[test]
fn first_echo_does_not_drop_the_second_pending_vote() {
    let (mut state, key) = poll_state(&[poll_row(&[])]);
    let _ = state.update(vote(&key, &["b"]));
    let _ = state.update(vote(&key, &["c"]));
    state.regroup(&[poll_row(&["b"])]);
    assert_eq!(
        state.votes.get(&key).map(|v| v.answers.clone()),
        Some(vec!["c".to_owned()])
    );
}

#[test]
fn vote_error_drops_the_pending_vote() {
    let (mut state, key) = poll_state(&[poll_row(&[])]);
    let _ = state.update(vote(&key, &["c"]));
    let request = state
        .votes
        .get(&key)
        .map(|v| v.request)
        .expect("a pending vote");
    let _ = state.on_event(&Event::Error {
        area: Area::Timeline,
        request: Some(request),
        kind: ErrorKind::Network,
    });
    assert!(state.votes.is_empty());
}

#[test]
fn thread_tile_vote_sends_thread() {
    let (mut state, key) = poll_state(&[poll_row(&[])]);
    state.set_thread(Some(EventId::from("$root")));
    let _ = state.update(vote(&key, &["a"]));
    let commands = state.take_outbox();
    match &commands[..] {
        [Command::Timeline(TimelineCmd::VotePoll { thread, .. })] => {
            assert_eq!(*thread, Some(EventId::from("$root")));
        }
        other => panic!("unexpected commands {other:?}"),
    }
}

#[test]
fn failed_vote_restores_counts() {
    let answer = |id: &str, votes: u64| PollAnswer {
        id: id.to_owned(),
        text: id.to_owned(),
        votes,
    };
    let poll = Poll {
        question: "Lunch?".to_owned(),
        kind: PollKind::Disclosed,
        max_selections: 1,
        answers: vec![answer("a", 1), answer("b", 1), answer("c", 0)],
        total_votes: 2,
        own_votes: vec!["a".to_owned()],
        ended: false,
        edited: false,
    };
    let row = item_with_id("p", "@alice:x", None, TimelineContent::Poll(poll.clone()));
    let (mut state, key) = poll_state(&[row]);
    let _ = state.update(vote(&key, &["c"]));
    let moved = poll::shown_counts(&poll, state.votes.get(&key));
    assert_eq!(moved, (vec![0, 1, 1], 2));

    let request = state
        .votes
        .get(&key)
        .map(|v| v.request)
        .expect("a pending vote");
    let _ = state.on_event(&Event::Error {
        area: Area::Timeline,
        request: Some(request),
        kind: ErrorKind::Network,
    });
    assert!(state.votes.is_empty());
    let restored = poll::shown_counts(&poll, state.votes.get(&key));
    assert_eq!(restored, (vec![1, 1, 0], 2));
}

#[test]
fn local_echo_poll_takes_no_vote() {
    let (mut state, _) = poll_state(&[poll_row(&[])]);
    let local = EventKey::Local("txn-1".to_owned());
    let _ = state.update(vote(&local, &["a"]));
    assert!(votes_of(&mut state).is_empty());
    assert!(state.votes.is_empty());
}

#[test]
fn set_voice_shows_progress_only_for_its_key() {
    let playing = VoiceProgress {
        playing: true,
        position_ms: 15_000,
        duration_ms: None,
    };
    let mut state = State::default();
    let voice = EventKey::Remote(EventId::from("$voice"));
    let other = EventKey::Remote(EventId::from("$other"));
    state.set_voice(Some((voice.clone(), playing)));
    assert_eq!(state.voice_progress(&voice), Some(playing));
    assert_eq!(state.voice_progress(&other), None);
    state.set_voice(None);
    assert_eq!(state.voice_progress(&voice), None);
}

#[test]
fn vote_before_the_room_is_known_takes_no_vote() {
    let (mut state, key) = poll_state(&[poll_row(&[])]);
    state.room = None;
    let _ = state.update(vote(&key, &["a"]));
    assert!(votes_of(&mut state).is_empty());
    assert!(state.votes.is_empty());
}

#[test]
fn pending_redaction_veil_is_the_canvas_half_transparent() {
    let canvas = iced::Color {
        r: 0.1,
        g: 0.2,
        b: 0.3,
        a: 1.0,
    };
    let veil = pending_veil(canvas);
    assert_eq!((veil.r, veil.g, veil.b), (0.1, 0.2, 0.3));
    assert_eq!(veil.a, PENDING_REDACTION_VEIL);
    assert!(veil.a > 0.0 && veil.a < 1.0);
}

fn live_info(live: bool, started_ms: u64, timeout_ms: u64) -> LiveLocationInfo {
    LiveLocationInfo {
        live,
        description: None,
        started_ms,
        timeout_ms,
        latest_geo_uri: None,
        latest_ms: None,
    }
}

fn live_row(id: &str, info: LiveLocationInfo) -> TimelineItem {
    item_with_id(
        id,
        "@a:x",
        None,
        TimelineContent::Message(MessageContent {
            mentions_room: false,
            body: "Live location".into(),
            formatted_html: None,
            kind: MessageKind::LiveLocation(info),
        }),
    )
}

#[test]
fn live_at_needs_the_flag_and_the_time_before_the_end() {
    let info = live_info(true, 1_000, 60_000);
    assert!(live_at(&info, 1_000));
    assert!(live_at(&info, 60_999));
    assert!(!live_at(&info, 61_000), "the end itself is over");
    assert!(!live_at(&info, 90_000));
    assert!(!live_at(&live_info(false, 1_000, 60_000), 2_000));
}

#[test]
fn live_status_is_ended_once_the_timeout_passed_though_the_flag_is_live() {
    let info = live_info(true, 1_000, 60_000);
    assert_ne!(live_status(&info, false, 2_000), t!("w10-live-ended"));
    assert_eq!(live_status(&info, false, 61_000), t!("w10-live-ended"));
}

#[test]
fn sync_tracks_the_ends_of_the_live_locations_that_run() {
    let now = now_ms();
    let mut state = State::default();
    let rows = vec![
        live_row("running", live_info(true, now, 60_000)),
        live_row(
            "expired",
            live_info(true, now.saturating_sub(120_000), 60_000),
        ),
        live_row("stopped", live_info(false, now, 60_000)),
        text_row("text", "hello"),
    ];
    let _ = state.sync(&rows, &room());
    assert_eq!(state.live_ends, vec![now + 60_000]);
}

#[test]
fn live_tick_runs_only_while_a_live_location_runs_and_trims_the_ended() {
    let mut state = State {
        live_ends: vec![now_ms() + 3_600_000, now_ms().saturating_sub(1)],
        ..State::default()
    };
    let _ = state.update(Message::LiveTick);
    assert_eq!(state.live_ends.len(), 1, "the ended one is dropped");
    let _ = state.update(Message::LiveTick);
    state.live_ends.clear();
    let _ = state.sync(&[text_row("text", "hello")], &room());
    assert!(state.live_ends.is_empty());
}

/// A mixed timeline: membership runs (one grows past the split), messages of two senders, a
/// message with a link and a hidden-by-prefs row.
fn mixed_rows() -> Vec<TimelineItem> {
    let from = |sender: &str, id: &str, body: &str| {
        item_with_id(
            id,
            sender,
            None,
            TimelineContent::Message(MessageContent {
                mentions_room: false,
                body: body.to_owned(),
                formatted_html: None,
                kind: MessageKind::Text,
            }),
        )
    };
    vec![
        joined("@a:x"),
        from("@alice:x", "m1", "one"),
        from("@alice:x", "m2", "two https://example.org/a"),
        from("@bob:x", "m3", "three"),
        joined("@b:x"),
        renamed("@b:x"),
        joined("@c:x"),
        from("@bob:x", "m4", "four"),
        from("@bob:x", "m5", "five"),
        joined("@d:x"),
        joined("@e:x"),
    ]
}

#[test]
fn sync_appended_gives_the_same_tiles_as_a_full_sync_at_every_split() {
    let rows = mixed_rows();
    let mut full = State::default();
    let _ = full.sync(&rows, &room());
    for split in 1..rows.len() {
        let mut state = State::default();
        let _ = state.sync(&rows[..split], &room());
        // The run that is open at the split may be expanded: it stays so when it grows.
        let _ = state.sync_appended(&rows, &room(), split);
        let ids = |state: &State| {
            state
                .groups
                .runs()
                .iter()
                .map(|run| run.ids.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&state), ids(&full), "groups, split at {split}");
        assert_eq!(
            state.continuations, full.continuations,
            "runs, split at {split}"
        );
        assert_eq!(state.hidden, full.hidden, "hidden, split at {split}");
        assert_eq!(state.synced, full.synced, "synced, split at {split}");
        for row in &rows {
            assert_eq!(
                state.groups.group_of(&row.id).map(|run| run.first.clone()),
                full.groups.group_of(&row.id).map(|run| run.first.clone()),
                "membership of {:?}, split at {split}",
                row.id
            );
        }
    }
}

#[test]
fn sync_appended_keeps_an_expanded_run_expanded_when_it_grows() {
    let rows = vec![joined("@a:x"), joined("@b:x"), joined("@c:x")];
    let mut state = State::default();
    let _ = state.sync(&rows[..2], &room());
    state.expanded.insert(rows[0].id.clone());
    let _ = state.sync_appended(&rows, &room(), 2);
    assert!(state.expanded.contains(&rows[2].id));
    assert!(!state.is_hidden(&rows[2]));
}

#[test]
fn sync_appended_syncs_in_full_when_the_tiles_saw_other_rows() {
    let rows = mixed_rows();
    let mut state = State::default();
    let _ = state.sync(&rows[..3], &room());
    // The caller says 5 rows were there: the tiles saw 3, so everything is read again.
    let _ = state.sync_appended(&rows, &room(), 5);
    let mut full = State::default();
    let _ = full.sync(&rows, &room());
    assert_eq!(state.continuations, full.continuations);
    assert_eq!(state.groups.runs().len(), full.groups.runs().len());
}

#[test]
fn a_hangup_appended_closes_the_invite_call_line() {
    let call = |sender: &str, notice, id: &str, life| {
        item(
            sender,
            None,
            TimelineContent::Call {
                notice,
                call_id: Some(id.to_owned()),
                lifetime_ms: life,
            },
        )
    };
    // The invite's lifetime is long elapsed (timestamp 0): alone, it reads as missed.
    let invite = call("@a:x", CallNotice::Started, "c1", Some(30_000));
    let hangup = call("@a:x", CallNotice::Ended, "c1", None);
    let rows = vec![invite.clone(), hangup];
    let mut state = State::default();
    let _ = state.sync(&rows[..1], &room());
    assert_eq!(
        state
            .calls
            .line(&invite, event_of(&invite), CallNotice::Started, 2),
        "Missed call"
    );

    let _ = state.sync_appended(&rows, &room(), 1);

    assert_eq!(
        state
            .calls
            .line(&invite, event_of(&invite), CallNotice::Started, 2),
        "@a:x started a call"
    );
}

/// An own local echo `id` in `send_state`.
fn echo(id: &str, send_state: SendState) -> TimelineItem {
    let mut row = item_with_id("e", "@me:x", None, TimelineContent::Redacted);
    row.id = TimelineItemId(id.to_owned());
    if let TimelineItemKind::Event(event) = &mut row.kind {
        event.key = EventKey::Local(id.to_owned());
        event.is_own = true;
        event.send_state = Some(send_state);
    }
    row
}

#[test]
fn echoes_after_a_failed_one_are_waiting_for_it() {
    let failed = SendState::Failed {
        recoverable: false,
        reason: "401".to_owned(),
    };
    let items = vec![
        echo("sent", SendState::Sent),
        echo("a", failed),
        echo("b", SendState::Sending),
        echo("c", SendState::Sending),
    ];
    let mut state = State::default();
    state.regroup(&items);
    assert!(!state.waiting.contains(&EventKey::Local("a".to_owned())));
    assert!(state.waiting.contains(&EventKey::Local("b".to_owned())));
    assert!(state.waiting.contains(&EventKey::Local("c".to_owned())));

    // Retry or Cancel of the failed one: nothing waits any more.
    let items = vec![
        echo("sent", SendState::Sent),
        echo("b", SendState::Sending),
        echo("c", SendState::Sending),
    ];
    state.regroup(&items);
    assert!(state.waiting.is_empty());
}

#[test]
fn echoes_before_a_failed_one_are_not_waiting() {
    let failed = SendState::Failed {
        recoverable: true,
        reason: String::new(),
    };
    let items = vec![echo("a", SendState::Sending), echo("b", failed)];
    let mut state = State::default();
    state.regroup(&items);
    assert!(state.waiting.is_empty());
}
