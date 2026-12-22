use lattice_core::api::media::MediaRef;
use lattice_core::api::timeline::{
    EventItem, EventKey, ImageInfo, MessageContent, MessageKind, Poll, PollAnswer, PollKind,
    SendState, StateChange, TimelineContent,
};
use lattice_core::api::{Command, Event, ExtrasCmd, ExtrasEvt, FeatureId, MxcUri, UserId};

use super::*;
use crate::extensions::Extension;
use crate::screens::{call, extras};
use crate::widgets::menu::{ITEM_HEIGHT, MAX_HEIGHT};

const ROOM: &str = "!room:example.org";

fn room() -> RoomId {
    RoomId::from(ROOM)
}

/// A poll of two answers, open or ended.
fn poll_of(ended: bool) -> Poll {
    let answer = |id: &str| PollAnswer {
        id: id.to_owned(),
        text: id.to_owned(),
        votes: 0,
    };
    Poll {
        question: "Lunch?".to_owned(),
        kind: PollKind::Disclosed,
        max_selections: 1,
        answers: vec![answer("a"), answer("b")],
        total_votes: 0,
        own_votes: Vec::new(),
        ended,
        edited: false,
    }
}

fn remote(id: &str, content: TimelineContent, own: bool) -> EventItem {
    EventItem {
        key: EventKey::Remote(EventId::from(id)),
        sender: UserId::from("@alice:example.org"),
        sender_name: None,
        sender_avatar: None,
        timestamp_ms: 0,
        is_own: own,
        content,
        reactions: Vec::new(),
        read_by: Vec::new(),
        send_state: None,
        edited: false,
        in_reply_to: None,
        thread_root: None,
        thread_summary: None,
        shield: None,
        can_edit: own,
        can_reply: true,
        redaction_pending: false,
        redaction: None,
    }
}

fn text_content(body: &str) -> TimelineContent {
    TimelineContent::Message(MessageContent {
        mentions_room: false,
        body: body.to_owned(),
        formatted_html: None,
        kind: MessageKind::Text,
    })
}

fn local_failed() -> EventItem {
    EventItem {
        key: EventKey::Local("txn-1".to_owned()),
        send_state: Some(SendState::Failed {
            recoverable: true,
            reason: "Network error".to_owned(),
        }),
        can_edit: false,
        can_reply: false,
        redaction_pending: false,
        redaction: None,
        ..remote("$unused", text_content("Lost message"), true)
    }
}

fn sticker() -> EventItem {
    remote(
        "$sticker",
        TimelineContent::Sticker {
            body: "wave".to_owned(),
            source: MediaRef {
                uri: MxcUri::from("mxc://example.org/wave"),
                source_json: "{}".to_owned(),
            },
        },
        true,
    )
}

fn target(event: &EventItem) -> Target {
    Target {
        room: room(),
        key: event.key.clone(),
    }
}

fn own_message() -> EventItem {
    remote("$own", text_content("Hello"), true)
}

fn other_message() -> EventItem {
    remote("$other", text_content("Hi"), false)
}

/// The labels of the items of a menu, separators as `---`.
fn labels(menu: &[MenuItem]) -> Vec<String> {
    menu.iter()
        .map(|item| match item {
            Item::Action { label, .. } => label.clone(),
            Item::Separator => "---".to_owned(),
            #[allow(unreachable_patterns)]
            _ => String::new(),
        })
        .collect()
}

#[test]
fn reply_queues_reply_intent() {
    let event = own_message();
    let mut state = State::default();
    state.update(Message::Reply(target(&event)));
    assert_eq!(state.take_intents(), vec![Intent::Reply(event.key.clone())]);
    assert!(state.take_outbox().is_empty());
}

#[test]
fn quote_queues_quote_intent_with_the_quoted_text() {
    let mut state = State::default();
    let quote = quote_text("a\nb");
    state.update(Message::Quote(quote.clone()));
    assert_eq!(state.take_intents(), vec![Intent::Quote(quote)]);
    assert!(state.take_outbox().is_empty());
}

#[test]
fn quote_prefixes_each_line_and_adds_a_blank_line() {
    assert_eq!(quote_text("a\nb"), "> a\n> b\n\n");
}

#[test]
fn quote_is_in_the_menu_after_copy_text() {
    let event = own_message();
    let actions = actions_for(&event);
    let copy = actions
        .menu
        .iter()
        .position(|entry| *entry == MenuEntry::CopyText);
    let quote = actions
        .menu
        .iter()
        .position(|entry| *entry == MenuEntry::Quote);
    assert_eq!(quote, copy.map(|index| index + 1));
    let menu = menu_items(&target(&event), &actions.menu, &event);
    assert!(labels(&menu).contains(&"Quote".to_owned()));
}

#[test]
fn reply_in_thread_action_queues_open_thread() {
    let event = own_message();
    let mut state = State::default();
    state.update(Message::ReplyInThread(target(&event)));
    assert_eq!(
        state.take_intents(),
        vec![Intent::OpenThread(EventId::from("$own"))]
    );
    assert!(state.take_outbox().is_empty());
}

#[test]
fn reply_in_thread_hidden_for_thread_replies() {
    let reply = EventItem {
        thread_root: Some(EventId::from("$root")),
        ..own_message()
    };
    let actions = actions_for(&reply);
    assert!(!actions.bar.contains(&BarAction::ThreadReply));
    assert!(!actions.menu.contains(&MenuEntry::ThreadReply));

    let actions = actions_for(&own_message());
    assert!(actions.bar.contains(&BarAction::ThreadReply));
    assert!(actions.menu.contains(&MenuEntry::ThreadReply));
}

#[test]
fn edit_hidden_when_cannot_edit() {
    let other = EventItem {
        can_edit: false,
        ..other_message()
    };
    let actions = actions_for(&other);
    assert!(!actions.bar.contains(&BarAction::Edit));
    assert!(!actions.menu.contains(&MenuEntry::Edit));

    let actions = actions_for(&own_message());
    assert!(actions.bar.contains(&BarAction::Edit));
    assert!(actions.menu.contains(&MenuEntry::Edit));
}

#[test]
fn bar_has_react_more_after_quick_reactions() {
    let actions = actions_for(&own_message());
    assert_eq!(actions.bar.len(), 3 + 1 + 4);
    assert!(matches!(actions.bar[0], BarAction::React { .. }));
    assert!(matches!(actions.bar[1], BarAction::React { .. }));
    assert!(matches!(actions.bar[2], BarAction::React { .. }));
    assert_eq!(actions.bar[3], BarAction::ReactMore);
    assert_eq!(actions.bar[4], BarAction::Reply);

    // A thread's replies have the same bar: quick reactions, then the React button.
    let reply = EventItem {
        thread_root: Some(EventId::from("$root")),
        ..own_message()
    };
    let thread = actions_in(&reply, &Surface::Thread(EventId::from("$root")));
    assert!(matches!(thread.bar[0], BarAction::React { .. }));
    assert!(thread.bar.contains(&BarAction::ReactMore));

    // Local echoes have no reactions at all.
    let local = local_failed();
    assert!(!actions_for(&local).bar.contains(&BarAction::ReactMore));
}

#[test]
fn quick_reaction_queues_toggle() {
    let event = own_message();
    let mut state = State::default();
    state.update(Message::React {
        target: target(&event),
        reaction: "👍".to_owned(),
    });
    let outbox = state.take_outbox();
    assert_eq!(outbox.len(), 1);
    match &outbox[0] {
        Command::Timeline(TimelineCmd::ToggleReaction {
            room,
            key,
            reaction,
            ..
        }) => {
            assert_eq!(room, &self::room());
            assert_eq!(key, &event.key);
            assert_eq!(reaction, "👍");
        }
        other => panic!("unexpected command {other:?}"),
    }
}

#[test]
fn remove_asks_confirmation() {
    let event = own_message();
    let mut state = State::default();
    state.update(Message::AskRemove(target(&event)));
    assert!(state.overlay().is_some());
    assert!(state.take_outbox().is_empty());
}

#[test]
fn confirm_remove_queues_redact() {
    let event = own_message();
    let mut state = State::default();
    state.update(Message::AskRemove(target(&event)));
    state.update(Message::ConfirmRemove);
    let outbox = state.take_outbox();
    assert_eq!(outbox.len(), 1);
    match &outbox[0] {
        Command::Timeline(TimelineCmd::Redact { key, reason, .. }) => {
            assert_eq!(key, &event.key);
            assert_eq!(reason, &None);
        }
        other => panic!("unexpected command {other:?}"),
    }
    assert!(state.overlay().is_none());
}

#[test]
fn cancel_remove_queues_nothing() {
    let event = own_message();
    let mut state = State::default();
    state.update(Message::AskRemove(target(&event)));
    state.update(Message::CancelRemove);
    assert!(state.take_outbox().is_empty());
    assert!(state.overlay().is_none());
}

#[test]
fn failed_local_echo_offers_retry() {
    let echo = local_failed();
    let actions = actions_for(&echo);
    assert_eq!(actions.bar, vec![BarAction::Retry, BarAction::Cancel]);
    assert!(actions.menu.contains(&MenuEntry::Retry));
    assert!(actions.menu.contains(&MenuEntry::Cancel));
    assert!(!actions.bar.contains(&BarAction::Options));
}

#[test]
fn retry_and_cancel_queue_their_commands() {
    let echo = local_failed();
    let mut state = State::default();
    state.update(Message::Retry(target(&echo)));
    state.update(Message::Cancel(target(&echo)));
    let outbox = state.take_outbox();
    assert_eq!(outbox.len(), 2);
    match &outbox[0] {
        Command::Timeline(TimelineCmd::RetrySend { key, .. }) => assert_eq!(key, &echo.key),
        other => panic!("unexpected command {other:?}"),
    }
    match &outbox[1] {
        Command::Timeline(TimelineCmd::CancelSend { key, .. }) => assert_eq!(key, &echo.key),
        other => panic!("unexpected command {other:?}"),
    }
}

#[test]
fn state_event_has_no_actions() {
    let state_event = remote(
        "$state",
        TimelineContent::State(StateChange::Topic(None)),
        true,
    );
    assert_eq!(actions_for(&state_event), Actions::default());
}

#[test]
fn redacted_and_undecryptable_have_no_actions() {
    let redacted = remote("$redacted", TimelineContent::Redacted, false);
    let utd = remote(
        "$utd",
        TimelineContent::UnableToDecrypt {
            reason: "missing key".to_owned(),
            cause: lattice_core::api::crypto::UtdReason::Unknown,
        },
        false,
    );
    assert_eq!(actions_for(&redacted), Actions::default());
    assert_eq!(actions_for(&utd), Actions::default());
}

#[test]
fn remove_is_hidden_on_others_events() {
    let actions = actions_for(&other_message());
    assert!(!actions.menu.contains(&MenuEntry::Remove));
    assert!(
        actions_for(&own_message())
            .menu
            .contains(&MenuEntry::Remove)
    );
}

#[test]
fn copy_link_is_absent_for_local_echoes() {
    let actions = actions_for(&local_failed());
    assert!(!actions.menu.contains(&MenuEntry::CopyLink));
}

#[test]
fn copy_link_uses_matrix_to() {
    assert_eq!(
        event_link(&room(), &EventId::from("$event")),
        "https://matrix.to/#/!room:example.org/$event"
    );
    let event = own_message();
    let actions = actions_for(&event);
    assert!(actions.menu.contains(&MenuEntry::CopyLink));
    let menu = menu_items(&target(&event), &actions.menu, &event);
    assert!(labels(&menu).contains(&"Copy link".to_owned()));
}

#[test]
fn copy_gives_a_task() {
    let mut state = State::default();
    state.update(Message::Copy("text".to_owned()));
    assert!(state.take_task().is_some());
    assert!(state.take_task().is_none());
}

#[test]
fn sticker_gets_the_bar_but_no_copy_text() {
    let event = sticker();
    let actions = actions_for(&event);
    assert!(!actions.bar.is_empty());
    assert!(!actions.menu.contains(&MenuEntry::CopyText));
    assert!(actions.menu.contains(&MenuEntry::CopyLink));
}

#[test]
fn open_menu_clears_the_options_menu() {
    let event = own_message();
    let mut state = State::default();
    state.update(Message::Options {
        target: target(&event),
        open: true,
    });
    assert!(state.options_for.is_some());
    state.update(Message::OpenMenu {
        target: target(&event),
        at: Point::new(1.0, 2.0),
    });
    assert!(state.options_for.is_none());
    assert_eq!(state.menu_for, Some(target(&event)));
}

#[test]
fn options_open_closes_the_context_menu() {
    let event = own_message();
    let mut state = State::default();
    state.update(Message::OpenMenu {
        target: target(&event),
        at: Point::new(1.0, 2.0),
    });
    state.update(Message::Options {
        target: target(&event),
        open: true,
    });
    assert!(state.menu_for.is_none());
    assert!(!state.menu.is_open());
    assert!(state.options_for.is_some());
}

#[test]
fn options_close_only_clears_its_own_event() {
    let event = own_message();
    let other = other_message();
    let mut state = State::default();
    state.update(Message::Options {
        target: target(&event),
        open: true,
    });
    state.update(Message::Options {
        target: target(&other),
        open: false,
    });
    assert_eq!(state.options_for, Some(target(&event)));
    state.update(Message::Options {
        target: target(&event),
        open: false,
    });
    assert!(state.options_for.is_none());
}

/// A message menu extension with one entry, as a host registers it.
struct TestMessageMenu;

impl Extension<MessageTarget> for TestMessageMenu {
    fn key(&self) -> &'static str {
        "test.message_menu"
    }

    fn menu_items(&self, _ctx: &ExtCtx<'_>, _target: &MessageTarget) -> Vec<MenuItem> {
        vec![Item::Action {
            label: "Extra".to_owned(),
            icon: None,
            on_select: None,
            destructive: false,
        }]
    }
}

#[test]
fn message_menu_appends_extension_items() {
    let event = own_message();
    let mut ext = Extensions::default();
    ext.message_menu.register(Box::new(TestMessageMenu));
    let extras = extras::State::default();
    let call = call::State;
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    let target = target(&event);
    let own = menu_items(&target, &actions_for(&event).menu, &event);
    let extra = extension_items(&ext, &ctx, &target);
    let items = with_extensions(
        menu_items(&target, &actions_for(&event).menu, &event),
        extra,
    );
    let mut expected = labels(&own);
    expected.extend(["---".to_owned(), "Extra".to_owned()]);
    assert_eq!(labels(&items), expected);
}

#[test]
fn local_echo_menu_has_no_extension_items() {
    let echo = local_failed();
    let mut ext = Extensions::default();
    ext.message_menu.register(Box::new(TestMessageMenu));
    let extras = extras::State::default();
    let call = call::State;
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    assert!(extension_items(&ext, &ctx, &target(&echo)).is_empty());
}

/// The feature switch, the core's answer, then the message menu: the Save message entry is the
/// menu's last entry, and the menu may grow past `MAX_HEIGHT`, so the entry is not cut off below
/// the fold (it was, at 360 px, in the right-click and the options menus).
#[test]
fn save_message_entry_reaches_the_message_menus_after_the_feature_switch() {
    let mut extras = extras::State::default();
    extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: Vec::new(),
    }));
    let _ = extras.update(extras::Message::Toggle(FeatureId::SaveMessage, true));
    let request = match extras.take_outbox().as_slice() {
        [
            Command::Extras(ExtrasCmd::SetFeature {
                request,
                feature: FeatureId::SaveMessage,
                enabled: true,
            }),
        ] => *request,
        other => panic!("expected one SetFeature, got {other:?}"),
    };
    extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: Some(request),
        enabled: vec![FeatureId::SaveMessage],
    }));

    let event = own_message();
    let ext = Extensions::new();
    let call = call::State;
    let ctx = ExtCtx {
        extras: &extras,
        call: &call,
    };
    let target = target(&event);
    let extra = extension_items(&ext, &ctx, &target);
    let menu = message_menu(with_extensions(
        menu_items(&target, &actions_for(&event).menu, &event),
        extra,
    ));
    assert_eq!(
        labels(menu.items()).last().map(String::as_str),
        Some("Save message"),
    );
    assert!(menu.fits_window());
    // The rows would not fit the capped list: the entry is below the fold without the fit.
    assert!(menu.items().len() as f32 * ITEM_HEIGHT > MAX_HEIGHT);
}

#[test]
fn forget_room_closes_every_menu_and_confirmation() {
    let event = own_message();
    let mut state = State::default();
    state.update(Message::AskRemove(target(&event)));
    state.update(Message::OpenMenu {
        target: target(&other_message()),
        at: Point::new(1.0, 2.0),
    });
    state.forget_room();
    assert!(state.overlay().is_none());
    assert!(state.menu_for.is_none());
    assert!(state.options_for.is_none());
    assert!(!state.menu.is_open());
}

#[test]
fn menu_offers_forward_source_report_for_others() {
    let event = other_message();
    let actions = actions_for(&event);
    assert!(actions.menu.contains(&MenuEntry::Forward));
    assert!(actions.menu.contains(&MenuEntry::ViewSource));
    assert!(actions.menu.contains(&MenuEntry::Report));
    assert!(actions.menu.contains(&MenuEntry::Pin));
    assert!(!actions.menu.contains(&MenuEntry::Remove));
    let menu = menu_items(&target(&event), &actions.menu, &event);
    assert_eq!(
        labels(&menu),
        vec![
            "Reply".to_owned(),
            "Reply in thread".to_owned(),
            "Copy text".to_owned(),
            "Quote".to_owned(),
            "Copy link".to_owned(),
            "Forward".to_owned(),
            "Pin".to_owned(),
            "View source".to_owned(),
            "---".to_owned(),
            "Report".to_owned(),
        ]
    );
}

/// The menu of `event` in a room where we may (`can_redact`) or may not redact others' events.
fn menu_as(event: &EventItem, can_redact: bool) -> Vec<MenuEntry> {
    let mut state = State::default();
    state.set_can_redact(can_redact);
    state.actions_of(event).menu
}

#[test]
fn moderator_sees_remove_and_report_on_others_messages() {
    let menu = menu_as(&other_message(), true);
    assert!(menu.contains(&MenuEntry::Remove));
    assert!(menu.contains(&MenuEntry::Report));
    let remove = menu.iter().position(|entry| *entry == MenuEntry::Remove);
    let report = menu.iter().position(|entry| *entry == MenuEntry::Report);
    assert!(remove < report, "Remove comes before Report: {menu:?}");
}

#[test]
fn non_moderator_sees_report_only_on_others_messages() {
    let menu = menu_as(&other_message(), false);
    assert!(!menu.contains(&MenuEntry::Remove));
    assert!(menu.contains(&MenuEntry::Report));
}

#[test]
fn own_message_has_remove_for_moderator_and_non_moderator() {
    for can_redact in [true, false] {
        let menu = menu_as(&own_message(), can_redact);
        assert_eq!(menu.iter().filter(|e| **e == MenuEntry::Remove).count(), 1);
        assert!(!menu.contains(&MenuEntry::Report));
    }
}

#[test]
fn moderator_gets_no_remove_on_local_echo_or_redacted() {
    assert!(!menu_as(&local_failed(), true).contains(&MenuEntry::Remove));
    let redacted = remote("$redacted", TimelineContent::Redacted, false);
    assert_eq!(menu_as(&redacted, true), Vec::<MenuEntry>::new());
}

#[test]
fn own_message_has_no_report() {
    let actions = actions_for(&own_message());
    assert!(actions.menu.contains(&MenuEntry::Forward));
    assert!(actions.menu.contains(&MenuEntry::ViewSource));
    assert!(actions.menu.contains(&MenuEntry::Remove));
    assert!(!actions.menu.contains(&MenuEntry::Report));
}

#[test]
fn local_echo_has_none() {
    let actions = actions_for(&local_failed());
    assert!(!actions.menu.contains(&MenuEntry::Forward));
    assert!(!actions.menu.contains(&MenuEntry::ViewSource));
    assert!(!actions.menu.contains(&MenuEntry::Report));
}

#[test]
fn forward_and_report_queue_message_intents() {
    let event = other_message();
    let mut state = State::default();
    state.update(Message::Forward(target(&event)));
    state.update(Message::Report {
        target: target(&event),
        sender: UserId::from("@alice:example.org"),
    });
    assert_eq!(
        state.take_intents(),
        vec![
            Intent::Forward(MessageRef {
                room: room(),
                event: EventId::from("$other"),
                thread: None,
            }),
            Intent::Report {
                message: MessageRef {
                    room: room(),
                    event: EventId::from("$other"),
                    thread: None,
                },
                sender: UserId::from("@alice:example.org"),
            },
        ]
    );
}

#[test]
fn local_echo_forward_queues_nothing() {
    let mut state = State::default();
    state.update(Message::Forward(target(&local_failed())));
    assert!(state.take_intents().is_empty());
}

#[test]
fn image_message_offers_copy_and_save_image() {
    let image = remote(
        "$image",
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
                mimetype: Some("image/png".to_owned()),
            }),
        }),
        false,
    );
    let actions = actions_for(&image);
    assert!(actions.menu.contains(&MenuEntry::CopyImage));
    assert!(actions.menu.contains(&MenuEntry::SaveImage));
    let menu = menu_items(&target(&image), &actions.menu, &image);
    let labels = labels(&menu);
    assert!(labels.contains(&"Copy image".to_owned()), "{labels:?}");
    assert!(labels.contains(&"Save image".to_owned()), "{labels:?}");

    let source = MediaRef {
        uri: MxcUri::from("mxc://example.org/photo"),
        source_json: "{}".to_owned(),
    };
    let mut state = State::default();
    state.update(Message::CopyImage(source.clone()));
    state.update(Message::SaveImage {
        source: source.clone(),
        name: "photo.png".to_owned(),
    });
    assert_eq!(
        state.take_intents(),
        vec![
            Intent::CopyImage(source.clone()),
            Intent::SaveMedia {
                source,
                name: "photo.png".to_owned(),
            },
        ]
    );
}

#[test]
fn forward_offered_for_media_sticker_poll() {
    let image = remote(
        "$image",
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
                width: None,
                height: None,
                blurhash: None,
                mimetype: None,
            }),
        }),
        false,
    );
    let poll = remote("$poll", TimelineContent::Poll(poll_of(false)), false);
    for event in [&image, &sticker(), &poll] {
        let actions = actions_for(event);
        assert!(
            actions.menu.contains(&MenuEntry::Forward),
            "forward expected on {:?}",
            event.key
        );
    }
    let other = remote(
        "$other_unsupported",
        TimelineContent::Unsupported {
            description: "m.call.invite".to_owned(),
        },
        false,
    );
    assert!(actions_for(&other).menu.is_empty());
}

#[test]
fn own_open_poll_offers_end_poll_before_the_separator() {
    let event = remote("$poll", TimelineContent::Poll(poll_of(false)), true);
    let actions = actions_for(&event);
    assert!(actions.menu.contains(&MenuEntry::EndPoll));
    let end = actions.menu.iter().position(|e| *e == MenuEntry::EndPoll);
    let rule = actions.menu.iter().position(|e| *e == MenuEntry::Separator);
    assert!(end < rule);
}

#[test]
fn ended_or_others_poll_has_no_end_poll() {
    let ended = remote("$poll", TimelineContent::Poll(poll_of(true)), true);
    assert!(!actions_for(&ended).menu.contains(&MenuEntry::EndPoll));
    let others = remote("$poll", TimelineContent::Poll(poll_of(false)), false);
    assert!(!actions_for(&others).menu.contains(&MenuEntry::EndPoll));
}

/// A poll of two answers, open, with the given number of votes, sent by the user.
fn own_poll_with_votes(total_votes: u64) -> EventItem {
    let mut poll = poll_of(false);
    poll.total_votes = total_votes;
    remote("$poll", TimelineContent::Poll(poll), true)
}

#[test]
fn own_poll_without_votes_offers_edit_poll_before_end_poll() {
    let event = own_poll_with_votes(0);
    let actions = actions_for(&event);
    let edit = actions.menu.iter().position(|e| *e == MenuEntry::EditPoll);
    let end = actions.menu.iter().position(|e| *e == MenuEntry::EndPoll);
    assert!(edit.is_some());
    assert!(edit < end, "{:?}", actions.menu);
}

#[test]
fn edit_poll_is_hidden_once_voted_ended_or_not_own() {
    let voted = own_poll_with_votes(3);
    assert!(!actions_for(&voted).menu.contains(&MenuEntry::EditPoll));
    let ended = remote("$poll", TimelineContent::Poll(poll_of(true)), true);
    assert!(!actions_for(&ended).menu.contains(&MenuEntry::EditPoll));
    let others = remote("$poll", TimelineContent::Poll(poll_of(false)), false);
    assert!(!actions_for(&others).menu.contains(&MenuEntry::EditPoll));
}

#[test]
fn edit_poll_is_offered_in_a_thread_only_without_votes() {
    let root = Surface::Thread(EventId::from("$root"));
    let event = own_poll_with_votes(0);
    assert!(
        actions_in(&event, &root)
            .menu
            .contains(&MenuEntry::EditPoll)
    );
    let voted = own_poll_with_votes(1);
    assert!(
        !actions_in(&voted, &root)
            .menu
            .contains(&MenuEntry::EditPoll)
    );
}

#[test]
fn edit_poll_queues_the_edit_poll_intent() {
    let event = own_poll_with_votes(0);
    let mut state = State::default();
    state.update(Message::EditPoll(target(&event)));
    assert_eq!(
        state.take_intents(),
        vec![Intent::EditPoll(MessageRef {
            room: room(),
            event: EventId::from("$poll"),
            thread: None,
        })]
    );
}

#[test]
fn end_poll_is_offered_in_a_thread() {
    let root = EventId::from("$root");
    let event = remote("$poll", TimelineContent::Poll(poll_of(false)), true);
    let actions = actions_in(&event, &Surface::Thread(root));
    let source = actions
        .menu
        .iter()
        .position(|e| *e == MenuEntry::ViewSource);
    let edit = actions.menu.iter().position(|e| *e == MenuEntry::EditPoll);
    let end = actions.menu.iter().position(|e| *e == MenuEntry::EndPoll);
    assert_eq!(edit, source.map(|at| at + 1), "{:?}", actions.menu);
    assert_eq!(end, edit.map(|at| at + 1), "{:?}", actions.menu);
}

#[test]
fn end_poll_is_not_offered_on_others_or_ended_polls_in_a_thread() {
    let root = Surface::Thread(EventId::from("$root"));
    let others = remote("$poll", TimelineContent::Poll(poll_of(false)), false);
    assert!(
        !actions_in(&others, &root)
            .menu
            .contains(&MenuEntry::EndPoll)
    );
    let ended = remote("$poll", TimelineContent::Poll(poll_of(true)), true);
    assert!(!actions_in(&ended, &root).menu.contains(&MenuEntry::EndPoll));
}

#[test]
fn end_poll_in_a_thread_queues_the_intent_with_the_root() {
    let root = EventId::from("$root");
    let event = remote("$poll", TimelineContent::Poll(poll_of(false)), true);
    let mut state = State::default();
    state.set_thread(root.clone());
    state.update(Message::EndPoll(target(&event)));
    assert_eq!(
        state.take_intents(),
        vec![Intent::EndPoll(MessageRef {
            room: room(),
            event: EventId::from("$poll"),
            thread: Some(root),
        })]
    );
}

#[test]
fn end_poll_queues_the_end_poll_intent() {
    let event = remote("$poll", TimelineContent::Poll(poll_of(false)), true);
    let mut state = State::default();
    state.update(Message::EndPoll(target(&event)));
    assert_eq!(
        state.take_intents(),
        vec![Intent::EndPoll(MessageRef {
            room: room(),
            event: EventId::from("$poll"),
            thread: None,
        })]
    );
}

#[test]
fn menu_offers_forward_source_report_in_thread() {
    let root = EventId::from("$root");
    let surface = Surface::Thread(root.clone());
    let event = other_message();
    let actions = actions_in(&event, &surface);
    assert!(actions.menu.contains(&MenuEntry::Forward));
    assert!(actions.menu.contains(&MenuEntry::ViewSource));
    assert!(actions.menu.contains(&MenuEntry::Report));
    assert!(actions.menu.contains(&MenuEntry::Reply));
    assert!(!actions.menu.contains(&MenuEntry::ThreadReply));
    assert!(!actions.menu.contains(&MenuEntry::Remove));
    let menu = menu_items(&target(&event), &actions.menu, &event);
    assert_eq!(
        labels(&menu),
        vec![
            "Reply".to_owned(),
            "Copy text".to_owned(),
            "Quote".to_owned(),
            "Copy link".to_owned(),
            "Forward".to_owned(),
            "Pin".to_owned(),
            "View source".to_owned(),
            "---".to_owned(),
            "Report".to_owned(),
        ]
    );

    let mut state = State::default();
    state.set_thread(root.clone());
    state.update(Message::Forward(target(&event)));
    state.update(Message::ViewSource(target(&event)));
    assert_eq!(
        state.take_intents(),
        vec![
            Intent::Forward(MessageRef {
                room: room(),
                event: EventId::from("$other"),
                thread: Some(root.clone()),
            }),
            Intent::ViewSource(MessageRef {
                room: room(),
                event: EventId::from("$other"),
                thread: Some(root),
            }),
        ]
    );
}

/// A message of alice, edited or not.
fn edited_message(edited: bool) -> EventItem {
    EventItem {
        edited,
        ..other_message()
    }
}

#[test]
fn edit_history_offered_only_for_edited_remote_events() {
    let edited = edited_message(true);
    let actions = actions_for(&edited);
    assert!(actions.menu.contains(&MenuEntry::ViewEditHistory));
    let menu = menu_items(&target(&edited), &actions.menu, &edited);
    assert_eq!(
        labels(&menu),
        vec![
            "Reply".to_owned(),
            "Reply in thread".to_owned(),
            "Copy text".to_owned(),
            "Quote".to_owned(),
            "Copy link".to_owned(),
            "Forward".to_owned(),
            "Pin".to_owned(),
            "View source".to_owned(),
            "View edit history".to_owned(),
            "---".to_owned(),
            "Report".to_owned(),
        ]
    );

    let plain = edited_message(false);
    assert!(
        !actions_for(&plain)
            .menu
            .contains(&MenuEntry::ViewEditHistory)
    );
    let local = EventItem {
        key: EventKey::Local("txn-1".to_owned()),
        edited: true,
        ..local_failed()
    };
    assert!(
        !actions_for(&local)
            .menu
            .contains(&MenuEntry::ViewEditHistory)
    );
}

#[test]
fn edit_history_offered_in_a_thread_only_for_edited_replies() {
    let surface = Surface::Thread(EventId::from("$root"));
    let actions = actions_in(&edited_message(true), &surface);
    let source = actions
        .menu
        .iter()
        .position(|e| *e == MenuEntry::ViewSource);
    let history = actions
        .menu
        .iter()
        .position(|e| *e == MenuEntry::ViewEditHistory);
    assert_eq!(history, source.map(|at| at + 1), "{:?}", actions.menu);
    assert!(
        !actions_in(&edited_message(false), &surface)
            .menu
            .contains(&MenuEntry::ViewEditHistory)
    );
}

#[test]
fn view_edit_history_queues_the_intent_with_the_thread_root() {
    let event = edited_message(true);
    let mut state = State::default();
    state.update(Message::ViewEditHistory(target(&event)));
    assert_eq!(
        state.take_intents(),
        vec![Intent::EditHistory(MessageRef {
            room: room(),
            event: EventId::from("$other"),
            thread: None,
        })]
    );

    let root = EventId::from("$root");
    state.set_thread(root.clone());
    state.update(Message::ViewEditHistory(target(&event)));
    assert_eq!(
        state.take_intents(),
        vec![Intent::EditHistory(MessageRef {
            room: room(),
            event: EventId::from("$other"),
            thread: Some(root),
        })]
    );
}

#[test]
fn own_thread_reply_has_no_report_in_thread() {
    let actions = actions_in(&own_message(), &Surface::Thread(EventId::from("$root")));
    assert!(actions.menu.contains(&MenuEntry::Forward));
    assert!(!actions.menu.contains(&MenuEntry::Report));
    assert!(actions.menu.contains(&MenuEntry::Remove));
}

#[test]
fn thread_hover_bar_has_quick_reactions_react_more_and_edit() {
    let root = EventId::from("$root");
    let surface = Surface::Thread(root);
    let event = own_message();
    let actions = actions_in(&event, &surface);
    assert!(matches!(actions.bar[0], BarAction::React { .. }));
    assert!(actions.bar.contains(&BarAction::ReactMore));
    assert!(actions.bar.contains(&BarAction::Edit));
    assert!(actions.bar.contains(&BarAction::Options));
    assert!(!actions.bar.contains(&BarAction::ThreadReply));
    assert!(!actions.menu.contains(&MenuEntry::ThreadReply));

    // Others' replies can be reacted to, but not edited.
    let other = actions_in(&other_message(), &surface);
    assert!(other.bar.contains(&BarAction::ReactMore));
    assert!(!other.bar.contains(&BarAction::Edit));
}

#[test]
fn pin_is_offered_on_remote_events_only() {
    assert!(actions_for(&other_message()).menu.contains(&MenuEntry::Pin));
    assert!(actions_for(&own_message()).menu.contains(&MenuEntry::Pin));
    assert!(!actions_for(&local_failed()).menu.contains(&MenuEntry::Pin));
}

#[test]
fn pin_queues_the_pin_command() {
    let event = other_message();
    let mut state = State::default();
    state.update(Message::Pin(target(&event)));
    let commands = state.take_outbox();
    assert_eq!(commands.len(), 1, "{commands:?}");
    assert!(matches!(
        &commands[0],
        Command::Rooms(RoomsCmd::PinEvent { room: pinned, event, .. })
            if *pinned == room() && *event == EventId::from("$other")
    ));
    assert!(state.take_intents().is_empty());
}

#[test]
fn pinned_event_offers_unpin_instead_of_pin() {
    let event = other_message();
    let mut state = State::default();
    state.set_pinned(HashSet::from([EventId::from("$other")]));
    let menu = state.actions_of(&event).menu;
    assert!(menu.contains(&MenuEntry::Unpin));
    assert!(!menu.contains(&MenuEntry::Pin));

    // Another event in the same room keeps Pin.
    let other = own_message();
    let menu = state.actions_of(&other).menu;
    assert!(menu.contains(&MenuEntry::Pin));
    assert!(!menu.contains(&MenuEntry::Unpin));
}

#[test]
fn unpin_queues_the_unpin_command() {
    let event = other_message();
    let mut state = State::default();
    state.set_pinned(HashSet::from([EventId::from("$other")]));
    state.update(Message::Unpin(target(&event)));
    let commands = state.take_outbox();
    assert_eq!(commands.len(), 1, "{commands:?}");
    assert!(matches!(
        &commands[0],
        Command::Rooms(RoomsCmd::UnpinEvent { room: unpinned, event, .. })
            if *unpinned == room() && *event == EventId::from("$other")
    ));
    assert!(state.take_intents().is_empty());
}

/// The reason of the redaction the confirmation queued, after `reason` was typed.
fn redaction_reason(reason: &str) -> Option<String> {
    let event = own_message();
    let mut state = State::default();
    state.update(Message::AskRemove(target(&event)));
    state.update(Message::RemoveReason(reason.to_owned()));
    state.update(Message::ConfirmRemove);
    match state.take_outbox().as_slice() {
        [Command::Timeline(TimelineCmd::Redact { reason, .. })] => reason.clone(),
        other => panic!("unexpected commands {other:?}"),
    }
}

#[test]
fn remove_with_a_reason_redacts_with_it() {
    assert_eq!(
        redaction_reason("  spam  "),
        Some("spam".to_owned()),
        "trimmed"
    );
}

#[test]
fn remove_without_a_reason_redacts_with_none() {
    assert_eq!(redaction_reason(""), None);
    assert_eq!(redaction_reason("   "), None);
}

#[test]
fn cancel_and_a_new_ask_clear_the_typed_reason() {
    let event = own_message();
    let mut state = State::default();
    state.update(Message::AskRemove(target(&event)));
    state.update(Message::RemoveReason("spam".to_owned()));
    state.update(Message::CancelRemove);
    assert_eq!(state.remove_reason, "");
    state.update(Message::RemoveReason("spam".to_owned()));
    state.update(Message::AskRemove(target(&event)));
    assert_eq!(state.remove_reason, "");
    assert!(state.take_outbox().is_empty());
}
