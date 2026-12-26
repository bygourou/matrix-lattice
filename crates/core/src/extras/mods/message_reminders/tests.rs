use matrix_sdk::ruma::room_id;
use serde_json::json;
use wiremock::matchers::{method, path_regex};
use wiremock::{Mock, ResponseTemplate};

use super::*;
use crate::api::extras::ModEvt;
use crate::api::{ExtrasEvt, UserId};
use crate::extras::extras_test::{LoggedIn, logged_in};

const ROOM: &str = "!room:localhost";
const EVENT: &str = "$message:localhost";
const ALICE: &str = "@alice:localhost";
const HOUR_MS: u64 = 3_600_000;

fn room() -> RoomId {
    RoomId::from(ROOM)
}

fn event() -> EventId {
    EventId::from(EVENT)
}

fn mod_event(event: &Event) -> Option<&MessageRemindersEvt> {
    match event {
        Event::Extras(ExtrasEvt::Mod(ModEvt::MessageReminders(event))) => Some(event),
        _ => None,
    }
}

fn is_push(event: &Event, count: usize) -> bool {
    matches!(
        mod_event(event),
        Some(MessageRemindersEvt::List { request: None, reminders }) if reminders.len() == count
    )
}

/// The reminders of an answer to a command.
fn list_of(answer: Event) -> Vec<Reminder> {
    match mod_event(&answer) {
        Some(MessageRemindersEvt::List { reminders, .. }) => reminders.clone(),
        _ => panic!("expected the reminders, got {answer:?}"),
    }
}

/// What the server answers for the message, over a mock of priority 2.
async fn serve(account: &LoggedIn, response: ResponseTemplate) {
    Mock::given(method("GET"))
        .and(path_regex(r"^/_matrix/client/v3/rooms/.*/event/.*$"))
        .respond_with(response)
        .with_priority(1)
        .mount(account.server.server())
        .await;
}

fn message(body: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "type": "m.room.message",
        "event_id": EVENT,
        "sender": ALICE,
        "origin_server_ts": 1,
        "content": { "msgtype": "m.text", "body": body }
    }))
}

fn deleted() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "type": "m.room.message",
        "event_id": EVENT,
        "sender": ALICE,
        "origin_server_ts": 1,
        "content": {},
        "unsigned": { "redacted_because": { "type": "m.room.redaction" } }
    }))
}

/// An account in the room, with the feature on.
async fn ready() -> LoggedIn {
    let mut account = logged_in().await;
    let client = account.ctx.client().unwrap();
    account
        .server
        .sync_joined_room(&client, room_id!("!room:localhost"))
        .await;
    account.pushed(|event| is_push(event, 0)).await;
    account.turn_on(FeatureId::MessageReminders).await;
    account
}

fn owner(account: &LoggedIn) -> String {
    features::logged_in_user(&account.ctx).unwrap()
}

/// Sets the reminder of the message an hour from now, and returns its time.
async fn set_in_an_hour(account: &mut LoggedIn) -> u64 {
    let due_ms = now_millis_u64() + HOUR_MS;
    let answer = account
        .send(|request| MessageRemindersCmd::Set {
            request,
            room: room(),
            event: event(),
            due_ms,
        })
        .await;
    assert_eq!(list_of(answer)[0].due_ms, due_ms);
    due_ms
}

async fn pass_at(account: &LoggedIn, now_ms: u64) -> Option<Duration> {
    pass(
        &account.handler.state,
        &account.ctx,
        &owner(account),
        now_ms,
    )
    .await
    .unwrap()
}

/// The `Due` events sent since `events` was subscribed.
fn dues(events: &mut broadcast::Receiver<Event>) -> Vec<(Reminder, bool)> {
    let mut found = Vec::new();
    while let Ok(event) = events.try_recv() {
        if let Some(MessageRemindersEvt::Due {
            reminder, missed, ..
        }) = mod_event(&event)
        {
            found.push((reminder.clone(), *missed));
        }
    }
    found
}

fn text(text: &str) -> Option<ReminderText> {
    Some(ReminderText(text.to_owned()))
}

#[tokio::test]
async fn set_stores_the_message_and_fires_once_at_its_time() {
    let mut account = ready().await;
    serve(&account, message("see\nyou  there")).await;
    let due_ms = set_in_an_hour(&mut account).await;
    let mut events = account.ctx.subscribe_events();

    assert_eq!(
        pass_at(&account, due_ms - 1_000).await,
        Some(Duration::from_secs(1))
    );
    assert!(dues(&mut events).is_empty(), "not due yet");

    assert_eq!(pass_at(&account, due_ms).await, None);
    let fired = dues(&mut events);
    assert_eq!(fired.len(), 1);
    assert_eq!(fired[0].0.preview, text("see you there"));
    assert_eq!(fired[0].0.sender_name.0, ALICE);
    assert!(!fired[0].1, "on time");

    pass_at(&account, due_ms + 60_000).await;
    assert!(dues(&mut events).is_empty(), "never twice");
}

#[tokio::test]
async fn two_passes_at_once_fire_one_notification() {
    let mut account = ready().await;
    serve(&account, message("hi")).await;
    let due_ms = set_in_an_hour(&mut account).await;
    let mut events = account.ctx.subscribe_events();

    tokio::join!(pass_at(&account, due_ms), pass_at(&account, due_ms));

    assert_eq!(dues(&mut events).len(), 1);
}

#[tokio::test]
async fn an_aborted_pass_never_loses_or_repeats_the_notification() {
    let mut account = ready().await;
    serve(&account, message("hi")).await;
    let due_ms = set_in_an_hour(&mut account).await;
    let mut events = account.ctx.subscribe_events();
    // Aborted at various points, as a login or a change of the list does, then run to the end.
    for delay in [0, 1, 3, 8, 20] {
        let (state, ctx) = (Arc::clone(&account.handler.state), account.ctx.clone());
        let owner = owner(&account);
        let task = tokio::spawn(async move { pass(&state, &ctx, &owner, due_ms).await.is_ok() });
        tokio::time::sleep(Duration::from_millis(delay)).await;
        task.abort();
        let _ = task.await;
    }
    pass_at(&account, due_ms).await;
    // A claim made by an aborted pass may still be on its thread: the lock waits for it.
    let _order = account
        .handler
        .state
        .mods
        .message_reminders
        .order
        .lock()
        .await;
    assert_eq!(dues(&mut events).len(), 1);
}

#[tokio::test]
async fn overdue_reminder_fires_at_the_next_login_as_missed_and_only_then() {
    let mut account = ready().await;
    serve(&account, message("hi")).await;
    set_in_an_hour(&mut account).await;
    let past = now_millis_u64() - HOUR_MS;
    account
        .store()
        .await
        .with_conn(|conn| {
            conn.execute(
                "UPDATE mod_message_reminders_items SET due_ms = ?1",
                params![to_column(past)],
            )
        })
        .unwrap();
    account.log_out();
    account.pushed(|event| is_push(event, 0)).await;

    account.log_in().await;
    let due = account
        .pushed(|event| matches!(mod_event(event), Some(MessageRemindersEvt::Due { .. })))
        .await;
    let Some(MessageRemindersEvt::Due { missed: true, .. }) = mod_event(&due) else {
        panic!("a late reminder is a missed one: {due:?}");
    };

    // The next start finds it fired, and keeps it in the list.
    account.log_out();
    account.pushed(|event| is_push(event, 0)).await;
    let mut events = account.ctx.subscribe_events();
    account.log_in().await;
    account.pushed(|event| is_push(event, 1)).await;
    assert_eq!(pass_at(&account, now_millis_u64()).await, None);
    assert!(dues(&mut events).is_empty());
}

#[tokio::test]
async fn nothing_fires_once_the_account_is_gone() {
    let mut account = ready().await;
    serve(&account, message("hi")).await;
    let due_ms = set_in_an_hour(&mut account).await;
    let owner = owner(&account);
    let mut events = account.ctx.subscribe_events();
    account.log_out();

    let left = pass(&account.handler.state, &account.ctx, &owner, due_ms).await;

    assert!(matches!(left, Ok(None)));
    assert!(dues(&mut events).is_empty());
}

#[tokio::test]
async fn feature_off_keeps_the_reminders_and_fires_nothing() {
    let mut account = ready().await;
    serve(&account, message("hi")).await;
    let due_ms = set_in_an_hour(&mut account).await;
    let store = account.store().await;
    store
        .set_feature(FeatureId::MessageReminders, false)
        .unwrap();
    let mut events = account.ctx.subscribe_events();

    assert_eq!(pass_at(&account, due_ms).await, None);
    assert!(dues(&mut events).is_empty());
    let refused = account
        .send(|request| MessageRemindersCmd::Set {
            request,
            room: room(),
            event: event(),
            due_ms,
        })
        .await;
    assert!(matches!(refused, Event::Error { .. }));

    store
        .set_feature(FeatureId::MessageReminders, true)
        .unwrap();
    pass_at(&account, due_ms + HOUR_MS).await;
    let fired = dues(&mut events);
    assert_eq!(fired.len(), 1);
    assert!(fired[0].1, "late: it is a missed one");
}

#[tokio::test]
async fn deleted_message_is_shown_without_its_text() {
    let mut account = ready().await;
    // The message is readable when the reminder is set, and deleted when it is due.
    Mock::given(method("GET"))
        .and(path_regex(r"^/_matrix/client/v3/rooms/.*/event/.*$"))
        .respond_with(message("secret"))
        .with_priority(2)
        .mount(account.server.server())
        .await;
    let due_ms = set_in_an_hour(&mut account).await;
    let stored = listed(&*account.store().await).unwrap();
    assert_eq!(stored[0].preview, text("secret"));
    serve(&account, deleted()).await;
    let mut events = account.ctx.subscribe_events();

    pass_at(&account, due_ms).await;

    let fired = dues(&mut events);
    assert_eq!(fired[0].0.preview, None);
    assert!(fired[0].0.gone);
    let stored = listed(&*account.store().await).unwrap();
    assert_eq!(stored[0].preview, None, "nor kept in the store");
}

#[tokio::test]
async fn unreachable_message_is_shown_without_the_stored_text() {
    let mut account = ready().await;
    Mock::given(method("GET"))
        .and(path_regex(r"^/_matrix/client/v3/rooms/.*/event/.*$"))
        .respond_with(message("maybe deleted since"))
        .with_priority(2)
        .mount(account.server.server())
        .await;
    let due_ms = set_in_an_hour(&mut account).await;
    serve(&account, ResponseTemplate::new(502)).await;
    let mut events = account.ctx.subscribe_events();

    pass_at(&account, due_ms).await;

    let fired = dues(&mut events);
    assert_eq!(fired.len(), 1, "it fires anyway");
    assert_eq!(fired[0].0.preview, None);
    assert!(!fired[0].0.gone);
}

#[tokio::test]
async fn sync_deletion_and_edit_change_the_list() {
    let mut account = ready().await;
    serve(&account, message("first")).await;
    set_in_an_hour(&mut account).await;
    let own = UserId::from(owner(&account).as_str());
    let edit = |sender: &str, body: &str| Tap::Message {
        account: own.clone(),
        room: room(),
        event: EventId::from("$edit:localhost"),
        sender: UserId::from(sender),
        body: body.to_owned(),
        formatted_body: None,
        replaces: Some(event()),
        timestamp_ms: 2,
    };
    account
        .ctx
        .publish_tap(edit("@mallory:localhost", "forged"));
    account.ctx.publish_tap(edit(ALICE, "second"));
    let pushed = account.pushed(|event| is_push(event, 1)).await;
    assert_eq!(list_of(pushed)[0].preview, text("second"));

    account.ctx.publish_tap(Tap::Redaction {
        account: own.clone(),
        room: room(),
        redacts: event(),
        by: UserId::from(ALICE),
    });
    let pushed = account.pushed(|event| is_push(event, 1)).await;
    let list = list_of(pushed);
    assert_eq!(list[0].preview, None);
    assert!(list[0].gone);
}

#[tokio::test]
async fn deletion_that_comes_during_a_look_wins_over_it() {
    let mut account = ready().await;
    serve(&account, message("secret")).await;
    set_in_an_hour(&mut account).await;
    let store = account.store().await;
    let old = Look::Found {
        sender: ALICE.to_owned(),
        sender_name: ALICE.to_owned(),
        preview: Some("secret".to_owned()),
    };
    let stored = store
        .with_conn(|conn| {
            // The look starts, the sync brings the deletion, then the look ends.
            let before = one_on(conn, &room(), &event())?.unwrap();
            forget_text(conn, &room(), &event())?;
            store_look(conn, &room(), &event(), &old, before.rev)?;
            Ok(one_on(conn, &room(), &event())?.unwrap())
        })
        .unwrap();
    assert!(stored.gone && stored.preview.is_none());
}

#[tokio::test]
async fn setting_again_moves_the_reminder_and_wakes_a_fired_one() {
    let mut account = ready().await;
    serve(&account, message("hi")).await;
    let due_ms = set_in_an_hour(&mut account).await;
    pass_at(&account, due_ms).await;
    assert!(
        listed(&*account.store().await).unwrap()[0]
            .fired_ms
            .is_some()
    );

    set_in_an_hour(&mut account).await;

    let list = listed(&*account.store().await).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].fired_ms, None);
}

#[tokio::test]
async fn opened_removes_only_a_reminder_that_fired() {
    let mut account = ready().await;
    serve(&account, message("hi")).await;
    let due_ms = set_in_an_hour(&mut account).await;
    let opened = |request| MessageRemindersCmd::Opened {
        request,
        room: room(),
        event: event(),
    };
    assert_eq!(list_of(account.send(opened).await).len(), 1);
    pass_at(&account, due_ms).await;
    assert!(list_of(account.send(opened).await).is_empty());
}

#[tokio::test]
async fn past_time_is_refused() {
    let mut account = ready().await;
    let answer = account
        .send(|request| MessageRemindersCmd::Set {
            request,
            room: room(),
            event: event(),
            due_ms: now_millis_u64() - 1,
        })
        .await;
    assert!(matches!(answer, Event::Error { .. }));
    assert!(listed(&*account.store().await).unwrap().is_empty());
}

#[tokio::test]
async fn settings_are_pushed_at_login_and_reset_at_logout() {
    let defaults = settings_event(None, MessageRemindersSettings::default());
    let changed = MessageRemindersSettings {
        notify_open_room: false,
    };
    let mut account = logged_in().await;
    account.pushed(|event| *event == defaults).await;
    let settings = changed.clone();
    account
        .send(|request| MessageRemindersCmd::SetSettings { request, settings })
        .await;
    account.log_out();
    account.pushed(|event| *event == defaults).await;
    account.log_in().await;
    let stored = settings_event(None, changed);
    account.pushed(|event| *event == stored).await;
}

#[test]
fn waits_are_capped_so_a_resume_or_a_new_clock_is_seen_soon() {
    let row = |due_ms| Stored {
        room: room(),
        event: event(),
        room_name: String::new(),
        sender: String::new(),
        sender_name: String::new(),
        preview: None,
        gone: false,
        due_ms,
        fired_ms: None,
        rev: 0,
    };
    assert_eq!(next_wait(&[], 0), None);
    assert_eq!(
        next_wait(&[row(HOUR_MS), row(5_000)], 0),
        Some(Duration::from_secs(5))
    );
    assert_eq!(next_wait(&[row(HOUR_MS)], 0), Some(MAX_WAIT));
}

#[test]
fn previews_are_one_short_line_and_blank_text_gives_none() {
    assert_eq!(one_line(" a\n\n b "), Some("a b".to_owned()));
    assert_eq!(one_line(" \n "), None);
    let long = one_line(&"é".repeat(500)).unwrap();
    assert_eq!(long.chars().count(), PREVIEW_CHARS + 1);
    assert!(long.ends_with('…'));
}

#[test]
fn debug_hides_the_texts() {
    let shown = format!(
        "{:?}",
        Reminder {
            room: room(),
            event: event(),
            room_name: ReminderText("Secret room".to_owned()),
            sender_name: ReminderText("Secret person".to_owned()),
            preview: text("Secret text"),
            gone: false,
            due_ms: 1,
            fired_ms: None,
        }
    );
    assert!(!shown.contains("Secret"), "{shown}");
}
