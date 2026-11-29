//! The message logger (W10 mod 10.8): keeps the text of the `m.room.message` events seen in sync,
//! and when one is redacted, tells the UI the text it had so it can be shown instead of "Message
//! deleted". The feature is checked on every batch of taps, in the same blocking call that writes
//! them, so turning it off stops the logging at once. The handler in `mod.rs` only dispatches here.

use std::sync::Arc;

use matrix_sdk::Client;
use tokio::sync::broadcast::error::{RecvError, TryRecvError};
use tokio::sync::{broadcast, watch};

use crate::api::extras::{
    DeletedMessage, FeatureId, LOGGER_DEFAULT_BODY, LOGGER_DEFAULT_ENTRIES, LOGGER_LIMIT_MAX,
    LOGGER_LIMIT_MIN,
};
use crate::api::{Area, Event, EventId, ExtrasEvt, RequestId};
use crate::ctx::{CoreCtx, Tap};

use super::error::ExtrasError;
use super::features::{StoreState, blocking, lock, logged_in_user, open_for};
use super::status;
use super::store::{
    ExtrasStore, LoggedMessage, edit_logged_on, feature_on, limits_on, log_message_on,
    mark_deleted_on, trim_message_log_on,
};

/// Key of the task that follows the taps of the logged-in account.
const WATCH_TASK: &str = "extras-logger";

/// The limits of the message log: how many messages are kept, and how many characters of a body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Limits {
    /// The number of messages kept; the oldest are dropped past it.
    pub(super) max_entries: u32,
    /// The number of characters kept per body (text and HTML).
    pub(super) max_body: u32,
}

impl Limits {
    /// The limits when none were set (see the contract constants).
    pub(super) const DEFAULT: Self = Self {
        max_entries: LOGGER_DEFAULT_ENTRIES,
        max_body: LOGGER_DEFAULT_BODY,
    };

    /// Limits clamped to the allowed range (the contract constants `LOGGER_LIMIT_MIN` and
    /// `LOGGER_LIMIT_MAX`).
    pub(super) fn new(max_entries: u32, max_body: u32) -> Self {
        Self {
            max_entries: max_entries.clamp(LOGGER_LIMIT_MIN, LOGGER_LIMIT_MAX),
            max_body: max_body.clamp(LOGGER_LIMIT_MIN, LOGGER_LIMIT_MAX),
        }
    }
}

/// Starts the watcher: at each login it follows the taps of the new account, and at logout it
/// stops. The taps are subscribed here, before the task runs, so none published from now on is
/// missed.
pub(super) fn watch(state: &Arc<StoreState>, ctx: &CoreCtx) {
    let taps = ctx.taps();
    let task = tokio::spawn(run_watch(Arc::clone(state), ctx.clone(), taps));
    ctx.replace_task(WATCH_TASK, task.abort_handle());
}

/// Loops on login and logout. The taps are read while an account is logged in; the receiver is
/// the one subscribed by `watch`, so it holds the taps published before the login was seen.
async fn run_watch(state: Arc<StoreState>, ctx: CoreCtx, mut taps: broadcast::Receiver<Tap>) {
    let mut changes = ctx.client_changes();
    loop {
        let owner = changes
            .borrow_and_update()
            .as_ref()
            .and_then(|client| client.user_id().map(ToString::to_string));
        match owner {
            Some(owner) => follow(&state, &ctx, owner, &mut changes, &mut taps).await,
            None => {
                if changes.changed().await.is_err() {
                    return;
                }
            }
        }
    }
}

/// Logs the taps seen while `owner` is logged in, until the client changes again.
async fn follow(
    state: &Arc<StoreState>,
    ctx: &CoreCtx,
    owner: String,
    changes: &mut watch::Receiver<Option<Client>>,
    taps: &mut broadcast::Receiver<Tap>,
) {
    loop {
        tokio::select! {
            _ = changes.changed() => return,
            received = taps.recv() => match received {
                Ok(tap) => {
                    let batch = drain(tap, taps);
                    record(state, ctx, &owner, batch).await;
                }
                Err(RecvError::Lagged(missed)) => {
                    tracing::warn!(missed, "message logger lagged: some messages are not logged");
                }
                Err(RecvError::Closed) => return,
            }
        }
    }
}

/// The first tap and every tap already waiting behind it, so one batch is one blocking call.
pub(super) fn drain(first: Tap, taps: &mut broadcast::Receiver<Tap>) -> Vec<Tap> {
    let mut batch = vec![first];
    loop {
        match taps.try_recv() {
            Ok(tap) => batch.push(tap),
            Err(TryRecvError::Lagged(missed)) => {
                tracing::warn!(
                    missed,
                    "message logger lagged: some messages are not logged"
                );
            }
            Err(TryRecvError::Empty | TryRecvError::Closed) => return batch,
        }
    }
}

/// Writes a batch of taps to the store of `owner` and emits the messages it deleted. Nothing is
/// written or emitted once the logged-in account is no longer `owner`. The write and its emits
/// hold `StoreState::log_order`, so the events leave in the order the store changed.
async fn record(state: &Arc<StoreState>, ctx: &CoreCtx, owner: &str, taps: Vec<Tap>) {
    if logged_in_user(ctx).as_deref() != Some(owner) {
        return;
    }
    let taps = owned_by(taps, owner);
    let _order = state.log_order.lock().await;
    let store = match open_for(state, owner.to_owned(), ctx).await {
        Ok(store) => store,
        Err(err) => {
            tracing::warn!(error = %err, "message log unavailable");
            return;
        }
    };
    // The account may have changed during the open: nothing is written for the one that left.
    if logged_in_user(ctx).as_deref() != Some(owner) {
        return;
    }
    let deleted = match blocking(move || apply(&store, &taps)).await {
        Ok(deleted) => deleted,
        Err(err) => {
            tracing::warn!(error = %err, "message log write failed");
            return;
        }
    };
    // Checked and emitted under the cache lock, which logout takes to clear the cache: the empty
    // pushes of a logout cannot land before these messages.
    let _cache = lock(&state.cache);
    if logged_in_user(ctx).as_deref() != Some(owner) {
        return;
    }
    for message in deleted {
        ctx.emit(Event::Extras(ExtrasEvt::Deleted {
            request: None,
            message,
        }));
    }
}

/// The taps seen on the account `owner`. A tap of another account is dropped (fail closed): it is
/// neither stored nor emitted. Only the count of dropped taps is logged.
pub(super) fn owned_by(taps: Vec<Tap>, owner: &str) -> Vec<Tap> {
    let total = taps.len();
    let owned: Vec<Tap> = taps
        .into_iter()
        .filter(|tap| tap.account().as_str() == owner)
        .collect();
    if owned.len() != total {
        tracing::warn!(
            dropped = total - owned.len(),
            "taps of another account dropped by the message logger"
        );
    }
    owned
}

/// Applies a batch of taps to the store in one transaction: the writes of the batch commit
/// together, or none does. Returns the messages the batch deleted, in the order of the batch. The
/// MessageLogger feature and the limits are read inside the transaction, and nothing is written
/// while the feature is off. The log is trimmed to its limit once the batch is written.
pub(super) fn apply(store: &ExtrasStore, taps: &[Tap]) -> Result<Vec<DeletedMessage>, ExtrasError> {
    store.with_transaction(|tx| {
        if !feature_on(tx, FeatureId::MessageLogger)? {
            return Ok(Vec::new());
        }
        let limits = limits_on(tx)?;
        let mut deleted = Vec::new();
        let mut logged = false;
        for tap in taps {
            match tap {
                Tap::Message {
                    account: _,
                    room,
                    event,
                    sender,
                    body,
                    formatted_body,
                    replaces: None,
                    timestamp_ms,
                } => {
                    log_message_on(
                        tx,
                        &LoggedMessage {
                            room: room.clone(),
                            event: event.clone(),
                            sender: sender.clone(),
                            body: cut_chars(body, limits.max_body).to_owned(),
                            formatted_body: kept_html(formatted_body.as_deref(), limits.max_body),
                            ts_ms: *timestamp_ms,
                        },
                    )?;
                    logged = true;
                }
                Tap::Message {
                    room,
                    sender,
                    body,
                    formatted_body,
                    replaces: Some(original),
                    ..
                } => {
                    edit_logged_on(
                        tx,
                        room,
                        original,
                        sender,
                        cut_chars(body, limits.max_body),
                        kept_html(formatted_body.as_deref(), limits.max_body).as_deref(),
                    )?;
                }
                Tap::Redaction { room, redacts, .. } => {
                    if let Some(message) = mark_deleted_on(tx, room, redacts)? {
                        deleted.push(message);
                    }
                }
            }
        }
        if logged {
            trim_message_log_on(tx, limits.max_entries)?;
        }
        Ok(deleted)
    })
}

/// `text` cut to its first `max` characters, on a character boundary.
pub(super) fn cut_chars(text: &str, max: u32) -> &str {
    let max = usize::try_from(max).unwrap_or(usize::MAX);
    match text.char_indices().nth(max) {
        Some((index, _)) => &text[..index],
        None => text,
    }
}

/// The HTML of a message to keep: dropped (not cut, a cut HTML is broken) when it is longer than
/// `max` characters.
fn kept_html(html: Option<&str>, max: u32) -> Option<String> {
    let html = html?;
    (cut_chars(html, max).len() == html.len()).then(|| html.to_owned())
}

/// The deleted messages to show: none while the MessageLogger feature is off. The log itself is
/// kept, so turning the feature back on shows it again.
pub(super) fn visible(store: &ExtrasStore) -> Result<Vec<DeletedMessage>, ExtrasError> {
    if !store.with_conn(|conn| feature_on(conn, FeatureId::MessageLogger))? {
        return Ok(Vec::new());
    }
    store.deleted_logged_messages()
}

/// Handles `ExtrasCmd::GetDeletedMessages`: answers with the deleted messages to show. The read
/// and the answer hold `StoreState::log_order`, so the answer is not overtaken by a later write.
pub(super) async fn get_deleted(state: &Arc<StoreState>, request: RequestId, ctx: &CoreCtx) {
    let _order = state.log_order.lock().await;
    let result = status::for_account(state, ctx, visible).await;
    answer_deleted(request, result, ctx);
}

/// Handles `ExtrasCmd::DismissDeleted`: dismisses the message, then answers with the list after the
/// change.
pub(super) async fn dismiss(
    state: &Arc<StoreState>,
    request: RequestId,
    event: EventId,
    ctx: &CoreCtx,
) {
    let _order = state.log_order.lock().await;
    let result = status::for_account(state, ctx, move |store| {
        store.dismiss_logged(&event)?;
        visible(store)
    })
    .await;
    answer_deleted(request, result, ctx);
}

/// Handles `ExtrasCmd::ClearMessageLog`: deletes every logged message, then answers with an empty
/// list. Held under `StoreState::log_order`: a `Deleted` for a message written before the clear
/// is emitted before this answer, so it cannot show the message again after it.
pub(super) async fn clear(state: &Arc<StoreState>, request: RequestId, ctx: &CoreCtx) {
    let _order = state.log_order.lock().await;
    let result = status::for_account(state, ctx, |store| {
        store.clear_message_log()?;
        Ok(Vec::new())
    })
    .await;
    answer_deleted(request, result, ctx);
}

/// Handles `ExtrasCmd::GetLoggerLimits`: answers with the limits.
pub(super) async fn get_limits(state: &Arc<StoreState>, request: RequestId, ctx: &CoreCtx) {
    let _order = state.log_order.lock().await;
    let result = status::for_account(state, ctx, |store| store.logger_limits()).await;
    answer_limits(request, result, ctx);
}

/// Handles `ExtrasCmd::SetLoggerLimits`: clamps and stores the limits, drops the oldest messages
/// past the new `max_entries`, then answers with the limits after the clamp.
pub(super) async fn set_limits(
    state: &Arc<StoreState>,
    request: RequestId,
    max_entries: u32,
    max_body: u32,
    ctx: &CoreCtx,
) {
    let _order = state.log_order.lock().await;
    let limits = Limits::new(max_entries, max_body);
    let result = status::for_account(state, ctx, move |store| {
        store.set_logger_limits(limits)?;
        store.trim_message_log(limits.max_entries)?;
        store.logger_limits()
    })
    .await;
    answer_limits(request, result, ctx);
}

/// The message log pushes of a login: the deleted messages and the limits. A read that fails is
/// skipped with a warning, the other pushes of the login still happen.
pub(super) fn login_events(store: &ExtrasStore) -> Vec<Event> {
    let mut events = Vec::with_capacity(2);
    match visible(store) {
        Ok(messages) => events.push(Event::Extras(ExtrasEvt::DeletedMessages {
            request: None,
            messages,
        })),
        Err(err) => tracing::warn!(error = %err, "deleted messages unreadable at login"),
    }
    match store.logger_limits() {
        Ok(limits) => events.push(Event::Extras(ExtrasEvt::LoggerLimits {
            request: None,
            max_entries: limits.max_entries,
            max_body: limits.max_body,
        })),
        Err(err) => tracing::warn!(error = %err, "logger limits unreadable at login"),
    }
    events
}

/// Emits the answer to a request about the deleted messages, or the error the UI can show.
fn answer_deleted(
    request: RequestId,
    result: Result<Vec<DeletedMessage>, ExtrasError>,
    ctx: &CoreCtx,
) {
    match result {
        Ok(messages) => ctx.emit(Event::Extras(ExtrasEvt::DeletedMessages {
            request: Some(request),
            messages,
        })),
        Err(err) => ctx.error(Area::Extras, Some(request), err.kind()),
    }
}

/// Emits the answer to a request about the limits, or the error the UI can show.
fn answer_limits(request: RequestId, result: Result<Limits, ExtrasError>, ctx: &CoreCtx) {
    match result {
        Ok(limits) => ctx.emit(Event::Extras(ExtrasEvt::LoggerLimits {
            request: Some(request),
            max_entries: limits.max_entries,
            max_body: limits.max_body,
        })),
        Err(err) => ctx.error(Area::Extras, Some(request), err.kind()),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use matrix_sdk::test_utils::mocks::MatrixMockServer;

    use super::*;
    use crate::api::{ExtrasCmd, RoomId, UserId};
    use crate::ctx::AreaHandler;
    use crate::extras::ExtrasHandler;
    use crate::test_util::{self, await_event};

    const KEY: &str = "correct-horse-battery";
    const ROOM: &str = "!room:example.org";
    const SENDER: &str = "@alice:example.org";

    /// The account the taps of these tests are seen on: the logged-in one, see `publish`.
    const OWNER: &str = "@owner:example.org";

    /// `tap` as seen on `account`.
    fn with_account(mut tap: Tap, account: &str) -> Tap {
        match &mut tap {
            Tap::Message { account: field, .. } | Tap::Redaction { account: field, .. } => {
                *field = UserId::from(account)
            }
        }
        tap
    }

    /// Publishes `tap` as seen on the logged-in account of `ctx`.
    fn publish(ctx: &CoreCtx, tap: Tap) {
        let owner = logged_in_user(ctx).expect("a logged-in account");
        ctx.publish_tap(with_account(tap, &owner));
    }

    /// A store in `dir` with the message logger on.
    fn open_store(dir: &Path) -> ExtrasStore {
        let store = ExtrasStore::open(&dir.join("extras.sqlite"), KEY).unwrap();
        store.set_feature(FeatureId::MessageLogger, true).unwrap();
        store
    }

    fn message(event: &str, body: &str) -> Tap {
        Tap::Message {
            account: UserId::from(OWNER),
            room: RoomId::from(ROOM),
            event: EventId::from(event),
            sender: UserId::from(SENDER),
            body: body.to_owned(),
            formatted_body: None,
            replaces: None,
            timestamp_ms: 1,
        }
    }

    fn edit(event: &str, original: &str, body: &str) -> Tap {
        Tap::Message {
            account: UserId::from(OWNER),
            room: RoomId::from(ROOM),
            event: EventId::from(event),
            sender: UserId::from(SENDER),
            body: body.to_owned(),
            formatted_body: None,
            replaces: Some(EventId::from(original)),
            timestamp_ms: 2,
        }
    }

    fn redaction(event: &str) -> Tap {
        Tap::Redaction {
            account: UserId::from(OWNER),
            room: RoomId::from(ROOM),
            redacts: EventId::from(event),
            by: UserId::from(SENDER),
        }
    }

    #[test]
    fn redaction_of_a_logged_message_returns_its_text() {
        let dir = tempfile::tempdir().unwrap();
        let store = open_store(dir.path());
        apply(&store, &[message("$a", "hello")]).unwrap();

        let deleted = apply(&store, &[redaction("$a")]).unwrap();

        assert_eq!(deleted.len(), 1);
        assert_eq!(deleted[0].body, "hello");
        assert_eq!(deleted[0].event, EventId::from("$a"));
    }

    #[test]
    fn redaction_of_an_unknown_message_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let store = open_store(dir.path());

        let deleted = apply(&store, &[redaction("$unknown")]).unwrap();

        assert!(deleted.is_empty());
        assert!(store.deleted_logged_messages().unwrap().is_empty());
    }

    #[test]
    fn edit_updates_the_original_then_its_redaction_shows_the_edit() {
        let dir = tempfile::tempdir().unwrap();
        let store = open_store(dir.path());
        apply(
            &store,
            &[message("$a", "old text"), edit("$edit", "$a", "new text")],
        )
        .unwrap();

        let deleted = apply(&store, &[redaction("$a")]).unwrap();

        assert_eq!(deleted.len(), 1);
        assert_eq!(deleted[0].body, "new text");
    }

    #[test]
    fn the_edit_itself_is_not_logged_as_a_message() {
        let dir = tempfile::tempdir().unwrap();
        let store = open_store(dir.path());
        apply(&store, &[message("$a", "old"), edit("$edit", "$a", "new")]).unwrap();

        let deleted = apply(&store, &[redaction("$edit")]).unwrap();

        assert!(deleted.is_empty());
    }

    #[test]
    fn feature_off_stores_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();
        apply(&store, &[message("$a", "hidden")]).unwrap();
        store.set_feature(FeatureId::MessageLogger, true).unwrap();

        let deleted = apply(&store, &[redaction("$a")]).unwrap();

        assert!(deleted.is_empty());
    }

    #[test]
    fn feature_off_deletes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let store = open_store(dir.path());
        apply(&store, &[message("$a", "kept")]).unwrap();
        store.set_feature(FeatureId::MessageLogger, false).unwrap();

        let deleted = apply(&store, &[redaction("$a")]).unwrap();

        assert!(deleted.is_empty());
    }

    #[test]
    fn body_is_cut_on_a_character_boundary() {
        let dir = tempfile::tempdir().unwrap();
        let store = open_store(dir.path());
        store.set_logger_limits(Limits::new(2000, 100)).unwrap();
        let long = "é".repeat(150);
        apply(&store, &[message("$a", &long)]).unwrap();

        let deleted = apply(&store, &[redaction("$a")]).unwrap();

        assert_eq!(deleted[0].body.chars().count(), 100);
        assert_eq!(deleted[0].body, "é".repeat(100));
    }

    #[test]
    fn html_over_the_body_limit_is_dropped_and_html_within_it_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let store = open_store(dir.path());
        store.set_logger_limits(Limits::new(2000, 100)).unwrap();
        let short = Tap::Message {
            account: UserId::from(OWNER),
            room: RoomId::from(ROOM),
            event: EventId::from("$short"),
            sender: UserId::from(SENDER),
            body: "a".to_owned(),
            formatted_body: Some("<b>a</b>".to_owned()),
            replaces: None,
            timestamp_ms: 1,
        };
        let long = Tap::Message {
            account: UserId::from(OWNER),
            room: RoomId::from(ROOM),
            event: EventId::from("$long"),
            sender: UserId::from(SENDER),
            body: "a".to_owned(),
            formatted_body: Some("<b>".repeat(60)),
            replaces: None,
            timestamp_ms: 1,
        };
        apply(&store, &[short, long]).unwrap();

        let deleted = apply(&store, &[redaction("$short"), redaction("$long")]).unwrap();

        assert_eq!(deleted[0].formatted_body.as_deref(), Some("<b>a</b>"));
        assert_eq!(deleted[1].formatted_body, None);
    }

    #[test]
    fn log_keeps_only_the_newest_entries() {
        let dir = tempfile::tempdir().unwrap();
        let store = open_store(dir.path());
        store.set_logger_limits(Limits::new(100, 5000)).unwrap();
        let messages: Vec<Tap> = (0..105)
            .map(|i| message(&format!("${i}"), "text"))
            .collect();
        apply(&store, &messages).unwrap();
        let redactions: Vec<Tap> = (0..105).map(|i| redaction(&format!("${i}"))).collect();

        let deleted = apply(&store, &redactions).unwrap();

        assert_eq!(deleted.len(), 100);
        assert!(
            deleted
                .iter()
                .any(|message| message.event == EventId::from("$104"))
        );
        assert!(
            !deleted
                .iter()
                .any(|message| message.event == EventId::from("$4"))
        );
    }

    #[test]
    fn dismissed_message_is_not_shown_again() {
        let dir = tempfile::tempdir().unwrap();
        let store = open_store(dir.path());
        apply(&store, &[message("$a", "text")]).unwrap();
        assert_eq!(apply(&store, &[redaction("$a")]).unwrap().len(), 1);

        assert!(store.dismiss_logged(&EventId::from("$a")).unwrap());
        assert!(store.deleted_logged_messages().unwrap().is_empty());
        assert!(apply(&store, &[redaction("$a")]).unwrap().is_empty());
    }

    #[test]
    fn clear_empties_the_log() {
        let dir = tempfile::tempdir().unwrap();
        let store = open_store(dir.path());
        apply(&store, &[message("$a", "text")]).unwrap();

        store.clear_message_log().unwrap();

        assert!(apply(&store, &[redaction("$a")]).unwrap().is_empty());
    }

    #[test]
    fn limits_are_clamped_to_the_allowed_range() {
        assert_eq!(
            Limits::new(1, 1_000_000),
            Limits {
                max_entries: 100,
                max_body: 20_000,
            }
        );
        assert_eq!(
            Limits::new(5000, 0),
            Limits {
                max_entries: 5000,
                max_body: 100,
            }
        );
        assert_eq!(Limits::DEFAULT, Limits::new(2000, 5000));
    }

    #[test]
    fn logged_message_debug_has_no_body() {
        let message = LoggedMessage {
            room: RoomId::from(ROOM),
            event: EventId::from("$a"),
            sender: UserId::from(SENDER),
            body: "secret words".to_owned(),
            formatted_body: None,
            ts_ms: 1,
        };
        let line = format!("{message:?}");
        assert!(!line.contains("secret"), "{line}");
        assert!(line.contains("body_len: 12"), "{line}");
    }

    /// A logged-in context with the handler started and the MessageLogger feature on. The taps are
    /// subscribed in `start`; the login push shows that the store is open.
    async fn logged_in(
        dir: &Path,
    ) -> (
        ExtrasHandler,
        CoreCtx,
        broadcast::Receiver<Event>,
        MatrixMockServer,
    ) {
        let server = MatrixMockServer::new().await;
        let (events, mut rx) = broadcast::channel(256);
        let ctx = CoreCtx::new(test_util::test_config(dir), events);
        let handler = ExtrasHandler::default();
        handler.start(&ctx);
        ctx.set_client(Some(server.client_builder().build().await));
        crate::extras::features::warm_account_store(&handler.state, &ctx).await;
        let pushed = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::LoggerLimits { request: None, .. })
            )
        })
        .await;
        assert!(pushed.is_some(), "no login push");
        handler
            .handle(
                ExtrasCmd::SetFeature {
                    request: RequestId::next(),
                    feature: FeatureId::MessageLogger,
                    enabled: true,
                },
                &ctx,
            )
            .await;
        (handler, ctx, rx, server)
    }

    /// The next event that is a `Deleted` for `event`, or `None` after the timeout.
    async fn next_deleted(rx: &mut broadcast::Receiver<Event>, event: &str) -> Option<Event> {
        let event = EventId::from(event);
        await_event(rx, Duration::from_secs(5), move |evt| {
            matches!(evt, Event::Extras(ExtrasEvt::Deleted { message, .. }) if message.event == event)
        })
        .await
    }

    #[tokio::test]
    async fn live_message_and_redaction_emit_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let (_handler, ctx, mut rx, _server) = logged_in(dir.path()).await;

        publish(&ctx, message("$live", "the words"));
        publish(&ctx, redaction("$live"));

        let got = next_deleted(&mut rx, "$live").await;
        assert!(matches!(
            got,
            Some(Event::Extras(ExtrasEvt::Deleted {
                request: None,
                ref message,
            })) if message.body == "the words"
        ));
    }

    #[tokio::test]
    async fn login_pushes_deleted_messages_and_limits() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (events, mut rx) = broadcast::channel(256);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        let handler = ExtrasHandler::default();
        handler.start(&ctx);

        ctx.set_client(Some(server.client_builder().build().await));
        crate::extras::features::warm_account_store(&handler.state, &ctx).await;

        let deleted = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::DeletedMessages { request: None, .. })
            )
        })
        .await;
        assert_eq!(
            deleted,
            Some(Event::Extras(ExtrasEvt::DeletedMessages {
                request: None,
                messages: vec![],
            }))
        );
        let limits = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::LoggerLimits { request: None, .. })
            )
        })
        .await;
        assert_eq!(
            limits,
            Some(Event::Extras(ExtrasEvt::LoggerLimits {
                request: None,
                max_entries: 2000,
                max_body: 5000,
            }))
        );
    }

    #[tokio::test]
    async fn logout_pushes_empty_deleted_messages() {
        let dir = tempfile::tempdir().unwrap();
        let (_handler, ctx, mut rx, _server) = logged_in(dir.path()).await;

        ctx.set_client(None);

        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::DeletedMessages { request: None, .. })
            )
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Extras(ExtrasEvt::DeletedMessages {
                request: None,
                messages: vec![],
            }))
        );
    }

    /// Handles `cmd` and returns the answer to `request`.
    async fn answer(
        handler: &ExtrasHandler,
        ctx: &CoreCtx,
        rx: &mut broadcast::Receiver<Event>,
        cmd: ExtrasCmd,
        request: RequestId,
    ) -> Option<Event> {
        handler.handle(cmd, ctx).await;
        await_event(rx, Duration::from_secs(5), move |evt| match evt {
            Event::Extras(ExtrasEvt::DeletedMessages {
                request: Some(r), ..
            })
            | Event::Extras(ExtrasEvt::LoggerLimits {
                request: Some(r), ..
            })
            | Event::Error {
                request: Some(r), ..
            } => *r == request,
            _ => false,
        })
        .await
    }

    #[tokio::test]
    async fn dismiss_hides_the_message_from_the_list() {
        let dir = tempfile::tempdir().unwrap();
        let (handler, ctx, mut rx, _server) = logged_in(dir.path()).await;
        publish(&ctx, message("$a", "text"));
        publish(&ctx, redaction("$a"));
        assert!(next_deleted(&mut rx, "$a").await.is_some());
        let dismiss = RequestId::next();

        let got = answer(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::DismissDeleted {
                request: dismiss,
                event: EventId::from("$a"),
            },
            dismiss,
        )
        .await;

        assert_eq!(
            got,
            Some(Event::Extras(ExtrasEvt::DeletedMessages {
                request: Some(dismiss),
                messages: vec![],
            }))
        );
    }

    #[tokio::test]
    async fn clear_message_log_answers_with_an_empty_list() {
        let dir = tempfile::tempdir().unwrap();
        let (handler, ctx, mut rx, _server) = logged_in(dir.path()).await;
        publish(&ctx, message("$a", "text"));
        publish(&ctx, redaction("$a"));
        assert!(next_deleted(&mut rx, "$a").await.is_some());
        let clear = RequestId::next();

        let got = answer(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::ClearMessageLog { request: clear },
            clear,
        )
        .await;

        assert_eq!(
            got,
            Some(Event::Extras(ExtrasEvt::DeletedMessages {
                request: Some(clear),
                messages: vec![],
            }))
        );
    }

    #[tokio::test]
    async fn feature_off_shows_nothing_and_keeps_the_log() {
        let dir = tempfile::tempdir().unwrap();
        let (handler, ctx, mut rx, _server) = logged_in(dir.path()).await;
        publish(&ctx, message("$a", "kept"));
        publish(&ctx, redaction("$a"));
        assert!(next_deleted(&mut rx, "$a").await.is_some());

        handler
            .handle(
                ExtrasCmd::SetFeature {
                    request: RequestId::next(),
                    feature: FeatureId::MessageLogger,
                    enabled: false,
                },
                &ctx,
            )
            .await;
        let pushed = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::DeletedMessages { request: None, messages })
                    if messages.is_empty()
            )
        })
        .await;
        assert!(pushed.is_some(), "no empty push when the feature is off");
        let get = RequestId::next();
        let got = answer(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::GetDeletedMessages { request: get },
            get,
        )
        .await;
        assert_eq!(
            got,
            Some(Event::Extras(ExtrasEvt::DeletedMessages {
                request: Some(get),
                messages: vec![],
            }))
        );

        handler
            .handle(
                ExtrasCmd::SetFeature {
                    request: RequestId::next(),
                    feature: FeatureId::MessageLogger,
                    enabled: true,
                },
                &ctx,
            )
            .await;
        let shown = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::DeletedMessages { request: None, messages })
                    if messages.len() == 1
            )
        })
        .await;
        assert!(shown.is_some(), "the kept log is not pushed back on");
    }

    #[test]
    fn a_failed_batch_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let store = open_store(dir.path());
        store
            .with_conn(|conn| {
                conn.execute_batch(
                    "CREATE TRIGGER refuse_boom BEFORE INSERT ON logged_messages \
                     WHEN NEW.event_id = '$boom' \
                     BEGIN SELECT RAISE(ABORT, 'refused'); END;",
                )
            })
            .unwrap();
        let batch = [
            message("$a", "first"),
            redaction("$a"),
            message("$boom", "refused"),
        ];

        assert!(apply(&store, &batch).is_err());

        assert!(store.deleted_logged_messages().unwrap().is_empty());
        assert!(apply(&store, &[redaction("$a")]).unwrap().is_empty());
    }

    #[tokio::test]
    async fn taps_of_another_account_are_not_stored_nor_emitted() {
        let dir = tempfile::tempdir().unwrap();
        let (handler, ctx, mut rx, _server) = logged_in(dir.path()).await;
        let other = "@other:example.org";
        publish(&ctx, message("$live", "live"));
        ctx.publish_tap(with_account(redaction("$live"), other));
        ctx.publish_tap(with_account(message("$foreign", "foreign"), other));
        // Stored, this redaction of the owner would delete and list the foreign message.
        publish(&ctx, redaction("$foreign"));
        // Sync point: the taps are handled in order, so the ones before it are done.
        publish(&ctx, message("$marker", "marker"));
        publish(&ctx, redaction("$marker"));
        assert!(next_deleted(&mut rx, "$marker").await.is_some());
        let get = RequestId::next();

        let got = answer(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::GetDeletedMessages { request: get },
            get,
        )
        .await;

        let Some(Event::Extras(ExtrasEvt::DeletedMessages { request, messages })) = got else {
            panic!("no answer to the get: {got:?}");
        };
        assert_eq!(request, Some(get));
        // Only the owner's marker is listed: neither the live message nor the foreign one is.
        let listed: Vec<EventId> = messages.into_iter().map(|message| message.event).collect();
        assert_eq!(listed, vec![EventId::from("$marker")]);
    }

    #[tokio::test]
    async fn set_limits_clamps_and_answers_with_the_result() {
        let dir = tempfile::tempdir().unwrap();
        let (handler, ctx, mut rx, _server) = logged_in(dir.path()).await;
        let set = RequestId::next();

        let got = answer(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::SetLoggerLimits {
                request: set,
                max_entries: 1,
                max_body: 1_000_000,
            },
            set,
        )
        .await;

        assert_eq!(
            got,
            Some(Event::Extras(ExtrasEvt::LoggerLimits {
                request: Some(set),
                max_entries: 100,
                max_body: 20_000,
            }))
        );
    }
}
