use super::*;

#[test]
fn alias_preview_joined_opens_room() {
    let mut app = shell_with_room(Host::default(), "!design:lattice.test");
    let _ = app.open_permalink("https://matrix.to/#/#design:lattice.test");
    let request = pending_alias_request(&app);
    let _ = app.update(core_event(Event::Rooms(RoomsEvt::RoomPreview {
        request,
        preview: room_preview("!design:lattice.test", Some(Membership::Joined)),
    })));
    let _ = app.flush();
    assert_eq!(
        app.room.current().map(RoomId::as_str),
        Some("!design:lattice.test")
    );
    assert_eq!(app.pending_alias, None);
}

#[test]
fn alias_link_to_unjoined_room_opens_preview() {
    let mut app = shell_with_room(Host::default(), "!other:lattice.test");
    let _ = app.open_permalink("https://matrix.to/#/#design:lattice.test?via=lattice.test");
    let request = pending_alias_request(&app);
    let _ = app.update(core_event(Event::Rooms(RoomsEvt::RoomPreview {
        request,
        preview: room_preview("!design:lattice.test", None),
    })));
    let _ = app.flush();
    assert_eq!(app.overlay, Some(Overlay::RoomPreview));
    assert!(app.dialogs.room_preview.is_open());
    assert_eq!(app.pending_alias, None);
    assert_eq!(app.room.current(), None, "no room opens before the join");
}

#[test]
fn preview_joined_opens_the_room() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    app.screen = Screen::Shell;
    let _ = sent(&mut endpoint);
    let _ = app.open_permalink("https://matrix.to/#/#design:lattice.test?via=lattice.test");
    let request = pending_alias_request(&app);
    let _ = app.update(core_event(Event::Rooms(RoomsEvt::RoomPreview {
        request,
        preview: room_preview("!design:lattice.test", None),
    })));
    let _ = app.flush();
    let _ = sent(&mut endpoint);

    let _ = app.update(Message::Dialogs(screens::dialogs::Message::RoomPreview(
        screens::dialogs::room_preview::Message::Join,
    )));
    let _ = app.flush();
    let asked = sent(&mut endpoint);
    let [Command::Rooms(RoomsCmd::JoinRoom { request, via, .. })] = asked.as_slice() else {
        panic!("one join is asked, got {asked:?}");
    };
    assert_eq!(via, &vec!["lattice.test".to_owned()]);

    let _ = app.update(core_event(Event::Rooms(RoomsEvt::Joined {
        request: *request,
        room: RoomId::from("!design:lattice.test"),
    })));
    let _ = app.flush();
    assert_eq!(
        app.overlay, None,
        "the preview closes once the room is joined"
    );
    assert!(!app.dialogs.room_preview.is_open());
    assert_eq!(
        app.pending_open,
        Some(RoomId::from("!design:lattice.test")),
        "the room is waiting for the room list"
    );

    let _ = app.update(room_list_diff(ListDiff::PushBack(room_summary(
        "!design:lattice.test",
        Membership::Joined,
    ))));
    let _ = app.flush();
    assert_eq!(app.pending_open, None);
    assert_eq!(
        app.room.current().map(RoomId::as_str),
        Some("!design:lattice.test"),
        "the joined room opens once the list has it"
    );
}

#[test]
fn logout_while_joining_ignores_the_late_join() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let restore = restore_request(&mut endpoint);
    let _ = app.update(core_event(Event::Session(SessionEvt::Restored {
        request: restore,
        account: account(),
    })));
    let _ = app.flush();
    let _ = sent(&mut endpoint);
    let _ = app.open_permalink("https://matrix.to/#/#design:lattice.test?via=lattice.test");
    let request = pending_alias_request(&app);
    let _ = app.update(core_event(Event::Rooms(RoomsEvt::RoomPreview {
        request,
        preview: room_preview("!design:lattice.test", None),
    })));
    let _ = app.flush();
    let _ = app.update(Message::Dialogs(screens::dialogs::Message::RoomPreview(
        screens::dialogs::room_preview::Message::Join,
    )));
    let _ = app.flush();
    let asked: Vec<RequestId> = sent(&mut endpoint)
        .iter()
        .filter_map(|command| match command {
            Command::Rooms(RoomsCmd::JoinRoom { request, .. }) => Some(*request),
            _ => None,
        })
        .collect();
    let [join] = asked.as_slice() else {
        panic!("one join is asked, got {asked:?}");
    };

    let _ = app.update(core_event(Event::Session(SessionEvt::SoftLogout {
        request: None,
        account: account(),
        oidc: false,
    })));
    assert_eq!(app.screen, Screen::Auth);
    assert_eq!(app.overlay, None);
    assert!(!app.dialogs.room_preview.is_open());

    let _ = app.update(core_event(Event::Rooms(RoomsEvt::Joined {
        request: *join,
        room: RoomId::from("!design:lattice.test"),
    })));
    let _ = app.flush();
    assert_eq!(app.room.current(), None, "the late join opens nothing");
    assert_eq!(app.pending_open, None);
    assert_eq!(app.overlay, None);
}

#[test]
fn alias_answer_with_another_overlay_open_shows_a_toast() {
    let mut app = shell_with_room(Host::default(), "!other:lattice.test");
    let _ = app.open_permalink("https://matrix.to/#/#design:lattice.test?via=lattice.test");
    let request = pending_alias_request(&app);
    app.overlay = Some(Overlay::UserSettings);
    let toasts = app.next_toast_id;
    let _ = app.update(core_event(Event::Rooms(RoomsEvt::RoomPreview {
        request,
        preview: room_preview("!design:lattice.test", None),
    })));
    let _ = app.flush();
    assert_eq!(
        app.next_toast_id,
        toasts + 1,
        "the link says why the room does not open"
    );
    assert_eq!(
        app.overlay,
        Some(Overlay::UserSettings),
        "the open dialog stays"
    );
    assert!(!app.dialogs.room_preview.is_open());
    assert_eq!(app.pending_alias, None);
}

#[test]
fn alias_preview_error_shows_toast() {
    let mut app = shell_with_room(Host::default(), "!design:lattice.test");
    let _ = app.open_permalink("https://matrix.to/#/#design:lattice.test");
    let request = pending_alias_request(&app);
    let toasts = app.next_toast_id;
    let _ = app.update(core_event(Event::Error {
        area: core_api::Area::Rooms,
        request: Some(request),
        kind: core_api::ErrorKind::NotFound,
    }));
    assert_eq!(
        app.next_toast_id,
        toasts + 1,
        "the failed lookup is reported"
    );
    assert_eq!(app.pending_alias, None);
}

#[test]
fn alias_preview_for_other_request_is_ignored() {
    let mut app = shell_with_room(Host::default(), "!design:lattice.test");
    let _ = app.open_permalink("https://matrix.to/#/#design:lattice.test");
    let waiting = pending_alias_request(&app);
    let toasts = app.next_toast_id;
    let _ = app.update(core_event(Event::Rooms(RoomsEvt::RoomPreview {
        request: RequestId::next(),
        preview: room_preview("!design:lattice.test", Some(Membership::Joined)),
    })));
    let _ = app.flush();
    assert_eq!(
        app.pending_alias.as_ref().map(|(r, _, _)| *r),
        Some(waiting)
    );
    assert_eq!(
        app.next_toast_id, toasts,
        "another request's answer is not shown"
    );
    assert_eq!(app.room.current(), None, "no room opens");
}

#[test]
fn open_room_event_shows_a_hidden_window() {
    let mut host = Host::default();
    host.window.start_hidden = true;
    let mut app = shell_with_room(host, "!design:lattice.test");
    assert!(!app.window_visible);
    let _ = app.update(Message::Host(HostEvent::OpenRoom {
        account: None,
        room: "!design:lattice.test".to_owned(),
        event: None,
    }));
    assert!(app.window_visible);
}

#[test]
fn search_hit_in_an_unlisted_room_leaves_no_jump_for_a_later_open() {
    let mut app = shell_with_room(Host::default(), "!design:lattice.test");
    let _ = app.search_intent(screens::search::Intent::OpenEvent {
        room: RoomId::from("!late:lattice.test"),
        event: EventId::from("$event:lattice.test"),
    });
    let _ = app.room_list.on_diff(ListDiff::Reset(vec![
        room_summary("!design:lattice.test", Membership::Joined),
        room_summary("!late:lattice.test", Membership::Joined),
    ]));
    let _ = app.update(Message::RoomList(screens::room_list::Message::Open(
        RoomId::from("!late:lattice.test"),
    )));
    assert_eq!(
        app.room.current().map(RoomId::as_str),
        Some("!late:lattice.test")
    );
    let focuses = app
        .room
        .take_outbox()
        .into_iter()
        .filter(|command| matches!(command, Command::Timeline(TimelineCmd::Focus { .. })))
        .count();
    assert_eq!(focuses, 0);
}

#[test]
fn open_room_event_for_a_room_not_in_the_list_opens_nothing() {
    let mut app = shell_with_room(Host::default(), "!design:lattice.test");
    let _ = app.update(Message::Host(HostEvent::OpenRoom {
        account: None,
        room: "!unknown:lattice.test".to_owned(),
        event: None,
    }));
    assert!(app.room.current().is_none());
}

#[test]
fn deep_link_opens_a_listed_room_without_showing_the_window() {
    let mut host = Host::default();
    host.window.start_hidden = true;
    let mut app = shell_with_room(host, "!design:lattice.test");
    let links = vec![
        "https://matrix.to/#/!design:lattice.test/$event:lattice.test?via=lattice.test".to_owned(),
        "https://matrix.to/#/#general:lattice.test".to_owned(),
    ];
    let _ = app.update(Message::Host(HostEvent::DeepLinks(links)));
    assert_eq!(
        app.room.current().map(RoomId::as_str),
        Some("!design:lattice.test")
    );
    assert!(!app.window_visible);
}

/// The request of the only summary asked for in `commands`.
fn summary_request(commands: Vec<Command>) -> RequestId {
    let asked: Vec<RequestId> = commands
        .into_iter()
        .filter_map(|command| match command {
            Command::Rooms(RoomsCmd::GetRoomSummary { request, .. }) => Some(request),
            _ => None,
        })
        .collect();
    let [request] = asked.as_slice() else {
        panic!("one summary is asked, got {asked:?}");
    };
    *request
}

/// The core answers `request`: it does not have `room`.
fn no_summary(app: &mut App, request: RequestId, room: &RoomId) {
    let _ = app.update(core_event(Event::Rooms(RoomsEvt::RoomSummary {
        request,
        room: room.clone(),
        summary: None,
    })));
    let _ = app.flush();
}

fn follow_link(app: &mut App, link: &str) {
    let _ = app.update(Message::Host(HostEvent::DeepLinks(vec![link.to_owned()])));
    let _ = app.flush();
}

#[test]
fn deep_link_to_an_unknown_room_says_so_and_waits_no_more() {
    let (mut app, mut endpoint) = shell_with_core();
    let _ = sent(&mut endpoint);
    let room = RoomId::from("!nope:lattice.test");
    let toasts = app.next_toast_id;
    follow_link(&mut app, "https://matrix.to/#/!nope:lattice.test");
    // The room may be a new one: the first answer decides nothing.
    let request = summary_request(sent(&mut endpoint));
    no_summary(&mut app, request, &room);
    assert_eq!(app.pending_open, Some(room.clone()));
    assert_eq!(app.next_toast_id, toasts);

    let _ = app.update(Message::LinkRoomLook(room.clone()));
    let request = summary_request(sent(&mut endpoint));
    no_summary(&mut app, request, &room);
    assert_eq!(app.pending_open, None);
    assert_eq!(app.pending_link_room, None);
    assert_eq!(app.next_toast_id, toasts + 1);
    // Told once.
    let _ = app.update(Message::LinkRoomLook(room));
    assert!(sent(&mut endpoint).is_empty());
    assert_eq!(app.next_toast_id, toasts + 1);
}

#[test]
fn deep_link_waits_for_the_first_sync() {
    let (mut app, mut endpoint) = shell_with_core();
    let room = RoomId::from("!late:lattice.test");
    let toasts = app.next_toast_id;
    let status = |status| core_event(Event::Rooms(RoomsEvt::SyncState(status)));
    let _ = app.update(status(core_api::rooms::SyncStatus::Connecting));
    follow_link(&mut app, "https://matrix.to/#/!late:lattice.test");
    let request = summary_request(sent(&mut endpoint));
    no_summary(&mut app, request, &room);
    let _ = app.update(Message::LinkRoomLook(room.clone()));
    assert!(sent(&mut endpoint).is_empty(), "nothing is decided yet");
    assert_eq!(app.pending_open, Some(room.clone()));

    // The sync brings the room: it opens, and the late look changes nothing.
    let _ = app.update(status(core_api::rooms::SyncStatus::Running));
    let _ = app.update(room_list_diff(ListDiff::PushBack(room_summary(
        room.as_str(),
        Membership::Joined,
    ))));
    let _ = app.flush();
    assert_eq!(app.room.current(), Some(&room));
    let _ = app.update(Message::LinkRoomLook(room.clone()));
    assert_eq!(app.room.current(), Some(&room));
    assert_eq!(app.next_toast_id, toasts);
}

#[test]
fn an_open_that_is_not_a_link_waits_for_its_room() {
    let (mut app, mut endpoint) = shell_with_core();
    let _ = sent(&mut endpoint);
    let room = RoomId::from("!upgraded:lattice.test");
    follow_link(&mut app, "https://matrix.to/#/!upgraded:lattice.test");
    // The room is then opened another way (it was just joined, for one).
    let _ = app.open_room(&room);
    let toasts = app.next_toast_id;
    let _ = sent(&mut endpoint);
    let _ = app.update(Message::LinkRoomLook(room.clone()));
    assert!(sent(&mut endpoint).is_empty());
    assert_eq!(app.pending_open, Some(room));
    assert_eq!(app.next_toast_id, toasts);
}

#[test]
fn deep_links_to_an_alias_and_a_user_say_they_cannot_open() {
    let mut app = shell_with_room(Host::default(), "!design:lattice.test");
    let toasts = app.next_toast_id;
    follow_link(&mut app, "https://matrix.to/#/#general:lattice.test");
    follow_link(&mut app, "matrix:u/alice:lattice.test");
    assert_eq!(app.next_toast_id, toasts + 2);
    assert_eq!(app.room.current(), None);
}

#[test]
fn unsupported_links_hide_the_address_in_streamer_mode() {
    use crate::app::navigation::{unsupported_alias, unsupported_user};
    use crate::screens::extras::streamer::MASK;

    let (alias, user) = ("#general:lattice.test", "@alice:lattice.test");
    avatar::set_streamer_mode(false);
    assert!(unsupported_alias(alias).contains(alias));
    assert!(unsupported_user(user).contains(user));
    avatar::set_streamer_mode(true);
    for text in [unsupported_alias(alias), unsupported_user(user)] {
        assert!(text.contains(MASK), "{text}");
        assert!(!text.contains("lattice.test"), "{text}");
    }
    avatar::set_streamer_mode(false);
}

#[test]
fn matrix_to_permalinks_give_rooms_aliases_and_users() {
    let room = Some(DeepLink::Room("!abc:example.org".to_owned()));
    assert_eq!(
        parse_deep_link("https://matrix.to/#/!abc:example.org"),
        room
    );
    assert_eq!(
        parse_deep_link("https://matrix.to/#/!abc:example.org/$ev:example.org"),
        room
    );
    assert_eq!(
        parse_deep_link("https://matrix.to/#/%21abc%3Aexample.org"),
        room
    );
    assert_eq!(
        parse_deep_link("https://matrix.to/#/#general:example.org"),
        Some(DeepLink::Alias(
            "#general:example.org".to_owned(),
            Vec::new()
        ))
    );
    assert_eq!(
        parse_deep_link("https://matrix.to/#/@alice:example.org"),
        Some(DeepLink::User("@alice:example.org".to_owned()))
    );
}

#[test]
fn matrix_uris_add_the_omitted_sigil() {
    let room = Some(DeepLink::Room("!abc:example.org".to_owned()));
    assert_eq!(parse_deep_link("matrix:roomid/abc:example.org"), room);
    assert_eq!(
        parse_deep_link("matrix:r/general:example.org"),
        Some(DeepLink::Alias(
            "#general:example.org".to_owned(),
            Vec::new()
        ))
    );
    assert_eq!(
        parse_deep_link("matrix:u/alice:example.org"),
        Some(DeepLink::User("@alice:example.org".to_owned()))
    );
}

#[test]
fn permalink_via_is_parsed() {
    let servers = |names: &[&str]| names.iter().map(|name| name.to_string()).collect();
    assert_eq!(
        parse_deep_link(
            "https://matrix.to/#/!abc:example.org/$ev:example.org?via=example.org&via=b.org"
        ),
        Some(DeepLink::Room("!abc:example.org".to_owned()))
    );
    assert_eq!(
        parse_deep_link("https://matrix.to/#/#general:example.org?via=a.org%3A8448&foo=bar&via="),
        Some(DeepLink::Alias(
            "#general:example.org".to_owned(),
            servers(&["a.org:8448"])
        ))
    );
    assert_eq!(
        parse_deep_link("matrix:r/general:example.org?via=example.org&via=b.org"),
        Some(DeepLink::Alias(
            "#general:example.org".to_owned(),
            servers(&["example.org", "b.org"])
        ))
    );
    assert_eq!(
        parse_deep_link("matrix:roomid/abc:example.org/e/xyz?via=example.org"),
        Some(DeepLink::Room("!abc:example.org".to_owned()))
    );
}

#[test]
fn room_version_12_room_ids_without_a_server_are_accepted() {
    let opaque = "!S9HXabc123";
    let room = Some(DeepLink::Room(opaque.to_owned()));
    assert_eq!(parse_deep_link("https://matrix.to/#/!S9HXabc123"), room);
    assert_eq!(parse_deep_link("https://matrix.to/#/%21S9HXabc123"), room);
    assert_eq!(
        parse_deep_link("https://matrix.to/#/!S9HXabc123/$event:example.org"),
        room
    );
    assert_eq!(
        parse_deep_link("https://matrix.to/#/!S9HXabc123?via=example.org&via=other.org"),
        room
    );
    assert_eq!(
        parse_deep_link(
            "https://matrix.to/#/!S9HXabc123/$event:example.org?via=example.org&via=other.org"
        ),
        room
    );
    assert_eq!(parse_deep_link("matrix:roomid/S9HXabc123"), room);
    assert_eq!(
        parse_deep_link("matrix:roomid/S9HXabc123?via=example.org"),
        room
    );
    assert_eq!(
        parse_deep_link("matrix:roomid/S9HXabc123/e/$ev:example.org?via=example.org"),
        room
    );
}

#[test]
fn an_alias_may_hold_a_slash() {
    assert_eq!(
        parse_deep_link("https://matrix.to/#/%23team%2Fdev:example.org"),
        Some(DeepLink::Alias(
            "#team/dev:example.org".to_owned(),
            Vec::new()
        ))
    );
}

#[test]
fn surrounding_space_is_ignored() {
    assert_eq!(
        parse_deep_link("  matrix:roomid/abc:example.org \n"),
        Some(DeepLink::Room("!abc:example.org".to_owned()))
    );
}

#[test]
fn other_links_are_refused() {
    for link in [
        "",
        "not a link",
        "https://example.org/#/!abc:example.org",
        "https://matrix.to/#/",
        "https://matrix.to/#/!",
        "https://matrix.to/#/!:example.org",
        "https://matrix.to/#/!abc:",
        "https://matrix.to/#/%2",
        "https://matrix.to/#/%zz",
        "https://matrix.to/#/!ab%20c:example.org",
        "https://matrix.to/#/!abc%2Fdef",
        "matrix:roomid/!abc:example.org",
        "matrix:roomid/",
        "matrix:roomid",
        "matrix:roomid/abc:",
        "matrix:roomid/abc%2Fdef",
        "matrix:x/abc:example.org",
    ] {
        assert_eq!(parse_deep_link(link), None, "{link:?}");
    }
}

#[test]
fn deep_link_opens_a_room_without_a_server_part() {
    let mut app = shell_with_room(Host::default(), "!S9HXabc123");
    let _ = app.update(Message::Host(HostEvent::DeepLinks(vec![
        "https://matrix.to/#/!S9HXabc123/$event:example.org?via=lattice.test".to_owned(),
        "matrix:roomid/S9HXabc123".to_owned(),
    ])));
    assert_eq!(app.room.current().map(RoomId::as_str), Some("!S9HXabc123"));
}

#[test]
fn open_room_event_opens_the_room() {
    let mut app = shell_with_room(Host::default(), "!design:lattice.test");
    let _ = app.update(Message::Host(HostEvent::OpenRoom {
        account: None,
        room: "!design:lattice.test".to_owned(),
        event: None,
    }));
    assert_eq!(
        app.room.current().map(RoomId::as_str),
        Some("!design:lattice.test")
    );
}

#[test]
fn app_room_permalink_opens_room() {
    let mut app = shell_with_room(Host::default(), "!design:lattice.test");
    let _ = app.room_intent(screens::room::Intent::OpenPermalink(
        "https://matrix.to/#/!design:lattice.test".to_owned(),
    ));
    let _ = app.flush();
    assert_eq!(
        app.room.current().map(RoomId::as_str),
        Some("!design:lattice.test")
    );
}

#[test]
fn app_user_permalink_opens_member_page() {
    let mut app = shell_with_room(Host::default(), "!design:lattice.test");
    assert!(!app.shell.right_panel_open());
    let _ = app.room_intent(screens::room::Intent::OpenPermalink(
        "https://matrix.to/#/@alice:lattice.test".to_owned(),
    ));
    assert!(app.shell.right_panel_open());
}

/// The preview of `room` the core gives for an alias, with `membership` (`None`: not in it).
pub(super) fn room_preview(room: &str, membership: Option<Membership>) -> RoomPreviewInfo {
    RoomPreviewInfo {
        room: RoomId::from(room),
        name: Some("Design review".to_owned()),
        topic: None,
        alias: Some("#design:lattice.test".to_owned()),
        avatar: None,
        member_count: Some(3),
        membership,
        can_join: true,
        can_knock: false,
    }
}

/// The request of the alias preview the app is waiting for.
pub(super) fn pending_alias_request(app: &App) -> RequestId {
    match app.pending_alias.as_ref() {
        Some((request, _, _)) => *request,
        None => panic!("no alias preview is waiting"),
    }
}

#[test]
fn alias_permalink_asks_preview() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let _ = sent(&mut endpoint);
    let _ = app.open_permalink("https://matrix.to/#/#design:lattice.test");
    let asked = sent(&mut endpoint);
    let [
        Command::Rooms(RoomsCmd::GetRoomPreview {
            request,
            target,
            via,
        }),
    ] = asked.as_slice()
    else {
        panic!("one preview is asked, got {asked:?}");
    };
    assert_eq!(target, "#design:lattice.test");
    assert!(via.is_empty());
    assert_eq!(
        app.pending_alias,
        Some((*request, "#design:lattice.test".to_owned(), Vec::new()))
    );
}

#[test]
fn alias_permalink_asks_preview_through_its_via() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let _ = sent(&mut endpoint);
    let _ = app.open_permalink("https://matrix.to/#/#design:lattice.test?via=lattice.test");
    let asked = sent(&mut endpoint);
    let [Command::Rooms(RoomsCmd::GetRoomPreview { target, via, .. })] = asked.as_slice() else {
        panic!("one preview is asked, got {asked:?}");
    };
    assert_eq!(target, "#design:lattice.test");
    assert_eq!(via, &vec!["lattice.test".to_owned()]);
    assert_eq!(
        app.pending_alias.as_ref().map(|(_, _, via)| via.clone()),
        Some(vec!["lattice.test".to_owned()])
    );
}

/// The request of the alias lookup the core was asked for, among `commands`.
pub(super) fn alias_lookup_request(commands: &[Command]) -> RequestId {
    commands
        .iter()
        .find_map(|command| match command {
            Command::Rooms(RoomsCmd::GetAliases { request, .. }) => Some(*request),
            _ => None,
        })
        .expect("an alias lookup is asked")
}

/// The answer of the core to an alias lookup: `canonical` is the room's alias.
pub(super) fn aliases_answer(request: RequestId, canonical: Option<&str>) -> Event {
    Event::Rooms(RoomsEvt::Aliases {
        request,
        aliases: core_api::rooms::RoomAliases {
            room: RoomId::from("!design:lattice.test"),
            canonical: canonical.map(str::to_owned),
            published: Vec::new(),
            local: Vec::new(),
        },
    })
}

/// A shell with a core and the design room in the room list.
pub(super) fn shell_with_core() -> (App, core_api::CoreEndpoint) {
    let (handle, endpoint) = CoreHandle::channel();
    let mut app = App::with_host(Some(handle), Host::default());
    app.screen = Screen::Shell;
    let _ = app.room_list.on_diff(ListDiff::Reset(vec![room_summary(
        "!design:lattice.test",
        Membership::Joined,
    )]));
    (app, endpoint)
}

#[test]
fn share_room_opens_the_dialog_and_asks_the_alias() {
    let (mut app, mut endpoint) = shell_with_core();
    let _ = app.right_panel_intent(screens::right_panel::Intent::ShareRoom(RoomId::from(
        "!design:lattice.test",
    )));
    let _ = app.flush();
    assert_eq!(app.overlay, Some(Overlay::ShareRoom));
    assert!(app.dialogs.share_room.is_open());
    let _ = alias_lookup_request(&sent(&mut endpoint));
}

#[test]
fn share_room_copy_writes_the_alias_link_and_says_copied() {
    let (mut app, mut endpoint) = shell_with_core();
    let _ = app.right_panel_intent(screens::right_panel::Intent::ShareRoom(RoomId::from(
        "!design:lattice.test",
    )));
    let _ = app.flush();
    let request = alias_lookup_request(&sent(&mut endpoint));
    let _ = app.update(core_event(aliases_answer(
        request,
        Some("#design:lattice.test"),
    )));
    assert_eq!(
        app.dialogs.share_room.link(),
        Some("https://matrix.to/#/#design:lattice.test")
    );

    let _ = app.update(Message::Dialogs(screens::dialogs::Message::ShareRoom(
        screens::dialogs::share_room::Message::Copy,
    )));
    assert!(app.dialogs.share_room.copied());
    assert_eq!(
        app.overlay,
        Some(Overlay::ShareRoom),
        "the dialog stays open"
    );
}

#[test]
fn share_room_close_closes_the_overlay() {
    let (mut app, _endpoint) = shell_with_core();
    let _ = app.right_panel_intent(screens::right_panel::Intent::ShareRoom(RoomId::from(
        "!design:lattice.test",
    )));
    let _ = app.update(Message::Dialogs(screens::dialogs::Message::ShareRoom(
        screens::dialogs::share_room::Message::Close,
    )));
    let _ = app.flush();
    assert_eq!(app.overlay, None);
    assert!(!app.dialogs.share_room.is_open());
}

#[test]
fn report_room_from_the_right_panel_opens_the_room_dialog() {
    let (mut app, _endpoint) = shell_with_core();
    let _ = app.right_panel_intent(screens::right_panel::Intent::ReportRoom(RoomId::from(
        "!design:lattice.test",
    )));
    assert_eq!(app.overlay, Some(Overlay::MessageDialog));
    assert!(app.message_dialogs.is_open());
    assert_eq!(app.message_dialogs.title(), t!("w11-report-room-title"));
}

#[test]
fn report_room_from_the_room_list_opens_the_room_dialog() {
    let (mut app, _endpoint) = shell_with_core();
    let _ = app.room_list_intent(screens::room_list::Intent::ReportRoom(RoomId::from(
        "!design:lattice.test",
    )));
    assert_eq!(app.overlay, Some(Overlay::MessageDialog));
    assert_eq!(app.message_dialogs.title(), t!("w11-report-room-title"));
}

#[test]
fn report_user_from_the_member_panel_opens_the_user_dialog() {
    let (mut app, _endpoint) = shell_with_core();
    let _ = app.right_panel_intent(screens::right_panel::Intent::ReportUser(UserId::from(
        "@alina:lattice.test",
    )));
    assert_eq!(app.overlay, Some(Overlay::MessageDialog));
    assert_eq!(app.message_dialogs.title(), t!("w11-report-user-title"));
}

#[test]
fn report_intent_is_ignored_while_another_overlay_is_open() {
    let (mut app, _endpoint) = shell_with_core();
    let _ = app.right_panel_intent(screens::right_panel::Intent::ShareRoom(RoomId::from(
        "!design:lattice.test",
    )));
    let _ = app.right_panel_intent(screens::right_panel::Intent::ReportUser(UserId::from(
        "@alina:lattice.test",
    )));
    assert_eq!(app.overlay, Some(Overlay::ShareRoom));
    assert!(!app.message_dialogs.is_open());
}
