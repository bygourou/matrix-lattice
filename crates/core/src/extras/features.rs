//! The enabled native mods of the account (W10), persisted in the extras store. The handler in
//! `mod.rs` only dispatches here.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tokio::sync::watch;

use crate::api::extras::{
    DeletedMessage, FeatureId, LOGGER_DEFAULT_BODY, LOGGER_DEFAULT_ENTRIES, StatusMode,
};
use crate::api::{Area, Event, ExtrasEvt, RequestId, RoomId};
use crate::ctx::CoreCtx;
use crate::ports::SecretStore;

use super::custom_commands;
use super::error::ExtrasError;
use super::hidden;
use super::logger;
use super::mods::{Account, Mods};
use super::mute;
use super::pinned;
use super::sounds;
use super::status;
use super::store::{ExtrasStore, feature_on, passphrase, sounds_dir, store_path, themes_dir};
use super::subscriptions;
use super::themes;

/// Key of the watcher task that opens the store at login.
const WATCH_TASK: &str = "extras-store";

/// The state shared by the commands and the watcher of one handler.
#[derive(Debug, Default)]
pub(super) struct StoreState {
    /// The open store of the account, with the user id it belongs to. Held for a short read or
    /// write, and never while a passphrase is read or a store is opened. The pinned rooms read
    /// (`pinned::publish`) and summaries (`pinned::summaries`) hold it across their store read
    /// and client read on purpose: the owner check and the read must not be split by a logout.
    pub(super) cache: Mutex<Option<(String, Arc<ExtrasStore>)>>,
    /// Held while a store is opened, so two opens never create two passphrases for one account.
    open_lock: Mutex<()>,
    /// The pinned rooms of the cached account, in pin order. Read by the pinned rooms watcher.
    pub(super) pinned: watch::Sender<Vec<RoomId>>,
    /// Held across a write of the message log and its emits, and across a message log command's
    /// read and its answer, so the events leave in the order the store changed.
    pub(super) log_order: tokio::sync::Mutex<()>,
    /// Held across a write of the subscriptions and its push, and across a subscription command's
    /// read and its answer, so the lists leave in the order the store changed. Taken before `cache`
    /// when both are needed.
    pub(super) subscription_order: tokio::sync::Mutex<()>,
    /// The backfill of the subscriptions: one per account, with at most one more asked while it runs.
    pub(super) subscriptions: subscriptions::Runner,
    /// Held across an Autocorrect settings or rule change and its answer, so the answers leave in
    /// the order the store changed.
    pub(super) autocorrect_order: tokio::sync::Mutex<()>,
    /// Held across a theme change or read and its answer, and across the login push of the themes,
    /// so the lists leave in the order the store changed.
    pub(super) themes_order: tokio::sync::Mutex<()>,
    /// Held across a timed mute or unmute and its push, across the expiry of the timed mutes and
    /// across the login push of them, so the lists leave in the order the store changed. Taken
    /// after `subscription_order` and `themes_order` when several are needed.
    pub(super) mute_order: tokio::sync::Mutex<()>,
    /// Failed restores of each timed-muted room in a row, by room ID. Cleared on a restore and on
    /// logout; a room that reaches the limit is dropped.
    pub(super) mute_failures: Mutex<BTreeMap<String, u32>>,
    /// Held across a custom command change or read and its answer, and across the login push of
    /// the commands, so the lists leave in the order the store changed. Taken after
    /// `themes_order`.
    pub(super) custom_commands_order: tokio::sync::Mutex<()>,
    /// Held across a notification sound change or read and its answer, and across the login push
    /// of the sounds, so the settings leave in the order the store changed.
    pub(super) sounds_order: tokio::sync::Mutex<()>,
    /// Held across a user note change and its answer, and across the storage switch, so the notes
    /// leave in the order they changed.
    pub(super) user_notes_order: tokio::sync::Mutex<()>,
    /// The synced user notes last read from the homeserver, so a write merges with them.
    pub(super) user_notes_cache: super::user_notes::Cache,
    /// Held across a code previews host or token change and its answer, so the read-modify-write
    /// of the host list and the keyring is serialised.
    pub(super) code_previews_order: tokio::sync::Mutex<()>,
    /// The mods of the table in `mods.rs`, each with its own state. The locks above belong to the
    /// mods older than it.
    pub(super) mods: Mods,
}

/// Handles `ExtrasCmd::GetFeatures`: answers with the enabled features.
pub(super) async fn get(state: &Arc<StoreState>, request: RequestId, ctx: &CoreCtx) {
    let result = read(state, ctx).await;
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::SetFeature`: stores the new state, then answers with the enabled
/// features after the change.
pub(super) async fn set(
    state: &Arc<StoreState>,
    request: RequestId,
    feature: FeatureId,
    enabled: bool,
    ctx: &CoreCtx,
) {
    let owner = logged_in_user(ctx);
    match set_and_read(state, feature, enabled, ctx).await {
        Ok((enabled_features, logged)) => {
            answer(request, Ok(enabled_features), ctx);
            if feature == FeatureId::MessageLogger {
                ctx.emit(Event::Extras(ExtrasEvt::DeletedMessages {
                    request: None,
                    messages: logged,
                }));
            }
            if feature == FeatureId::MessageSubscriptions {
                subscriptions::feature_changed(state, ctx, enabled).await;
            }
            if feature == FeatureId::CustomNotificationSounds {
                sounds::push(state, ctx).await;
            }
            if let Some(account) = current_account(state, owner, ctx).await {
                state.mods.feature_changed(&account, feature).await;
            }
        }
        Err(err) => answer(request, Err(err), ctx),
    }
}

/// The account `owner` with its open store, for the hooks of the mods. `None` when it is no longer
/// the logged-in one, or when the store does not open.
async fn current_account(
    state: &Arc<StoreState>,
    owner: Option<String>,
    ctx: &CoreCtx,
) -> Option<Account> {
    let user = owner?;
    still_owner(ctx, &user).ok()?;
    let store = open_for(state, user.clone(), ctx).await.ok()?;
    Some(Account {
        state: Arc::clone(state),
        ctx: ctx.clone(),
        user,
        store,
    })
}

/// Starts the watcher: at each login it opens the account's store and pushes its features; at
/// logout it drops the cached store.
pub(super) fn watch(state: &Arc<StoreState>, ctx: &CoreCtx) {
    let task = tokio::spawn(run_watch(Arc::clone(state), ctx.clone()));
    ctx.replace_task(WATCH_TASK, task.abort_handle());
}

/// The enabled features of the logged-in account.
async fn read(state: &Arc<StoreState>, ctx: &CoreCtx) -> Result<Vec<FeatureId>, ExtrasError> {
    let store = account_store(state, ctx).await?;
    blocking(move || store.enabled_features()).await
}

/// Stores one feature and returns the enabled features after the change, with the deleted messages
/// to show (only read for the message logger, which pushes them).
async fn set_and_read(
    state: &Arc<StoreState>,
    feature: FeatureId,
    enabled: bool,
    ctx: &CoreCtx,
) -> Result<(Vec<FeatureId>, Vec<DeletedMessage>), ExtrasError> {
    let store = account_store(state, ctx).await?;
    let (state, ctx) = (Arc::clone(state), ctx.clone());
    blocking(move || {
        store.set_feature(feature, enabled)?;
        hidden::publish(&state, &ctx, &store)?;
        let enabled_features = store.enabled_features()?;
        let logged = if feature == FeatureId::MessageLogger {
            logger::visible(&store)?
        } else {
            Vec::new()
        };
        Ok((enabled_features, logged))
    })
    .await
}

/// The store of the logged-in account. Fails with `NoAccount` when nobody is logged in.
pub(super) async fn account_store(
    state: &Arc<StoreState>,
    ctx: &CoreCtx,
) -> Result<Arc<ExtrasStore>, ExtrasError> {
    let user_id = logged_in_user(ctx).ok_or(ExtrasError::NoAccount)?;
    open_for(state, user_id, ctx).await
}

/// The store of `user_id`, opened on a blocking thread when it is not cached yet.
pub(super) async fn open_for(
    state: &Arc<StoreState>,
    user_id: String,
    ctx: &CoreCtx,
) -> Result<Arc<ExtrasStore>, ExtrasError> {
    let state = Arc::clone(state);
    let ctx = ctx.clone();
    blocking(move || open_blocking(&state, &user_id, &ctx)).await
}

/// Opens the store of the logged-in account now, so the login push that follows finds it cached.
/// Test only: the open is slow under load (SQLCipher key derivation on a blocking thread). A test
/// that awaits a login push under a timeout must not count that open against the timeout.
#[cfg(test)]
pub(super) async fn warm_account_store(state: &Arc<StoreState>, ctx: &CoreCtx) {
    let user = logged_in_user(ctx).expect("a client is logged in");
    open_for(state, user, ctx).await.expect("the store opens");
}

/// Runs on a blocking thread. Returns the cached store when it belongs to `user_id`. Otherwise
/// it opens the store under `open_lock` (the cache lock is not held meanwhile), and caches it
/// only if `user_id` is still the logged-in account when the open is done.
fn open_blocking(
    state: &StoreState,
    user_id: &str,
    ctx: &CoreCtx,
) -> Result<Arc<ExtrasStore>, ExtrasError> {
    if let Some(store) = cached_for(state, user_id) {
        return Ok(store);
    }
    let _opening = lock(&state.open_lock);
    // Another open may have finished while this one waited for the lock.
    if let Some(store) = cached_for(state, user_id) {
        return Ok(store);
    }
    let path = store_path(&ctx.config().data_dir, user_id);
    let passphrase = passphrase(ctx.secrets().as_ref(), user_id, path.exists())?;
    let store = Arc::new(ExtrasStore::open(&path, &passphrase)?);
    // A logout (or another login) during the open: the store still answers this command,
    // but it must not be cached for an account that is no longer the logged-in one.
    if logged_in_user(ctx).as_deref() == Some(user_id) {
        *lock(&state.cache) = Some((user_id.to_owned(), Arc::clone(&store)));
        ctx.thread_members().attach(Arc::clone(&store));
    }
    Ok(store)
}

/// The cached store, when it belongs to `user_id`.
fn cached_for(state: &StoreState, user_id: &str) -> Option<Arc<ExtrasStore>> {
    lock(&state.cache)
        .as_ref()
        .filter(|(cached, _)| cached.as_str() == user_id)
        .map(|(_, store)| Arc::clone(store))
}

/// Emits the answer to a request, or the error the UI can show.
fn answer(request: RequestId, result: Result<Vec<FeatureId>, ExtrasError>, ctx: &CoreCtx) {
    match result {
        Ok(enabled) => ctx.emit(Event::Extras(ExtrasEvt::Features {
            request: Some(request),
            enabled,
        })),
        Err(err) => ctx.error(Area::Extras, Some(request), err.kind()),
    }
}

/// Loops on login and logout. A failure to open the store at login is logged: the next command
/// retries it. At logout the cached store is dropped and no hidden room stays published.
async fn run_watch(state: Arc<StoreState>, ctx: CoreCtx) {
    let mut changes = ctx.client_changes();
    // The account whose mods were logged in: a quick switch can replace it without a logout seen
    // here, and its state must not reach the next account.
    let mut mods_of: Option<String> = None;
    loop {
        let user_id = changes
            .borrow_and_update()
            .as_ref()
            .and_then(|client| client.user_id().map(ToString::to_string));
        match user_id {
            Some(user_id) => {
                // The pinned rooms of the previous account are not published any more. Cleared
                // under the cache lock, like the logout, so a publish cannot land after it.
                let cache = lock(&state.cache);
                state.pinned.send_replace(Vec::new());
                drop(cache);
                if mods_of
                    .as_ref()
                    .is_some_and(|previous| *previous != user_id)
                {
                    state.mods.logout(&ctx);
                }
                mods_of = Some(user_id.clone());
                push_at_login(&state, user_id, &ctx).await;
            }
            None => {
                // Under the cache lock, so a publish of the account that is logging out cannot
                // land after this clear.
                let mut cache = lock(&state.cache);
                *cache = None;
                ctx.thread_members().detach();
                ctx.set_hidden_rooms(BTreeSet::new());
                state.pinned.send_replace(Vec::new());
                drop(cache);
                subscriptions::logout(&state, &ctx);
                mute::logout(&state, &ctx);
                mods_of = None;
                state.mods.logout(&ctx);
                ctx.emit(Event::Extras(ExtrasEvt::HiddenRooms {
                    request: None,
                    rooms: Vec::new(),
                }));
                ctx.emit(Event::Extras(ExtrasEvt::PinnedRooms {
                    request: None,
                    rooms: Vec::new(),
                }));
                ctx.emit(Event::Extras(ExtrasEvt::RoomListSections {
                    request: None,
                    hidden: Vec::new(),
                }));
                ctx.emit(Event::Extras(ExtrasEvt::SavedMessages {
                    request: None,
                    messages: Vec::new(),
                }));
                ctx.emit(Event::Extras(ExtrasEvt::DeletedMessages {
                    request: None,
                    messages: Vec::new(),
                }));
                ctx.emit(Event::Extras(ExtrasEvt::LoggerLimits {
                    request: None,
                    max_entries: LOGGER_DEFAULT_ENTRIES,
                    max_body: LOGGER_DEFAULT_BODY,
                }));
                ctx.emit(Event::Extras(ExtrasEvt::Themes {
                    request: None,
                    themes: Vec::new(),
                }));
                ctx.emit(Event::Extras(ExtrasEvt::CustomCommands {
                    request: None,
                    commands: Vec::new(),
                }));
                ctx.emit(Event::Extras(ExtrasEvt::NotificationSounds {
                    request: None,
                    settings: crate::api::extras::NotificationSoundSettings::default(),
                }));
                ctx.emit(Event::Extras(ExtrasEvt::StatusMode {
                    request: None,
                    mode: StatusMode::Automatic,
                }));
            }
        }
        if changes.changed().await.is_err() {
            return;
        }
    }
}

/// Opens the store of a newly logged-in account, publishes its hidden and pinned rooms, and
/// pushes its features, hidden rooms, pinned rooms, hidden room list sections, saved messages,
/// what the mods of `mods.rs` push, the themes and forced presence mode (last). Nothing is pushed
/// when the account changed during the open: the answer would be for an account that is no longer
/// the logged-in one.
async fn push_at_login(state: &Arc<StoreState>, user_id: String, ctx: &CoreCtx) {
    // Held to the end of the pushes: a subscription command or a live match cannot push a list of
    // the previous state between the read below and the push of it.
    let _subscriptions = state.subscription_order.lock().await;
    let _themes = state.themes_order.lock().await;
    let _custom_commands = state.custom_commands_order.lock().await;
    let _sounds = state.sounds_order.lock().await;
    let owner = user_id.clone();
    let result = match open_for(state, user_id.clone(), ctx).await {
        Ok(store) => {
            let (state, ctx) = (Arc::clone(state), ctx.clone());
            let themes_store = Arc::clone(&store);
            let account = Account {
                state: Arc::clone(&state),
                ctx: ctx.clone(),
                user: owner.clone(),
                store: Arc::clone(&store),
            };
            let themes_dir = themes_dir(&ctx.config().data_dir, &owner);
            let sounds_path = sounds_dir(&ctx.config().data_dir, &owner);
            let pushed = blocking(move || {
                let enabled = store.enabled_features()?;
                let rooms = store.hidden_rooms()?;
                let hidden_sections = store.hidden_sections()?;
                let saved = store.saved_messages()?;
                if !hidden::publish(&state, &ctx, &store)? {
                    return Ok(None);
                }
                let ids = pinned::publish(&state, &ctx, &store)?;
                let mode = status::login_mode(&store);
                let logged = logger::login_events(&store);
                let subscriptions = subscriptions::snapshot(&store)?;
                let custom_commands = custom_commands::login_commands(&store);
                let sounds = sounds::login_settings(&store, &sounds_path);
                Ok(ids.map(|ids| {
                    (
                        enabled,
                        rooms,
                        hidden_sections,
                        ids,
                        saved,
                        mode,
                        logged,
                        subscriptions,
                        custom_commands,
                        sounds,
                    )
                }))
            })
            .await;
            match pushed {
                // The themes are read in their own step: a failure skips only their push.
                Ok(Some(pushed)) => {
                    let themes = blocking(move || themes::listed(&themes_store, &themes_dir)).await;
                    Ok(Some((pushed, themes, account)))
                }
                Ok(None) => Ok(None),
                Err(err) => Err(err),
            }
        }
        Err(err) => Err(err),
    };
    match result {
        Ok(Some((
            (
                enabled,
                rooms,
                hidden_sections,
                ids,
                messages,
                mode,
                logged,
                subs,
                custom_commands,
                sounds,
            ),
            themes,
            account,
        ))) => {
            ctx.emit(Event::Extras(ExtrasEvt::Features {
                request: None,
                enabled,
            }));
            ctx.emit(Event::Extras(ExtrasEvt::HiddenRooms {
                request: None,
                rooms,
            }));
            ctx.emit(Event::Extras(ExtrasEvt::PinnedRooms {
                request: None,
                rooms: pinned::summaries(state, ctx, &ids).await,
            }));
            ctx.emit(Event::Extras(ExtrasEvt::RoomListSections {
                request: None,
                hidden: hidden_sections,
            }));
            ctx.emit(Event::Extras(ExtrasEvt::SavedMessages {
                request: None,
                messages,
            }));
            for event in logged {
                ctx.emit(event);
            }
            subscriptions::emit_at_login(state, ctx, &owner, subs);
            state.mods.login(&account).await;
            match themes {
                Ok(themes) => ctx.emit(Event::Extras(ExtrasEvt::Themes {
                    request: None,
                    themes,
                })),
                Err(err) => tracing::warn!(error = %err, "theme list unavailable at login"),
            }
            if let Some(commands) = custom_commands {
                ctx.emit(Event::Extras(ExtrasEvt::CustomCommands {
                    request: None,
                    commands,
                }));
            }
            if let Some(settings) = sounds {
                ctx.emit(Event::Extras(ExtrasEvt::NotificationSounds {
                    request: None,
                    settings,
                }));
            }
            mute::at_login(state, ctx, &owner);
            if let Some(mode) = mode {
                ctx.emit(Event::Extras(ExtrasEvt::StatusMode {
                    request: None,
                    mode,
                }));
            }
        }
        Ok(None) => {}
        Err(err) => {
            tracing::warn!(error = %err, "extras store unavailable");
            // The timed mutes of the account can't be read yet: the expiry task retries its
            // store open at each pass, so the mutes still end.
            mute::at_login(state, ctx, &owner);
        }
    }
}

/// Runs `f` on a blocking thread with the store and the keyring of the logged-in account, and its
/// user ID. Fails with `NoAccount` when the account changed during the work: the answer must not go
/// to another account.
pub(super) async fn for_account<T, F>(
    state: &Arc<StoreState>,
    ctx: &CoreCtx,
    f: F,
) -> Result<T, ExtrasError>
where
    F: FnOnce(&ExtrasStore, &dyn SecretStore, &str) -> Result<T, ExtrasError> + Send + 'static,
    T: Send + 'static,
{
    let owner = logged_in_user(ctx).ok_or(ExtrasError::NoAccount)?;
    let store = open_for(state, owner.clone(), ctx).await?;
    let secrets = Arc::clone(ctx.secrets());
    let user_id = owner.clone();
    let value = blocking(move || f(&store, secrets.as_ref(), &user_id)).await?;
    still_owner(ctx, &owner)?;
    Ok(value)
}

/// The logged-in account, once `feature` is checked to be on for it. Fails with `NoAccount` without
/// an account and with `FeatureOff` when the feature is off. A mod that sends requests calls it
/// before each one.
pub(super) async fn feature_owner(
    state: &Arc<StoreState>,
    ctx: &CoreCtx,
    feature: FeatureId,
) -> Result<String, ExtrasError> {
    let owner = logged_in_user(ctx).ok_or(ExtrasError::NoAccount)?;
    let store = open_for(state, owner.clone(), ctx).await?;
    if !blocking(move || store.with_conn(|conn| feature_on(conn, feature))).await? {
        return Err(ExtrasError::FeatureOff);
    }
    still_owner(ctx, &owner)?;
    Ok(owner)
}

/// Fails with `NoAccount` when the logged-in account is no longer `owner`.
pub(super) fn still_owner(ctx: &CoreCtx, owner: &str) -> Result<(), ExtrasError> {
    if logged_in_user(ctx).as_deref() == Some(owner) {
        Ok(())
    } else {
        Err(ExtrasError::NoAccount)
    }
}

/// Locks a std mutex, recovering the value after a panic elsewhere.
pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The user id of the logged-in account, `None` without one.
pub(super) fn logged_in_user(ctx: &CoreCtx) -> Option<String> {
    ctx.client()
        .and_then(|client| client.user_id().map(ToString::to_string))
}

/// Runs a store call on a blocking thread, so the runtime is never blocked by SQLCipher.
pub(super) async fn blocking<T, F>(f: F) -> Result<T, ExtrasError>
where
    F: FnOnce() -> Result<T, ExtrasError> + Send + 'static,
    T: Send + 'static,
{
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|err| ExtrasError::Task(err.to_string()))?
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;
    use std::time::Duration;

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use tokio::sync::broadcast;

    use super::*;
    use crate::api::{ErrorKind, Event, ExtrasCmd, ExtrasEvt, RequestId};
    use crate::ctx::AreaHandler;
    use crate::extras::ExtrasHandler;
    use crate::extras::store::{ExtrasStore, store_path};
    use crate::ports::{CoreConfig, SecretStore};
    use crate::test_util::{self, MemorySecrets, await_event};

    /// A context over `config`, and the receiver for the events it emits.
    fn ctx_with(config: CoreConfig) -> (CoreCtx, broadcast::Receiver<Event>) {
        let (events, rx) = broadcast::channel(64);
        (CoreCtx::new(config, events), rx)
    }

    /// A context in `dir` with the in-memory fakes of `test_util`.
    fn new_ctx(dir: &Path) -> (CoreCtx, broadcast::Receiver<Event>) {
        ctx_with(test_util::test_config(dir))
    }

    /// The answer to `request`: a `Features` answer or an error carrying the request.
    async fn next_answer(rx: &mut broadcast::Receiver<Event>, request: RequestId) -> Option<Event> {
        await_event(rx, Duration::from_secs(5), move |evt| match evt {
            Event::Extras(ExtrasEvt::Features {
                request: Some(r), ..
            }) => *r == request,
            Event::Error {
                request: Some(r), ..
            } => *r == request,
            _ => false,
        })
        .await
    }

    #[tokio::test]
    async fn get_features_fails_without_account() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = new_ctx(dir.path());
        let request = RequestId::next();

        ExtrasHandler::default()
            .handle(ExtrasCmd::GetFeatures { request }, &ctx)
            .await;

        let got = next_answer(&mut rx, request).await;
        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Extras,
                request: Some(request),
                kind: ErrorKind::Auth,
            })
        );
    }

    #[tokio::test]
    async fn set_feature_answers_with_enabled_set() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = new_ctx(dir.path());
        ctx.set_client(Some(server.client_builder().build().await));
        let request = RequestId::next();

        ExtrasHandler::default()
            .handle(
                ExtrasCmd::SetFeature {
                    request,
                    feature: FeatureId::HideRoom,
                    enabled: true,
                },
                &ctx,
            )
            .await;

        let got = next_answer(&mut rx, request).await;
        assert_eq!(
            got,
            Some(Event::Extras(ExtrasEvt::Features {
                request: Some(request),
                enabled: vec![
                    FeatureId::HideRoom,
                    FeatureId::PinRooms,
                    FeatureId::RoomListSections,
                    FeatureId::StatusControl,
                    FeatureId::GifPicker,
                    FeatureId::PreloadOnHover,
                ],
            }))
        );
    }

    #[tokio::test]
    async fn get_features_returns_stored_set() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = new_ctx(dir.path());
        ctx.set_client(Some(server.client_builder().build().await));
        let handler = ExtrasHandler::default();
        let set = RequestId::next();
        handler
            .handle(
                ExtrasCmd::SetFeature {
                    request: set,
                    feature: FeatureId::HideRoom,
                    enabled: true,
                },
                &ctx,
            )
            .await;
        assert!(
            next_answer(&mut rx, set).await.is_some(),
            "no answer to set"
        );
        let get = RequestId::next();

        handler
            .handle(ExtrasCmd::GetFeatures { request: get }, &ctx)
            .await;

        let got = next_answer(&mut rx, get).await;
        assert_eq!(
            got,
            Some(Event::Extras(ExtrasEvt::Features {
                request: Some(get),
                enabled: vec![
                    FeatureId::HideRoom,
                    FeatureId::PinRooms,
                    FeatureId::RoomListSections,
                    FeatureId::StatusControl,
                    FeatureId::GifPicker,
                    FeatureId::PreloadOnHover,
                ],
            }))
        );
    }

    #[tokio::test]
    async fn get_features_reports_unreadable_store() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let user_id = client.user_id().unwrap().to_string();
        let dir = tempfile::tempdir().unwrap();
        let secrets = Arc::new(MemorySecrets::default());
        // The keyring holds a passphrase that does not open the file.
        secrets
            .set(
                &format!("{user_id}/extras-passphrase"),
                "passphrase-in-keyring",
            )
            .unwrap();
        let config = CoreConfig {
            secrets: secrets.clone() as Arc<dyn SecretStore>,
            ..test_util::test_config(dir.path())
        };
        // The store file was written with another key.
        let path = store_path(&config.data_dir, &user_id);
        drop(ExtrasStore::open(&path, "passphrase-of-another-store").unwrap());
        let (ctx, mut rx) = ctx_with(config);
        ctx.set_client(Some(client));
        let request = RequestId::next();

        ExtrasHandler::default()
            .handle(ExtrasCmd::GetFeatures { request }, &ctx)
            .await;

        let got = next_answer(&mut rx, request).await;
        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Extras,
                request: Some(request),
                kind: ErrorKind::Crypto,
            })
        );
    }

    #[tokio::test]
    async fn watcher_pushes_features_on_login() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = new_ctx(dir.path());
        let handler = ExtrasHandler::default();
        handler.start(&ctx);

        ctx.set_client(Some(server.client_builder().build().await));
        warm_account_store(&handler.state, &ctx).await;

        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::Features { request: None, .. })
            )
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Extras(ExtrasEvt::Features {
                request: None,
                enabled: vec![
                    FeatureId::PinRooms,
                    FeatureId::RoomListSections,
                    FeatureId::StatusControl,
                    FeatureId::GifPicker,
                    FeatureId::PreloadOnHover,
                ],
            }))
        );
    }

    #[tokio::test]
    async fn watcher_pushes_the_themes_on_login() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = new_ctx(dir.path());
        let handler = ExtrasHandler::default();
        handler.start(&ctx);

        ctx.set_client(Some(server.client_builder().build().await));
        warm_account_store(&handler.state, &ctx).await;

        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Extras(ExtrasEvt::Themes { request: None, .. }))
        })
        .await;
        let Some(Event::Extras(ExtrasEvt::Themes { themes, .. })) = got else {
            panic!("no login push of the themes: {got:?}");
        };
        assert_eq!(themes.len(), 3);
    }

    /// Waits for the limits push of a login: the last message log push of it.
    async fn next_login_limits(rx: &mut broadcast::Receiver<Event>) {
        let pushed = await_event(rx, Duration::from_secs(5), |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::LoggerLimits { request: None, .. })
            )
        })
        .await;
        assert!(pushed.is_some(), "no login push of the limits");
    }

    #[tokio::test]
    async fn set_message_logger_pushes_the_visible_list() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = new_ctx(dir.path());
        let handler = ExtrasHandler::default();
        handler.start(&ctx);
        ctx.set_client(Some(server.client_builder().build().await));
        warm_account_store(&handler.state, &ctx).await;
        next_login_limits(&mut rx).await;
        let set = RequestId::next();

        handler
            .handle(
                ExtrasCmd::SetFeature {
                    request: set,
                    feature: FeatureId::MessageLogger,
                    enabled: true,
                },
                &ctx,
            )
            .await;

        assert!(
            next_answer(&mut rx, set).await.is_some(),
            "no answer to set"
        );
        let pushed = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::DeletedMessages { request: None, .. })
            )
        })
        .await;
        assert_eq!(
            pushed,
            Some(Event::Extras(ExtrasEvt::DeletedMessages {
                request: None,
                messages: vec![],
            }))
        );
    }

    #[tokio::test]
    async fn logout_pushes_the_default_limits() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = new_ctx(dir.path());
        let handler = ExtrasHandler::default();
        handler.start(&ctx);
        ctx.set_client(Some(server.client_builder().build().await));
        warm_account_store(&handler.state, &ctx).await;
        next_login_limits(&mut rx).await;

        ctx.set_client(None);

        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::LoggerLimits { request: None, .. })
            )
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Extras(ExtrasEvt::LoggerLimits {
                request: None,
                max_entries: LOGGER_DEFAULT_ENTRIES,
                max_body: LOGGER_DEFAULT_BODY,
            }))
        );
    }
}
