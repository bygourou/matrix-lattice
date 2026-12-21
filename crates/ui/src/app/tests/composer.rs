use super::*;

#[test]
fn an_own_avatar_is_asked_once_and_again_when_it_changes() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::with_host(Some(handle), Host::default());
    let profile = |name: &str| {
        Event::Session(SessionEvt::OwnProfile {
            request: RequestId::next(),
            display_name: Some("Alice".to_owned()),
            avatar: Some(MxcUri::from(format!("mxc://lattice.test/{name}").as_str())),
        })
    };
    let fetches = |endpoint: &mut lattice_core::api::CoreEndpoint| {
        sent(endpoint)
            .iter()
            .filter(|command| matches!(command, Command::Media(MediaCmd::Fetch { .. })))
            .count()
    };

    let _ = app.update(core_event(profile("me-1")));
    assert_eq!(fetches(&mut endpoint), 1);
    assert_eq!(
        app.own_avatar().map(MxcUri::as_str),
        Some("mxc://lattice.test/me-1")
    );

    let _ = app.update(core_event(profile("me-1")));
    assert_eq!(fetches(&mut endpoint), 0);

    let _ = app.update(core_event(profile("me-2")));
    assert_eq!(fetches(&mut endpoint), 1);
}

/// A GIF of Giphy with the ID `id`, as a search gives it.
pub(super) fn gif_of(id: &str) -> Gif {
    let image = |name: &str| GifImage {
        url: format!("https://media.giphy.com/{id}/{name}.gif"),
        width: 200,
        height: 100,
        mime: "image/gif".to_owned(),
        size_bytes: None,
    };
    Gif {
        provider: GifProvider::Giphy,
        id: id.to_owned(),
        title: String::new(),
        preview: image("preview"),
        full: image("full"),
    }
}

/// The app in the shell, in `room` open in the timeline, with the GIF picker on, a favourite
/// GIF, and the picker opened for the room's composer, or for `thread` in it.
pub(super) fn app_with_gif_picker(
    room: &str,
    thread: Option<EventId>,
) -> (App, lattice_core::api::CoreEndpoint) {
    let (handle, endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    app.screen = Screen::Shell;
    app.room.open(room_summary(room, Membership::Joined));
    let _ = app.update(core_event(Event::Extras(ExtrasEvt::GifSettings {
        request: None,
        provider: GifProvider::Giphy,
        has_key: vec![GifProvider::Giphy],
        favourites: vec![gif_of("a")],
    })));
    if let Some(root) = thread.clone() {
        let _ = app.room_intent(screens::room::Intent::OpenThread(root));
        let _ = app.flush();
    }
    let _ = app.update(Message::Extras(screens::extras::Message::OpenGifPicker(
        RoomId::from(room),
        thread,
    )));
    (app, endpoint)
}

/// Picks the first favourite of the open picker, and returns the request of its download.
pub(super) fn pick_first_gif(
    app: &mut App,
    endpoint: &mut lattice_core::api::CoreEndpoint,
) -> RequestId {
    let _ = sent(endpoint);
    let _ = app.update(Message::Extras(screens::extras::Message::PickGif(0)));
    sent(endpoint)
        .into_iter()
        .find_map(|command| match command {
            Command::Extras(ExtrasCmd::DownloadGif { request, .. }) => Some(request),
            _ => None,
        })
        .expect("the picked GIF is downloaded")
}

/// The core's answer to a download: the bytes of the GIF.
pub(super) fn gif_file(request: RequestId) -> Message {
    core_event(Event::Extras(ExtrasEvt::GifFile {
        request,
        name: "a.gif".to_owned(),
        mime: "image/gif".to_owned(),
        bytes: GifBytes(Arc::new(vec![1, 2, 3])),
    }))
}

/// Whether the commands send the file `a.gif` of `bytes` as an attachment.
pub(super) fn sends_gif(commands: &[Command]) -> bool {
    commands.iter().any(|command| {
        matches!(
            command,
            Command::Timeline(TimelineCmd::SendAttachment {
                name,
                mime,
                bytes,
                thread: None,
                ..
            }) if name == "a.gif" && mime == "image/gif" && bytes == &[1, 2, 3]
        )
    })
}

/// Whether the commands send the file `a.gif` of `bytes` into the thread `root`.
pub(super) fn sends_gif_in_thread(commands: &[Command], root: &EventId) -> bool {
    commands.iter().any(|command| {
        matches!(
            command,
            Command::Timeline(TimelineCmd::SendAttachment {
                name,
                mime,
                bytes,
                thread: Some(opened_root),
                ..
            }) if name == "a.gif"
                && mime == "image/gif"
                && bytes == &[1, 2, 3]
                && opened_root == root
        )
    })
}

#[test]
fn downloaded_gif_is_attached_to_the_composer_and_sent_on_send() {
    let (mut app, mut endpoint) = app_with_gif_picker("!design:lattice.test", None);
    let download = pick_first_gif(&mut app, &mut endpoint);
    assert!(
        app.extras.gif_picker_open(),
        "the picker waits for the file"
    );

    let _ = app.update(gif_file(download));
    assert!(
        !app.extras.gif_picker_open(),
        "the picker closes once the GIF is attached"
    );
    assert!(
        !sends_gif(&sent(&mut endpoint)),
        "nothing is sent before Send"
    );

    let _ = app.update(Message::Composer(screens::composer::Message::Send));
    assert!(
        sends_gif(&sent(&mut endpoint)),
        "the GIF is sent as an attachment"
    );
}

#[test]
fn gif_answer_for_a_thread_is_attached_to_the_thread_composer() {
    let thread = EventId::from("$root:lattice.test");
    let (mut app, mut endpoint) = app_with_gif_picker("!design:lattice.test", Some(thread.clone()));
    let download = pick_first_gif(&mut app, &mut endpoint);

    let _ = app.update(gif_file(download));
    assert!(
        !app.extras.gif_picker_open(),
        "the picker closes once the GIF is attached"
    );
    let _ = sent(&mut endpoint);
    let _ = app.update(Message::ThreadComposer(screens::composer::Message::Send));
    let commands = sent(&mut endpoint);
    assert!(sends_gif_in_thread(&commands, &thread), "{commands:?}");
    assert!(!sends_gif(&commands), "not the main timeline: {commands:?}");
}

#[test]
fn gif_answer_after_the_picker_closed_is_not_attached() {
    let (mut app, mut endpoint) = app_with_gif_picker("!design:lattice.test", None);
    let download = pick_first_gif(&mut app, &mut endpoint);
    let _ = app.update(Message::Extras(screens::extras::Message::CloseGifPicker));

    let _ = app.update(gif_file(download));
    let _ = app.update(Message::Composer(screens::composer::Message::Send));
    assert!(!sends_gif(&sent(&mut endpoint)));
}

#[test]
fn switching_rooms_closes_the_gif_picker() {
    let (mut app, _endpoint) = app_with_gif_picker("!design:lattice.test", None);
    let _ = app.room_list.on_diff(ListDiff::Reset(vec![
        room_summary("!design:lattice.test", Membership::Joined),
        room_summary("!other:lattice.test", Membership::Joined),
    ]));
    assert!(app.extras.gif_picker_open());

    let _ = app.update(Message::RoomList(screens::room_list::Message::Open(
        RoomId::from("!other:lattice.test"),
    )));
    assert_eq!(
        app.room.current().map(RoomId::as_str),
        Some("!other:lattice.test")
    );
    assert!(
        !app.extras.gif_picker_open(),
        "the picker of the room left behind is closed"
    );
    assert!(!app.extras.wants_frames());
}

#[test]
fn the_gif_picker_opens_as_a_popover_without_an_overlay() {
    let (app, _endpoint) = app_with_gif_picker("!design:lattice.test", None);
    assert_eq!(app.overlay, None);
    assert!(
        app.extras
            .gif_picker_open_for(&RoomId::from("!design:lattice.test"), None)
    );
}

#[test]
fn escape_closes_the_gif_picker() {
    let (mut app, _endpoint) = app_with_gif_picker("!design:lattice.test", None);
    let task = app.update(Message::Escape { captured: false });
    assert!(!app.extras.gif_picker_open());
    assert!(task.units() > 0, "the composer gets the focus back");
}

#[test]
fn the_gif_picker_closes_on_its_own_close_message() {
    let (mut app, _endpoint) = app_with_gif_picker("!design:lattice.test", None);
    let task = app.update(Message::Extras(screens::extras::Message::CloseGifPicker));
    assert!(!app.extras.gif_picker_open());
    assert_eq!(app.overlay, None);
    assert!(task.units() > 0, "the composer gets the focus back");
}

#[test]
fn closing_the_thread_gif_picker_focuses_the_thread_composer() {
    let thread = EventId::from("$root:lattice.test");
    let (mut app, _endpoint) = app_with_gif_picker("!design:lattice.test", Some(thread));
    let task = app.update(Message::Escape { captured: false });
    assert!(!app.extras.gif_picker_open());
    assert!(task.units() > 0, "the thread composer gets the focus back");
}

#[test]
fn a_picked_gif_returns_the_focus_to_its_composer() {
    let target = screens::extras::gif_picker::GifTarget {
        room: RoomId::from("!design:lattice.test"),
        thread: None,
    };
    let (mut app, _endpoint) = app_with_gif_picker("!design:lattice.test", None);
    let task = app.attach_gif(
        target,
        crate::widgets::composer::Attachment::new("a.gif", "image/gif", vec![1]),
    );
    assert!(task.units() > 0, "attaching the GIF focuses the composer");
}

#[test]
fn gif_answer_for_another_room_is_not_attached() {
    let (mut app, mut endpoint) = app_with_gif_picker("!design:lattice.test", None);
    let download = pick_first_gif(&mut app, &mut endpoint);
    app.room
        .open(room_summary("!other:lattice.test", Membership::Joined));
    // An update moves the composer to the room now open.
    let _ = app.update(Message::Composer(screens::composer::Message::Send));
    let _ = sent(&mut endpoint);

    let _ = app.update(gif_file(download));
    let _ = app.update(Message::Composer(screens::composer::Message::Send));
    assert!(!sends_gif(&sent(&mut endpoint)));
}

#[test]
fn a_refused_room_avatar_is_toasted() {
    let (mut app, mut endpoint) = shell_with_core();
    let _ = app.composer_intent(screens::composer::Intent::SetRoomAvatarUrl {
        room: RoomId::from("!room:lattice.test"),
        url: MxcUri::from("mxc://lattice.test/avatar"),
    });
    let request = sent(&mut endpoint)
        .into_iter()
        .find_map(|cmd| match cmd {
            Command::Rooms(RoomsCmd::SetRoomAvatarUrl { request, .. }) => Some(request),
            _ => None,
        })
        .expect("the avatar was sent");

    let toasts = app.next_toast_id;
    let _ = app.update(core_event(Event::Error {
        area: lattice_core::api::Area::Rooms,
        request: Some(request),
        kind: lattice_core::api::ErrorKind::Other("M_FORBIDDEN: nope".to_owned()),
    }));
    assert_eq!(app.next_toast_id, toasts + 1, "the refusal is reported");
}

#[test]
fn slash_avatar_unreadable_shows_toast_and_sends_nothing() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let room = RoomId::from("!room:lattice.test");
    let toasts = app.next_toast_id;
    let _ = app.update(Message::SlashAvatarRead(room, None));

    assert_eq!(app.next_toast_id, toasts + 1, "the failure is reported");
    let commands = sent(&mut endpoint);
    assert!(
        !commands
            .iter()
            .any(|cmd| matches!(cmd, Command::Rooms(RoomsCmd::SetRoomAvatar { .. }))),
        "{commands:?}"
    );
}

#[test]
fn show_help_with_overlay_open_shows_toast() {
    let (handle, _endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    app.overlay = Some(Overlay::UserSettings);
    let toasts = app.next_toast_id;
    app.show_help();

    assert_eq!(
        app.overlay,
        Some(Overlay::UserSettings),
        "the open overlay stays"
    );
    assert!(!app.message_dialogs.is_open());
    assert_eq!(app.next_toast_id, toasts + 1, "the refusal is said");
}

#[test]
fn devtools_command_opens_dialog() {
    let (handle, _endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let room = RoomId::from("!design:lattice.test");

    let _ = app.composer_intent(screens::composer::Intent::ShowDevtools(room));

    assert_eq!(app.overlay, Some(Overlay::Devtools));
    assert!(app.dialogs.devtools.is_open());
}

#[test]
fn devtools_close_clears_overlay() {
    let (handle, _endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let room = RoomId::from("!design:lattice.test");

    let _ = app.composer_intent(screens::composer::Intent::ShowDevtools(room.clone()));
    let _ = app.update(Message::CloseOverlay);
    assert_eq!(app.overlay, None);
    assert!(!app.dialogs.devtools.is_open());

    // The dialog's own close button ends it with an outcome: the overlay is cleared too.
    let _ = app.composer_intent(screens::composer::Intent::ShowDevtools(room));
    let _ = app.finish_dialog(Finished::Devtools(DevtoolsOutcome::Closed));
    assert_eq!(app.overlay, None);
}

#[test]
fn devtools_escape_goes_back_not_closed() {
    let (handle, _endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let room = RoomId::from("!design:lattice.test");
    let back = || {
        Message::Dialogs(screens::dialogs::Message::Devtools(
            screens::dialogs::devtools::Message::Back,
        ))
    };

    let _ = app.composer_intent(screens::composer::Intent::ShowDevtools(room));
    let _ = app.update(Message::Dialogs(screens::dialogs::Message::Devtools(
        screens::dialogs::devtools::Message::ExploreRoomState,
    )));

    // The first Escape leaves the room state for the home screen: the dialog stays open.
    let _ = app.update(back());
    assert_eq!(app.overlay, Some(Overlay::Devtools));
    assert!(app.dialogs.devtools.is_open());

    // On the home screen, Escape closes the dialog.
    let _ = app.update(back());
    assert_eq!(app.overlay, None);
    assert!(!app.dialogs.devtools.is_open());
}

/// An app with the message subscriptions on, and no dialog open.
pub(super) fn app_with_subscriptions() -> App {
    let (handle, _endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    app.extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: vec![FeatureId::MessageSubscriptions],
    }));
    let _ = app.extras.take_intents();
    app
}

/// An app with the Autocorrect feature on and its settings read, and the core's endpoint.
pub(super) fn app_with_autocorrect() -> (App, lattice_core::api::CoreEndpoint) {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    app.extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: vec![FeatureId::Autocorrect],
    }));
    let _ = app.flush();
    let request = sent(&mut endpoint)
        .into_iter()
        .find_map(|command| match command {
            Command::Extras(ExtrasCmd::GetAutocorrectSettings { request }) => Some(request),
            _ => None,
        })
        .expect("the settings are read when the feature turns on");
    app.extras
        .on_event(&Event::Extras(ExtrasEvt::AutocorrectSettings {
            request,
            settings: AutocorrectSettings {
                server_url: ServerUrl("http://127.0.0.1:8091".to_owned()),
                language: "auto".to_owned(),
                username: Username(String::new()),
                native_spellcheck_off: false,
                has_api_key: false,
                ignored: Vec::new(),
                disabled_rules: Vec::new(),
            },
        }));
    (app, endpoint)
}

/// Replaces the room composer's text, as an edit does.
pub(super) fn type_into_room(app: &mut App, text: &str) {
    app.composer.enable_for_test();
    let _ = app.update(Message::Composer(
        screens::composer::Message::ReplaceRange {
            range: 0..0,
            with: ComposerText(text.to_owned()),
        },
    ));
}

/// The pause of the room composer's check ran out: the first pause since the settings were
/// read has generation 1.
pub(super) fn pause_ran_out(app: &mut App) {
    let _ = app.update(Message::Extras(screens::extras::Message::Autocorrect(
        screens::extras::autocorrect::Message::Due {
            slot: ComposerSlot::Room,
            generation: 1,
        },
    )));
}

/// The checks sent to the core, with the text each one checks.
pub(super) fn checks_sent(
    endpoint: &mut lattice_core::api::CoreEndpoint,
) -> Vec<(RequestId, String)> {
    sent(endpoint)
        .into_iter()
        .filter_map(|command| match command {
            Command::Extras(ExtrasCmd::CheckText { request, text }) => Some((request, text.0)),
            _ => None,
        })
        .collect()
}

/// An app whose room composer holds `hello world`, checked, with one spelling match painted
/// on it.
pub(super) fn app_with_a_match() -> (App, lattice_core::api::CoreEndpoint) {
    let (mut app, mut endpoint) = app_with_autocorrect();
    type_into_room(&mut app, "hello world");
    pause_ran_out(&mut app);
    let (request, _) = checks_sent(&mut endpoint)
        .into_iter()
        .next()
        .expect("the pause sends the check");
    app.extras
        .on_event(&Event::Extras(ExtrasEvt::AutocorrectMatches {
            request,
            matches: vec![AutocorrectMatch {
                start: 0,
                end: 5,
                kind: AutocorrectKind::Spelling,
                rule: "MORFOLOGIK_RULE_EN_US".to_owned(),
                message: "Possible spelling mistake".to_owned(),
                replacements: vec!["hello".to_owned()],
            }],
        }));
    let _ = app.flush();
    (app, endpoint)
}

#[test]
fn a_typed_text_is_checked_once_its_pause_runs() {
    let (mut app, mut endpoint) = app_with_autocorrect();
    type_into_room(&mut app, "hello world");
    assert!(
        checks_sent(&mut endpoint).is_empty(),
        "the pause is running"
    );
    pause_ran_out(&mut app);
    let checks = checks_sent(&mut endpoint);
    assert_eq!(checks.len(), 1, "{checks:?}");
    assert_eq!(checks[0].1, "hello world");
}

#[test]
fn the_matches_are_painted_on_the_composer_that_was_checked() {
    let (app, _endpoint) = app_with_a_match();
    assert_eq!(
        app.composer
            .decorations(screens::extras::autocorrect::SOURCE)
            .len(),
        1
    );
    assert!(
        app.thread_composer
            .decorations(screens::extras::autocorrect::SOURCE)
            .is_empty()
    );
}

#[test]
fn matches_that_arrive_are_underlined_over_their_ranges() {
    let (app, _endpoint) = app_with_a_match();
    let ranges: Vec<_> = app
        .composer
        .decorations(screens::extras::autocorrect::SOURCE)
        .iter()
        .map(|mark| mark.range.clone())
        .collect();
    assert_eq!(ranges, vec![0..5]);
}

#[test]
fn a_click_on_a_match_opens_its_popover_on_that_composer() {
    let (mut app, _endpoint) = app_with_a_match();
    app.decoration_clicked(
        ComposerSlot::Room,
        screens::extras::autocorrect::SOURCE,
        0,
        Rectangle {
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
        },
    );
    assert!(app.composer.external_popover_open());
    assert!(!app.thread_composer.external_popover_open());
}

#[test]
fn an_external_message_of_the_composer_reaches_the_mod() {
    let (mut app, mut endpoint) = app_with_autocorrect();
    type_into_room(&mut app, "hello world");
    assert!(
        checks_sent(&mut endpoint).is_empty(),
        "the pause is running"
    );
    let _ = app.composer_intent(screens::composer::Intent::External(
        screens::extras::Message::Autocorrect(screens::extras::autocorrect::Message::Due {
            slot: ComposerSlot::Room,
            generation: 1,
        }),
    ));
    let _ = app.flush();
    assert_eq!(checks_sent(&mut endpoint).len(), 1);
}

#[test]
fn with_the_feature_off_nothing_is_sent_to_the_autocorrect_core() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    type_into_room(&mut app, "hello world");
    let _ = app.flush();
    let commands = sent(&mut endpoint);
    assert!(
        !commands.iter().any(|command| matches!(
            command,
            Command::Extras(ExtrasCmd::CheckText { .. } | ExtrasCmd::SetAutocorrectSettings { .. })
        )),
        "{commands:?}"
    );
}

#[test]
fn plus_n_opens_the_user_settings_with_no_dialog_open() {
    let mut app = app_with_subscriptions();
    let _ = app.update(Message::Extras(
        screens::extras::Message::OpenSubscriptionSettings,
    ));
    assert_eq!(app.overlay, Some(Overlay::UserSettings));
    assert!(app.user_settings.is_open());
}

#[test]
fn plus_n_closes_the_extras_dialog_then_opens_the_user_settings() {
    let mut app = app_with_subscriptions();
    app.overlay = Some(Overlay::Extras);
    let _ = app.update(Message::Extras(
        screens::extras::Message::OpenSubscriptionSettings,
    ));
    assert_eq!(app.overlay, Some(Overlay::UserSettings));
    assert!(app.user_settings.is_open());
}

#[test]
fn plus_n_with_another_dialog_open_does_nothing() {
    let mut app = app_with_subscriptions();
    app.overlay = Some(Overlay::RoomSettings);
    let _ = app.update(Message::Extras(
        screens::extras::Message::OpenSubscriptionSettings,
    ));
    assert_eq!(app.overlay, Some(Overlay::RoomSettings));
    assert!(!app.user_settings.is_open());
}

#[test]
fn open_from_the_settings_replaces_the_settings_with_the_matches() {
    let mut app = app_with_subscriptions();
    app.user_settings.open(None);
    app.overlay = Some(Overlay::UserSettings);
    let _ = app.update(Message::Extras(screens::extras::Message::OpenSubscription(
        1,
    )));
    assert_eq!(app.overlay, Some(Overlay::Extras));
    assert!(!app.user_settings.is_open());
}

#[test]
fn open_from_the_settings_keeps_another_dialog() {
    let mut app = app_with_subscriptions();
    app.overlay = Some(Overlay::RoomSettings);
    let _ = app.update(Message::Extras(screens::extras::Message::OpenSubscription(
        1,
    )));
    assert_eq!(app.overlay, Some(Overlay::RoomSettings));
}

#[test]
fn slash_avatar_read_sends_set_room_avatar() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let room = RoomId::from("!room:lattice.test");
    let _ = app.update(Message::SlashAvatarRead(
        room.clone(),
        Some(("image/png".to_owned(), vec![1, 2])),
    ));

    let commands = sent(&mut endpoint);
    assert!(
        commands.iter().any(|cmd| matches!(
            cmd,
            Command::Rooms(RoomsCmd::SetRoomAvatar { room: sent_room, mime, data, .. })
                if *sent_room == room && mime == "image/png" && data == &[1, 2]
        )),
        "{commands:?}"
    );
}
