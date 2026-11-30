use std::path::Path;
use std::time::Duration;

use matrix_sdk::test_utils::mocks::MatrixMockServer;
use tokio::sync::broadcast;

use super::*;
use crate::api::{ErrorKind, ExtrasCmd};
use crate::ctx::AreaHandler;
use crate::extras::ExtrasHandler;
use crate::test_util::{self, await_event};

const KEY: &str = "correct-horse-battery";
const ROOM: &str = "!room:example.org";
const SENDER: &str = "@alice:example.org";
/// The account the taps of these tests are seen on.
const OWNER: &str = "@owner:example.org";
/// The clock of the tests: 100 days after the epoch.
const NOW: u64 = 100 * DAY_MS;

/// A store in `dir` with the MessageSubscriptions feature on.
fn store(dir: &Path) -> ExtrasStore {
    let store = ExtrasStore::open(&dir.join("extras.sqlite"), KEY).unwrap();
    store
        .set_feature(FeatureId::MessageSubscriptions, true)
        .unwrap();
    store
}

fn room() -> RoomId {
    RoomId::from(ROOM)
}

fn message(event: &str, body: &str, ts: u64) -> Tap {
    Tap::Message {
        account: UserId::from(OWNER),
        room: room(),
        event: EventId::from(event),
        sender: UserId::from(SENDER),
        body: body.to_owned(),
        formatted_body: None,
        replaces: None,
        timestamp_ms: ts,
    }
}

fn edit(event: &str, original: &str, body: &str, ts: u64) -> Tap {
    Tap::Message {
        account: UserId::from(OWNER),
        room: room(),
        event: EventId::from(event),
        sender: UserId::from(SENDER),
        body: body.to_owned(),
        formatted_body: None,
        replaces: Some(EventId::from(original)),
        timestamp_ms: ts,
    }
}

fn redaction(event: &str) -> Tap {
    Tap::Redaction {
        account: UserId::from(OWNER),
        room: room(),
        redacts: EventId::from(event),
        by: UserId::from(SENDER),
    }
}

/// Applies taps as the live path does: ordered, with the originals of the batch known.
fn apply_at(store: &ExtrasStore, taps: &[Tap], arrival: Arrival) -> Result<bool, ExtrasError> {
    let taps = ordered(taps.to_vec());
    let known = batch_known(&taps);
    store.with_transaction(|tx| apply_on(tx, &taps, &known, arrival))
}

/// Applies live taps at `NOW`.
fn apply(store: &ExtrasStore, taps: &[Tap]) -> Result<bool, ExtrasError> {
    apply_at(store, taps, Arrival::Live(NOW))
}

/// Applies taps with the given originals known (as if read from the event cache).
fn apply_known(store: &ExtrasStore, taps: &[Tap], known: &Known) -> Result<bool, ExtrasError> {
    store.with_transaction(|tx| apply_on(tx, taps, known, Arrival::Live(NOW)))
}

/// The original `event` of the test room, sent by SENDER at `NOW` with `body`, as the event
/// cache would give it.
fn cached(event: &str, body: &str) -> Known {
    HashMap::from([(
        key(ROOM, event),
        Original {
            sender: UserId::from(SENDER),
            ts: NOW,
            body: body.to_owned(),
        },
    )])
}

/// Subscribes `word` in the test room. Returns whether it was added.
fn subscribe(store: &ExtrasStore, word: &str, days: u32) -> bool {
    add_in(store, &room(), word, days, NOW).unwrap()
}

fn list(store: &ExtrasStore, now: u64) -> Vec<Subscription> {
    store.with_conn(|conn| snapshot_on(conn, now)).unwrap()
}

fn id_of(store: &ExtrasStore, word: &str) -> u64 {
    list(store, NOW)
        .into_iter()
        .find(|subscription| subscription.word.0 == word)
        .unwrap()
        .id
}

#[test]
fn body_matches_port_of_test_js() {
    assert!(body_matches("hello world", "world"));
    assert!(body_matches("Hello World", "world"));
    assert!(body_matches("notidoc is here", "notidoc"));
    assert!(body_matches("minutier", "minutier"));
    assert!(!body_matches("nothing here", "notidoc"));
    assert!(!body_matches("", "notidoc"));
    assert!(!body_matches("text", ""));
}

#[test]
fn body_matches_lowercases_both_sides_with_unicode() {
    assert!(body_matches("ÉCOLE du soir", "école"));
    assert!(body_matches("école du soir", "ÉCOLE"));
}

#[test]
fn fold_is_context_free_for_greek_sigma() {
    // The final sigma is not special: "ΑΣ" folds to the sigma of "ΑΣΤΟ" wherever it stands.
    assert!(body_matches("ΑΣΤΟ", "ΑΣ"));
    assert!(body_matches("ΑΣΤΟ", "αστο"));
    assert_eq!(word_key("ΑΣ"), "ασ");
}

#[test]
fn fold_lowercases_dotted_capital_i_to_i_and_combining_dot() {
    assert!(body_matches("İstanbul", "İ"));
    assert_eq!(word_key("İ"), word_key("i\u{307}"));
    assert!(!body_matches("istanbul", "İst"));
}

#[test]
fn checked_word_trims_and_keeps_the_case() {
    assert_eq!(checked_word("  Notidoc  ").unwrap(), "Notidoc");
}

#[test]
fn checked_word_rejects_blank_words() {
    assert!(matches!(
        checked_word("   "),
        Err(ExtrasError::InvalidSubscription("the word is empty"))
    ));
}

#[test]
fn checked_word_limits_the_length_in_characters() {
    let hundred = "é".repeat(100);
    assert_eq!(checked_word(&hundred).unwrap(), hundred);
    let too_long = "é".repeat(101);
    assert!(matches!(
        checked_word(&too_long),
        Err(ExtrasError::InvalidSubscription(_))
    ));
}

#[test]
fn adding_the_same_word_of_a_room_twice_keeps_one() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());

    assert!(subscribe(&store, "Notidoc", 7));
    assert!(!subscribe(&store, "notidoc ", 30));

    let subscriptions = list(&store, NOW);
    assert_eq!(subscriptions.len(), 1);
    assert_eq!(subscriptions[0].word.0, "Notidoc");
    assert_eq!(subscriptions[0].days, 7);
}

#[test]
fn add_with_the_feature_off_is_feature_off_and_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();

    assert!(matches!(
        add_in(&store, &room(), "notidoc", 7, NOW),
        Err(ExtrasError::FeatureOff)
    ));

    assert!(list(&store, NOW).is_empty());
    store
        .set_feature(FeatureId::MessageSubscriptions, true)
        .unwrap();
    assert!(list(&store, NOW).is_empty());
}

#[test]
fn remove_deletes_the_subscription_and_its_matches() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    subscribe(&store, "notidoc", 0);
    apply(&store, &[message("$a", "notidoc", NOW)]).unwrap();
    let id = id_of(&store, "notidoc");

    assert!(remove_in(&store, id).unwrap());

    assert!(list(&store, NOW).is_empty());
    assert!(matches_in(&store, id, NOW).is_err());
    let orphans: i64 = store
        .with_conn(|conn| {
            conn.query_row("SELECT COUNT(*) FROM subscription_matches", [], |row| {
                row.get(0)
            })
        })
        .unwrap();
    assert_eq!(orphans, 0);
}

#[test]
fn remove_of_an_unknown_id_is_not_found() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());

    assert!(!remove_in(&store, 42).unwrap());
    assert_eq!(
        matches_in(&store, 42, NOW).unwrap_err().kind(),
        ErrorKind::NotFound
    );
}

#[test]
fn live_message_with_the_word_is_matched() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    subscribe(&store, "notidoc", 0);

    let changed = apply(&store, &[message("$a", "a Notidoc here", NOW)]).unwrap();

    assert!(changed);
    let id = id_of(&store, "notidoc");
    let matches = matches_in(&store, id, NOW).unwrap();
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].event, EventId::from("$a"));
    assert_eq!(matches[0].body, "a Notidoc here");
}

#[test]
fn message_without_the_word_is_not_matched() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    subscribe(&store, "notidoc", 0);

    let changed = apply(&store, &[message("$a", "nothing here", NOW)]).unwrap();

    assert!(!changed);
    let id = id_of(&store, "notidoc");
    assert!(matches_in(&store, id, NOW).unwrap().is_empty());
}

#[test]
fn edit_rematches_under_the_original_event_id_with_the_original_time() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    subscribe(&store, "notidoc", 0);

    // The original did not match; the edit does, and its match keeps the original's time.
    let changed = apply(
        &store,
        &[
            message("$a", "nothing", NOW),
            edit("$e", "$a", "now notidoc", NOW + 1),
        ],
    )
    .unwrap();

    assert!(changed);
    let id = id_of(&store, "notidoc");
    let matches = matches_in(&store, id, NOW + 1).unwrap();
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].event, EventId::from("$a"));
    assert_eq!(matches[0].body, "now notidoc");
    assert_eq!(matches[0].timestamp_ms, NOW);
}

#[test]
fn edit_of_a_match_keeps_its_original_time() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    subscribe(&store, "notidoc", 0);
    apply(&store, &[message("$a", "notidoc", NOW)]).unwrap();

    apply(&store, &[edit("$e", "$a", "notidoc, edited", NOW + 5)]).unwrap();

    let id = id_of(&store, "notidoc");
    let matches = matches_in(&store, id, NOW + 5).unwrap();
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].body, "notidoc, edited");
    assert_eq!(matches[0].timestamp_ms, NOW);
}

#[test]
fn edit_of_an_uncached_original_is_ignored() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    subscribe(&store, "notidoc", 0);

    // The original is neither a match nor in the batch nor in the cache: the edit counts for nothing.
    let changed = apply(&store, &[edit("$e", "$a", "notidoc", NOW + 1)]).unwrap();

    assert!(!changed);
    let id = id_of(&store, "notidoc");
    assert!(matches_in(&store, id, NOW + 1).unwrap().is_empty());
}

#[test]
fn edit_that_stops_matching_removes_the_match() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    subscribe(&store, "notidoc", 0);
    apply(&store, &[message("$a", "notidoc", NOW)]).unwrap();

    let changed = apply(&store, &[edit("$e", "$a", "gone", NOW + 1)]).unwrap();

    assert!(changed);
    let id = id_of(&store, "notidoc");
    assert!(matches_in(&store, id, NOW + 1).unwrap().is_empty());
}

#[test]
fn edit_from_another_sender_is_ignored_and_the_body_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    subscribe(&store, "notidoc", 0);
    apply(&store, &[message("$a", "notidoc", NOW)]).unwrap();
    let forged = Tap::Message {
        account: UserId::from(OWNER),
        room: room(),
        event: EventId::from("$e"),
        sender: UserId::from("@mallory:example.org"),
        body: "gone".to_owned(),
        formatted_body: None,
        replaces: Some(EventId::from("$a")),
        timestamp_ms: NOW + 1,
    };

    let changed = apply(&store, &[forged]).unwrap();

    assert!(!changed);
    let id = id_of(&store, "notidoc");
    let matches = matches_in(&store, id, NOW + 1).unwrap();
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].body, "notidoc");
    assert_eq!(matches[0].sender.as_str(), SENDER);
    assert_eq!(matches[0].timestamp_ms, NOW);
}

#[test]
fn redaction_removes_the_match() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    subscribe(&store, "notidoc", 0);
    apply(&store, &[message("$a", "notidoc", NOW)]).unwrap();

    let changed = apply(&store, &[redaction("$a")]).unwrap();

    assert!(changed);
    let id = id_of(&store, "notidoc");
    assert!(matches_in(&store, id, NOW).unwrap().is_empty());
}

#[test]
fn redacting_an_edit_puts_back_the_original_text() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    subscribe(&store, "notidoc", 0);
    apply(&store, &[message("$a", "notidoc one", NOW)]).unwrap();
    apply(&store, &[edit("$e", "$a", "notidoc two", NOW + 1)]).unwrap();

    let changed = apply_known(&store, &[redaction("$e")], &cached("$a", "notidoc one")).unwrap();

    assert!(changed);
    let id = id_of(&store, "notidoc");
    let matches = matches_in(&store, id, NOW + 1).unwrap();
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].body, "notidoc one");
    assert_eq!(matches[0].timestamp_ms, NOW);
}

#[test]
fn redacting_an_edit_removes_the_match_when_the_original_no_longer_matches() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    subscribe(&store, "notidoc", 0);
    apply(&store, &[message("$a", "notidoc one", NOW)]).unwrap();
    apply(&store, &[edit("$e", "$a", "notidoc two", NOW + 1)]).unwrap();

    apply_known(&store, &[redaction("$e")], &cached("$a", "nothing here")).unwrap();

    let id = id_of(&store, "notidoc");
    assert!(matches_in(&store, id, NOW + 1).unwrap().is_empty());
}

#[test]
fn redacting_an_edit_removes_the_match_when_the_original_is_not_cached() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    subscribe(&store, "notidoc", 0);
    apply(&store, &[message("$a", "notidoc one", NOW)]).unwrap();
    apply(&store, &[edit("$e", "$a", "notidoc two", NOW + 1)]).unwrap();

    apply_known(&store, &[redaction("$e")], &Known::new()).unwrap();

    let id = id_of(&store, "notidoc");
    assert!(matches_in(&store, id, NOW + 1).unwrap().is_empty());
}

#[test]
fn taps_of_another_account_are_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    subscribe(&store, "notidoc", 0);
    let other = Tap::Message {
        account: UserId::from("@other:example.org"),
        room: room(),
        event: EventId::from("$a"),
        sender: UserId::from(SENDER),
        body: "notidoc".to_owned(),
        formatted_body: None,
        replaces: None,
        timestamp_ms: NOW,
    };

    let kept = owned_by(vec![other], OWNER);
    let changed = apply(&store, &kept).unwrap();

    assert!(!changed);
    let id = id_of(&store, "notidoc");
    assert!(matches_in(&store, id, NOW).unwrap().is_empty());
}

#[test]
fn feature_off_matches_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    subscribe(&store, "notidoc", 0);
    store
        .set_feature(FeatureId::MessageSubscriptions, false)
        .unwrap();

    let changed = apply(&store, &[message("$a", "notidoc", NOW)]).unwrap();

    assert!(!changed);
    assert!(list(&store, NOW).is_empty());
    store
        .set_feature(FeatureId::MessageSubscriptions, true)
        .unwrap();
    let id = id_of(&store, "notidoc");
    assert!(matches_in(&store, id, NOW).unwrap().is_empty());
}

#[test]
fn window_filters_old_matches_and_zero_days_has_no_limit() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    subscribe(&store, "alpha", 7);
    subscribe(&store, "beta", 0);
    let old = NOW - 10 * DAY_MS;

    apply(&store, &[message("$a", "alpha beta", old)]).unwrap();

    let subscriptions = list(&store, NOW);
    let alpha = subscriptions.iter().find(|s| s.word.0 == "alpha").unwrap();
    let beta = subscriptions.iter().find(|s| s.word.0 == "beta").unwrap();
    assert_eq!(alpha.total, 0);
    assert_eq!(beta.total, 1);
    assert!(matches_in(&store, alpha.id, NOW).unwrap().is_empty());
    assert_eq!(matches_in(&store, beta.id, NOW).unwrap().len(), 1);
}

#[test]
fn window_start_is_zero_without_days() {
    assert_eq!(window_start(0, NOW), 0);
    assert_eq!(window_start(7, NOW), NOW - 7 * DAY_MS);
    assert_eq!(window_start(7, 1), 0);
}

#[test]
fn keeps_the_500_newest_matches() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    subscribe(&store, "notidoc", 0);
    for i in 1..=510_u64 {
        apply(&store, &[message(&format!("$e{i}"), "notidoc", i)]).unwrap();
    }

    let id = id_of(&store, "notidoc");
    let matches = matches_in(&store, id, NOW).unwrap();
    assert_eq!(matches.len(), 500);
    assert_eq!(matches[0].timestamp_ms, 510);
    assert_eq!(matches[499].timestamp_ms, 11);
}

#[test]
fn body_is_cut_to_2000_characters() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    subscribe(&store, "notidoc", 0);
    let body = format!("notidoc{}", "é".repeat(2500));

    apply(&store, &[message("$a", &body, NOW)]).unwrap();

    let id = id_of(&store, "notidoc");
    let matches = matches_in(&store, id, NOW).unwrap();
    assert_eq!(matches[0].body.chars().count(), 2000);
    assert!(matches[0].body.starts_with("notidoc"));
}

#[test]
fn new_counts_follow_the_arrival_not_the_event_time() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    subscribe(&store, "notidoc", 0);
    apply_at(
        &store,
        &[message("$a", "notidoc", 1000)],
        Arrival::Live(1000),
    )
    .unwrap();
    apply_at(
        &store,
        &[message("$b", "notidoc", 2000)],
        Arrival::Live(2000),
    )
    .unwrap();
    let id = id_of(&store, "notidoc");
    let before = list(&store, NOW).remove(0);
    assert_eq!((before.total, before.new), (2, 2));

    assert!(mark_seen_in(&store, id, 1500).unwrap());
    let marked = list(&store, NOW).remove(0);
    assert_eq!((marked.total, marked.new), (2, 1));

    // A backfilled message arrives now, but it counts with its own time: not new.
    apply_at(&store, &[message("$c", "notidoc", 500)], Arrival::Backfill).unwrap();
    // A live message after the mark is new.
    apply_at(
        &store,
        &[message("$d", "notidoc", 3000)],
        Arrival::Live(3000),
    )
    .unwrap();
    let later = list(&store, NOW).remove(0);
    assert_eq!((later.total, later.new), (4, 2));
}

#[test]
fn ordered_puts_originals_before_edits_and_redactions() {
    let original = message("$a", "notidoc", 1);
    let replacement = edit("$e", "$a", "gone", 2);
    let removal = redaction("$a");

    let sorted = ordered(vec![removal.clone(), replacement.clone(), original.clone()]);

    assert_eq!(sorted, vec![original, replacement, removal]);
}

#[test]
fn ordered_sorts_edits_by_timestamp_then_event_id() {
    let original = message("$x", "notidoc", 1);
    let late = edit("$b", "$x", "late", 5);
    let early = edit("$c", "$x", "early", 4);
    let tie = edit("$a", "$x", "tie", 5);

    let sorted = ordered(vec![
        late.clone(),
        tie.clone(),
        early.clone(),
        original.clone(),
    ]);

    assert_eq!(sorted, vec![original, early, tie, late]);
}

#[test]
fn one_per_event_keeps_one_copy_and_drops_what_an_edit_replaces() {
    let original = message("$a", "old", 1);
    let replacement = edit("$e", "$a", "new", 2);
    let twin = message("$b", "other", 3);

    let kept = one_per_event(vec![
        original.clone(),
        replacement.clone(),
        original,
        twin.clone(),
        twin.clone(),
    ]);

    assert_eq!(kept, vec![replacement, twin]);
}

#[test]
fn runner_merges_requests_into_one_pending_pass() {
    let runner = Runner::default();

    let cancel = runner.request("@a:example.org").unwrap();
    assert!(runner.request("@a:example.org").is_none());
    assert!(runner.request("@a:example.org").is_none());

    assert!(
        runner.finish(&cancel),
        "the merged requests make one more pass"
    );
    assert!(!runner.finish(&cancel), "no request is pending any more");
    assert!(
        runner.request("@a:example.org").is_some(),
        "a new run can start"
    );
}

#[test]
fn runner_cancel_stops_the_run_and_a_new_account_replaces_it() {
    let runner = Runner::default();
    let first = runner.request("@a:example.org").unwrap();

    let second = runner.request("@b:example.org").unwrap();
    assert!(
        first.load(Ordering::SeqCst),
        "the run of the other account is cancelled"
    );
    assert!(!runner.finish(&first), "the cancelled run ends");
    assert!(!second.load(Ordering::SeqCst));

    runner.cancel();
    assert!(second.load(Ordering::SeqCst));
    assert!(!runner.finish(&second));
    assert!(runner.request("@b:example.org").is_some());
}

#[cfg(feature = "search-index")]
#[test]
fn phrase_quotes_and_escapes_the_word() {
    assert_eq!(phrase_of("notidoc").as_deref(), Some("\"notidoc\""));
    assert_eq!(phrase_of(r#"a"b\c"#).as_deref(), Some(r#""a\"b\\c""#));
    assert_eq!(phrase_of("!!!"), None);
}

async fn logged_in(
    dir: &Path,
) -> (
    ExtrasHandler,
    CoreCtx,
    broadcast::Receiver<Event>,
    MatrixMockServer,
) {
    let server = MatrixMockServer::new().await;
    let (events, rx) = broadcast::channel(256);
    let ctx = CoreCtx::new(test_util::test_config(dir), events);
    let handler = ExtrasHandler::default();
    handler.start(&ctx);
    ctx.set_client(Some(server.client_builder().build().await));
    (handler, ctx, rx, server)
}

#[tokio::test]
async fn login_pushes_the_list_and_logout_empties_it() {
    let dir = tempfile::tempdir().unwrap();
    let server = MatrixMockServer::new().await;
    let (events, mut rx) = broadcast::channel(256);
    let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
    let handler = ExtrasHandler::default();
    handler.start(&ctx);

    ctx.set_client(Some(server.client_builder().build().await));
    crate::extras::features::warm_account_store(&handler.state, &ctx).await;
    let pushed = await_event(&mut rx, Duration::from_secs(5), |evt| {
        matches!(
            evt,
            Event::Extras(ExtrasEvt::Subscriptions { request: None, .. })
        )
    })
    .await;
    assert!(pushed.is_some(), "no login push");

    ctx.set_client(None);
    let cleared = await_event(&mut rx, Duration::from_secs(5), |evt| {
        matches!(
            evt,
            Event::Extras(ExtrasEvt::Subscriptions { request: None, subscriptions })
                if subscriptions.is_empty()
        )
    })
    .await;
    assert!(cleared.is_some(), "no logout push");
}

#[tokio::test]
async fn add_to_a_room_that_is_not_joined_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let (handler, ctx, mut rx, _server) = logged_in(dir.path()).await;
    let request = RequestId::next();

    handler
        .handle(
            ExtrasCmd::AddSubscription {
                request,
                room: RoomId::from("!nope:localhost"),
                word: SubscriptionWord("notidoc".to_owned()),
                days: 7,
            },
            &ctx,
        )
        .await;

    let answer = await_event(
        &mut rx,
        Duration::from_secs(5),
        move |evt| matches!(evt, Event::Error { request: Some(r), .. } if *r == request),
    )
    .await;
    match answer {
        Some(Event::Error { kind, .. }) => {
            assert!(matches!(kind, ErrorKind::Other(_)), "{kind:?}");
        }
        other => panic!("expected an error, got {other:?}"),
    }
}

#[tokio::test]
async fn add_to_a_joined_room_answers_the_list() {
    let dir = tempfile::tempdir().unwrap();
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let sdk_room = matrix_sdk::ruma::RoomId::parse("!a:localhost").unwrap();
    server.sync_joined_room(&client, &sdk_room).await;
    let (events, mut rx) = broadcast::channel(256);
    let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
    let handler = ExtrasHandler::default();
    ctx.set_client(Some(client));
    handler
        .handle(
            ExtrasCmd::SetFeature {
                request: RequestId::next(),
                feature: FeatureId::MessageSubscriptions,
                enabled: true,
            },
            &ctx,
        )
        .await;
    let request = RequestId::next();

    handler
        .handle(
            ExtrasCmd::AddSubscription {
                request,
                room: RoomId::from("!a:localhost"),
                word: SubscriptionWord(" notidoc ".to_owned()),
                days: 7,
            },
            &ctx,
        )
        .await;

    let answer = await_event(&mut rx, Duration::from_secs(5), move |evt| {
        matches!(
            evt,
            Event::Extras(ExtrasEvt::Subscriptions { request: Some(r), .. }) if *r == request
        )
    })
    .await;
    match answer {
        Some(Event::Extras(ExtrasEvt::Subscriptions { subscriptions, .. })) => {
            assert_eq!(subscriptions.len(), 1);
            assert_eq!(subscriptions[0].word.0, "notidoc");
            assert_eq!(subscriptions[0].days, 7);
        }
        other => panic!("expected the list, got {other:?}"),
    }
}
