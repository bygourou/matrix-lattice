//! User notes (W10): private notes about people, kept in account data (synced across the user's
//! devices, not end-to-end encrypted) or, with the device-only choice on, in the extras store. The
//! handler in `mod.rs` only dispatches here.
//!
//! Every note mutation, storage-choice change and sync update runs under `user_notes_order`.
//! Switching local -> synced merges local and account notes with the account winning conflicts,
//! uploads the union, and only then clears the local copy and stores the choice; a failed upload
//! keeps local mode and returns the error to the UI. Switching synced -> local replaces the local
//! copy with the account notes. Sync echoes older than an in-flight local write are ignored.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use matrix_sdk::Client;
use matrix_sdk::event_handler::EventHandlerHandle;
use matrix_sdk::ruma::events::{
    AnyGlobalAccountDataEvent, AnyGlobalAccountDataEventContent, GlobalAccountDataEventType,
};
use matrix_sdk::ruma::serde::Raw;
use serde_json::Value;

use crate::api::extras::{
    ModChoice, NoteText, USER_NOTE_MAX_BYTES, USER_NOTE_MAX_CHARS, USER_NOTES_ACCOUNT_TYPE,
    USER_NOTES_LOCAL, USER_NOTES_TOTAL_MAX_BYTES, UserNote,
};
use crate::api::{Area, Event, ExtrasEvt, RequestId};
use crate::ctx::CoreCtx;

use super::error::ExtrasError;
use super::features::{self, StoreState};
use super::store::ExtrasStore;

/// Key of the watcher task that follows the logged-in client's account data.
const WATCH_TASK: &str = "extras-user-notes";

/// The name -> note map as stored in account data and in the extras store.
type Notes = BTreeMap<String, String>;

/// The remembered account data notes of the logged-in account, so a write can merge with what was
/// last read or received from sync. The generation is bumped by local mutations and watched by
/// sync echoes so an older echo is dropped.
#[derive(Debug, Default)]
pub(super) struct Cache {
    notes: std::sync::Mutex<Notes>,
    generation: AtomicU64,
}

impl Cache {
    fn get(&self) -> Notes {
        self.notes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn set(&self, notes: Notes) {
        *self
            .notes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = notes;
    }

    fn clear(&self) {
        self.set(Notes::new());
    }

    fn bump_generation(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
    }

    fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }
}

/// Handles `ExtrasCmd::GetUserNotes`: answers with the active notes (local or synced).
pub(super) async fn get(state: &Arc<StoreState>, request: RequestId, ctx: &CoreCtx) {
    let result = {
        let _order = state.user_notes_order.lock().await;
        effective_notes(state, ctx, true).await
    };
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::SetUserNote`: validates the note, stores it in the active store, and answers
/// with the active notes after the change.
pub(super) async fn set(
    state: &Arc<StoreState>,
    request: RequestId,
    user: crate::api::UserId,
    note: NoteText,
    ctx: &CoreCtx,
) {
    let result = match checked_note(&note) {
        Ok(note) => {
            let _order = state.user_notes_order.lock().await;
            set_note(state, ctx, &user, note).await
        }
        Err(err) => Err(err),
    };
    answer(request, result, ctx);
}

/// Checks the length of a note and turns a blank note into `None` (remove the note).
fn checked_note(note: &NoteText) -> Result<Option<String>, ExtrasError> {
    if note.0.trim().is_empty() {
        return Ok(None);
    }
    if note.0.chars().count() > USER_NOTE_MAX_CHARS {
        return Err(ExtrasError::InvalidUserNote("the note is too long"));
    }
    if note.0.len() > USER_NOTE_MAX_BYTES {
        return Err(ExtrasError::UserNotesTooLarge);
    }
    Ok(Some(note.0.clone()))
}

/// Stores the note of `user` in the active storage and returns the active notes after the change.
/// The caller holds `user_notes_order`.
async fn set_note(
    state: &Arc<StoreState>,
    ctx: &CoreCtx,
    user: &crate::api::UserId,
    note: Option<String>,
) -> Result<Vec<UserNote>, ExtrasError> {
    let owner = features::logged_in_user(ctx).ok_or(ExtrasError::NoAccount)?;
    let store = features::open_for(state, owner.clone(), ctx).await?;
    let local = local_only(&store)?;
    let result = if local {
        let mut notes = store.user_notes_local()?;
        apply_note(&mut notes, user, note);
        store.set_user_notes_local(&notes)?;
        to_user_notes(&notes)
    } else {
        let client = ctx.client().ok_or(ExtrasError::NoAccount)?;
        state.user_notes_cache.bump_generation();
        let mut notes = load_account(&client, state, true).await?;
        apply_note(&mut notes, user, note);
        write_account(&client, &notes).await?;
        state.user_notes_cache.set(notes.clone());
        state.user_notes_cache.bump_generation();
        to_user_notes(&notes)
    };
    if features::logged_in_user(ctx).as_deref() != Some(owner.as_str()) {
        return Err(ExtrasError::NoAccount);
    }
    Ok(result)
}

fn apply_note(notes: &mut Notes, user: &crate::api::UserId, note: Option<String>) {
    match note {
        Some(text) => {
            notes.insert(user.as_str().to_owned(), text);
        }
        None => {
            notes.remove(user.as_str());
        }
    }
}

/// Stores the UserNotesLocalOnly choice, migrating the notes only when the stored value changes.
/// The caller of `choices::set` gets an error when the local -> synced upload fails; the choice
/// then stays local and the local notes are kept.
pub(super) async fn set_local_only(
    state: &Arc<StoreState>,
    ctx: &CoreCtx,
    local: bool,
) -> Result<(), ExtrasError> {
    let _order = state.user_notes_order.lock().await;
    let owner = features::logged_in_user(ctx).ok_or(ExtrasError::NoAccount)?;
    let store = features::open_for(state, owner.clone(), ctx).await?;
    if local_only(&store)? == local {
        return Ok(());
    }
    state.user_notes_cache.bump_generation();
    let notes = if local {
        // synced -> local: the local copy is replaced by the account notes, never merged with
        // stale local entries.
        let client = ctx.client().ok_or(ExtrasError::NoAccount)?;
        let account = load_account(&client, state, true).await?;
        store.set_user_notes_local_and_choice(&account, true)?;
        state.user_notes_cache.set(account.clone());
        account
    } else {
        // local -> synced: upload the union, the account winning conflicts; on failure keep local
        // mode and return the error.
        let local_notes = store.user_notes_local()?;
        let client = ctx.client().ok_or(ExtrasError::NoAccount)?;
        let account = load_account(&client, state, true).await?;
        let mut merged = local_notes;
        merged.extend(account.clone());
        if merged != account {
            write_account(&client, &merged).await?;
        }
        store.set_user_notes_local_and_choice(&Notes::new(), false)?;
        state.user_notes_cache.set(merged.clone());
        merged
    };
    state.user_notes_cache.bump_generation();
    if features::logged_in_user(ctx).as_deref() != Some(owner.as_str()) {
        return Err(ExtrasError::NoAccount);
    }
    ctx.emit(Event::Extras(ExtrasEvt::UserNotes {
        request: None,
        notes: to_user_notes(&notes),
    }));
    Ok(())
}

/// The active notes of the logged-in account. `fresh` asks the server for synced notes.
async fn effective_notes(
    state: &Arc<StoreState>,
    ctx: &CoreCtx,
    fresh: bool,
) -> Result<Vec<UserNote>, ExtrasError> {
    let owner = features::logged_in_user(ctx).ok_or(ExtrasError::NoAccount)?;
    let store = features::open_for(state, owner.clone(), ctx).await?;
    let notes = if local_only(&store)? {
        store.user_notes_local()?
    } else {
        let client = ctx.client().ok_or(ExtrasError::NoAccount)?;
        let account = load_account(&client, state, fresh).await?;
        state.user_notes_cache.set(account.clone());
        account
    };
    if features::logged_in_user(ctx).as_deref() != Some(owner.as_str()) {
        return Err(ExtrasError::NoAccount);
    }
    Ok(to_user_notes(&notes))
}

/// Whether the account keeps notes on this device only.
fn local_only(store: &ExtrasStore) -> Result<bool, ExtrasError> {
    Ok(store.choice(ModChoice::UserNotesLocalOnly)? == USER_NOTES_LOCAL)
}

/// Emits the answer to a request, or the error the UI can show.
fn answer(request: RequestId, result: Result<Vec<UserNote>, ExtrasError>, ctx: &CoreCtx) {
    match result {
        Ok(notes) => ctx.emit(Event::Extras(ExtrasEvt::UserNotes {
            request: Some(request),
            notes,
        })),
        Err(err) => ctx.error(Area::Extras, Some(request), err.kind()),
    }
}

/// The account data event type of the synced notes.
fn account_type() -> GlobalAccountDataEventType {
    GlobalAccountDataEventType::from(USER_NOTES_ACCOUNT_TYPE.to_owned())
}

/// Reads the synced notes: from the server when `fresh` (falling back to the local store and the
/// cache), else from the local store and cache.
async fn load_account(
    client: &Client,
    state: &StoreState,
    fresh: bool,
) -> Result<Notes, ExtrasError> {
    if fresh {
        match client.account().fetch_account_data(account_type()).await {
            Ok(Some(content)) => {
                return parse_content(&content);
            }
            Ok(None) => return Ok(Notes::new()),
            Err(err) => {
                tracing::warn!(error = %err, "user notes fetch failed, using the local store");
            }
        }
    }
    if let Ok(Some(content)) = client.account().account_data_raw(account_type()).await {
        if let Ok(notes) = parse_content(&content) {
            return Ok(notes);
        }
    }
    Ok(state.user_notes_cache.get())
}

/// Writes the synced notes to account data (raw PUT, no typed content so custom keys never appear).
/// Enforces the total serialized byte budget before any network call.
async fn write_account(client: &Client, notes: &Notes) -> Result<(), ExtrasError> {
    let map: serde_json::Map<String, Value> = notes
        .iter()
        .map(|(user, note)| (user.clone(), Value::String(note.clone())))
        .collect();
    let value = Value::Object(map);
    let serialized = serde_json::to_string(&value)?;
    if serialized.len() > USER_NOTES_TOTAL_MAX_BYTES {
        return Err(ExtrasError::UserNotesTooLarge);
    }
    let raw = serde_json::value::to_raw_value(&value)?;
    let raw = Raw::<AnyGlobalAccountDataEventContent>::from_json(raw);
    client
        .account()
        .set_account_data_raw(account_type(), raw)
        .await
        .map_err(ExtrasError::Sdk)?;
    Ok(())
}

/// Reads the content of the account data event into the notes map.
fn parse_content(content: &Raw<AnyGlobalAccountDataEventContent>) -> Result<Notes, ExtrasError> {
    let value: Value = content.deserialize_as_unchecked()?;
    Ok(parse_value(&value))
}

/// Reads a JSON value into the notes map: only non-blank string notes are kept.
fn parse_value(value: &Value) -> Notes {
    let mut notes = Notes::new();
    let Some(map) = value.as_object() else {
        return notes;
    };
    for (user, note) in map {
        if let Some(note) = note.as_str() {
            if !note.trim().is_empty() {
                notes.insert(user.clone(), note.to_owned());
            }
        }
    }
    notes
}

/// The notes as event items, sorted by user ID.
fn to_user_notes(notes: &Notes) -> Vec<UserNote> {
    notes
        .iter()
        .map(|(user, note)| UserNote {
            user: user.as_str().into(),
            note: NoteText(note.clone()),
        })
        .collect()
}

/// Starts the watcher that follows the synced account data of the logged-in client.
pub(super) fn watch(state: &Arc<StoreState>, ctx: &CoreCtx) {
    let task = tokio::spawn(run_watch(Arc::clone(state), ctx.clone()));
    ctx.replace_task(WATCH_TASK, task.abort_handle());
}

/// Removes the account data handler when the client changes.
struct Attachment {
    client: Client,
    handle: Option<EventHandlerHandle>,
}

impl Drop for Attachment {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            self.client.remove_event_handler(handle);
        }
    }
}

/// Loops on login and logout, attaching the sync handler and pushing the account's notes.
async fn run_watch(state: Arc<StoreState>, ctx: CoreCtx) {
    let mut changes = ctx.client_changes();
    loop {
        let client = changes.borrow_and_update().clone();
        let _attached = match client {
            Some(client) => {
                let Some(owner) = client.user_id().map(ToString::to_string) else {
                    if changes.changed().await.is_err() {
                        return;
                    }
                    continue;
                };
                let attached = attach(&state, &ctx, &client, owner.clone());
                push_login(&state, &ctx, &client, &owner).await;
                Some(attached)
            }
            None => {
                let _order = state.user_notes_order.lock().await;
                state.user_notes_cache.bump_generation();
                state.user_notes_cache.clear();
                ctx.emit(Event::Extras(ExtrasEvt::UserNotes {
                    request: None,
                    notes: Vec::new(),
                }));
                None
            }
        };
        if changes.changed().await.is_err() {
            return;
        }
    }
}

/// Registers the sync echo handler on `client`.
fn attach(state: &Arc<StoreState>, ctx: &CoreCtx, client: &Client, owner: String) -> Attachment {
    let state = Arc::clone(state);
    let ctx = ctx.clone();
    let handle = client.add_event_handler(move |raw: Raw<AnyGlobalAccountDataEvent>| {
        let state = Arc::clone(&state);
        let ctx = ctx.clone();
        let owner = owner.clone();
        async move {
            on_sync(&state, &ctx, &owner, &raw).await;
        }
    });
    Attachment {
        client: client.clone(),
        handle: Some(handle),
    }
}

/// Applies a global account data event from sync when it is the user notes type.
async fn on_sync(
    state: &Arc<StoreState>,
    ctx: &CoreCtx,
    owner: &str,
    raw: &Raw<AnyGlobalAccountDataEvent>,
) {
    if raw.get_field::<String>("type").ok().flatten().as_deref() != Some(USER_NOTES_ACCOUNT_TYPE) {
        return;
    }
    let Ok(Some(content)) = raw.get_field::<Value>("content") else {
        return;
    };
    let parsed = parse_value(&content);
    let before = state.user_notes_cache.generation();
    let _order = state.user_notes_order.lock().await;
    if state.user_notes_cache.generation() != before {
        // A local mutation ran while this echo waited for the lock: the echo is older.
        return;
    }
    if features::logged_in_user(ctx).as_deref() != Some(owner) {
        return;
    }
    // Re-read the local account data store, which may already hold a newer sync event.
    let notes = match ctx.client() {
        Some(client) => match client.account().account_data_raw(account_type()).await {
            Ok(Some(content)) => parse_content(&content).unwrap_or(parsed),
            _ => parsed,
        },
        None => parsed,
    };
    state.user_notes_cache.set(notes.clone());
    let effective = match features::open_for(state, owner.to_owned(), ctx).await {
        Ok(store) => match local_only(&store) {
            Ok(true) => store.user_notes_local().unwrap_or_default(),
            _ => notes,
        },
        Err(_) => notes,
    };
    if features::logged_in_user(ctx).as_deref() != Some(owner) {
        return;
    }
    ctx.emit(Event::Extras(ExtrasEvt::UserNotes {
        request: None,
        notes: to_user_notes(&effective),
    }));
}

/// Pushes the effective notes after login. A device-only account never fetches account data.
async fn push_login(state: &Arc<StoreState>, ctx: &CoreCtx, client: &Client, owner: &str) {
    let _order = state.user_notes_order.lock().await;
    let local = match features::open_for(state, owner.to_owned(), ctx).await {
        Ok(store) => match local_only(&store) {
            Ok(true) => Some(store.user_notes_local().unwrap_or_default()),
            _ => None,
        },
        Err(_) => None,
    };
    let effective = match local {
        Some(notes) => notes,
        None => {
            let account = load_account(client, state, true).await.unwrap_or_default();
            state.user_notes_cache.set(account.clone());
            account
        }
    };
    if features::logged_in_user(ctx).as_deref() != Some(owner) {
        return;
    }
    ctx.emit(Event::Extras(ExtrasEvt::UserNotes {
        request: None,
        notes: to_user_notes(&effective),
    }));
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};
    use tokio::sync::broadcast;
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, Request, Respond, ResponseTemplate};

    use super::*;
    use crate::api::extras::{ExtrasCmd, USER_NOTE_MAX_CHARS, USER_NOTES_TOO_LARGE};
    use crate::api::{ErrorKind, ExtrasEvt, UserId};
    use crate::ctx::AreaHandler;
    use crate::extras::ExtrasHandler;
    use crate::test_util::{self, await_event};

    #[derive(Clone, Default)]
    struct Endpoint {
        stored: Arc<Mutex<Option<Value>>>,
        puts: Arc<Mutex<Vec<Value>>>,
        reject_put: Arc<AtomicBool>,
    }

    struct Answer {
        endpoint: Endpoint,
        put: bool,
    }

    impl Respond for Answer {
        fn respond(&self, request: &Request) -> ResponseTemplate {
            if !self.put {
                let stored = self.endpoint.stored.lock().unwrap().clone();
                return match stored {
                    Some(content) => ResponseTemplate::new(200).set_body_json(content),
                    None => ResponseTemplate::new(404).set_body_json(json!({
                        "errcode": "M_NOT_FOUND",
                        "error": "Account data not found"
                    })),
                };
            }
            if self.endpoint.reject_put.load(AtomicOrdering::SeqCst) {
                return ResponseTemplate::new(500).set_body_json(json!({
                    "errcode": "M_UNKNOWN",
                    "error": "rejected"
                }));
            }
            let content: Value = serde_json::from_slice(&request.body).unwrap();
            *self.endpoint.stored.lock().unwrap() = Some(content.clone());
            self.endpoint.puts.lock().unwrap().push(content);
            ResponseTemplate::new(200).set_body_json(json!({}))
        }
    }

    async fn setup(
        dir: &std::path::Path,
    ) -> (
        MatrixMockServer,
        CoreCtx,
        broadcast::Receiver<Event>,
        Endpoint,
    ) {
        let server = MatrixMockServer::new().await;
        let endpoint = Endpoint::default();
        for put in [true, false] {
            Mock::given(method(if put { "PUT" } else { "GET" }))
                .and(path_regex(
                    r"^/_matrix/client/v3/user/[^/]+/account_data/io\.github\.bygourou\.lattice\.user_notes$",
                ))
                .respond_with(Answer {
                    endpoint: endpoint.clone(),
                    put,
                })
                .mount(server.server())
                .await;
        }
        let (events, rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir), events);
        ctx.set_client(Some(server.client_builder().build().await));
        (server, ctx, rx, endpoint)
    }

    async fn send(
        handler: &ExtrasHandler,
        ctx: &CoreCtx,
        rx: &mut broadcast::Receiver<Event>,
        cmd: ExtrasCmd,
        request: RequestId,
    ) -> Option<Event> {
        handler.handle(cmd, ctx).await;
        await_event(rx, Duration::from_secs(5), move |evt| match evt {
            Event::Extras(ExtrasEvt::UserNotes {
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
    async fn synced_note_is_saved_in_account_data_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, ctx, mut rx, endpoint) = setup(dir.path()).await;
        let handler = ExtrasHandler::default();
        let _ = set_choice(&handler, &ctx, &mut rx, "synced").await;
        let set = RequestId::next();
        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::SetUserNote {
                request: set,
                user: UserId::from("@alice:example.org"),
                note: NoteText("Met at the conference".to_owned()),
            },
            set,
        )
        .await;
        assert_eq!(
            answer,
            Some(Event::Extras(ExtrasEvt::UserNotes {
                request: Some(set),
                notes: vec![UserNote {
                    user: UserId::from("@alice:example.org"),
                    note: NoteText("Met at the conference".to_owned()),
                }],
            }))
        );
        let puts = endpoint.puts.lock().unwrap().clone();
        assert_eq!(
            puts.last()
                .unwrap()
                .get("@alice:example.org")
                .and_then(Value::as_str),
            Some("Met at the conference")
        );

        let get = RequestId::next();
        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::GetUserNotes { request: get },
            get,
        )
        .await;
        assert_eq!(
            answer,
            Some(Event::Extras(ExtrasEvt::UserNotes {
                request: Some(get),
                notes: vec![UserNote {
                    user: UserId::from("@alice:example.org"),
                    note: NoteText("Met at the conference".to_owned()),
                }],
            }))
        );
    }

    #[tokio::test]
    async fn note_too_long_is_refused_without_any_write() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, ctx, mut rx, endpoint) = setup(dir.path()).await;
        let handler = ExtrasHandler::default();
        let set = RequestId::next();
        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::SetUserNote {
                request: set,
                user: UserId::from("@alice:example.org"),
                note: NoteText("x".repeat(USER_NOTE_MAX_CHARS + 1)),
            },
            set,
        )
        .await;
        assert!(
            matches!(
                answer,
                Some(Event::Error {
                    area: Area::Extras,
                    request: Some(r),
                    kind: ErrorKind::Other(_),
                }) if r == set
            ),
            "{answer:?}"
        );
        assert!(endpoint.puts.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn local_only_keeps_notes_in_the_store() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, ctx, mut rx, endpoint) = setup(dir.path()).await;
        let handler = ExtrasHandler::default();
        let choice = RequestId::next();
        handler
            .handle(
                ExtrasCmd::SetChoice {
                    request: choice,
                    choice: ModChoice::UserNotesLocalOnly,
                    value: USER_NOTES_LOCAL.to_owned(),
                },
                &ctx,
            )
            .await;
        let answer = await_event(&mut rx, Duration::from_secs(5), move |evt| match evt {
            Event::Extras(ExtrasEvt::Choices {
                request: Some(r), ..
            }) => *r == choice,
            Event::Error {
                request: Some(r), ..
            } => *r == choice,
            _ => false,
        })
        .await;
        assert!(answer.is_some(), "choice answer missing");
        let set = RequestId::next();
        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::SetUserNote {
                request: set,
                user: UserId::from("@bob:example.org"),
                note: NoteText("Local note".to_owned()),
            },
            set,
        )
        .await;
        assert!(
            matches!(&answer, Some(Event::Extras(ExtrasEvt::UserNotes { notes, .. })) if notes.len() == 1),
            "{answer:?}"
        );
        assert!(endpoint.puts.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn sync_echo_updates_the_notes() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (events, mut rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(server.client_builder().build().await));
        let owner = ctx
            .client()
            .and_then(|client| client.user_id().map(ToString::to_string))
            .expect("a client is logged in");
        let handler = ExtrasHandler::default();
        let _ = set_choice(&handler, &ctx, &mut rx, "synced").await;
        let event = json!({
            "type": USER_NOTES_ACCOUNT_TYPE,
            "content": {"@carol:example.org": "From another device"}
        });
        let raw = Raw::from_json(serde_json::value::to_raw_value(&event).unwrap());
        on_sync(&handler.state, &ctx, &owner, &raw).await;
        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Extras(ExtrasEvt::UserNotes { .. }))
        })
        .await;
        let Some(Event::Extras(ExtrasEvt::UserNotes { notes, .. })) = got else {
            panic!("no notes push: {got:?}");
        };
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].note.0, "From another device");
    }

    async fn set_choice(
        handler: &ExtrasHandler,
        ctx: &CoreCtx,
        rx: &mut broadcast::Receiver<Event>,
        value: &str,
    ) -> Option<Event> {
        let request = RequestId::next();
        handler
            .handle(
                ExtrasCmd::SetChoice {
                    request,
                    choice: ModChoice::UserNotesLocalOnly,
                    value: value.to_owned(),
                },
                &ctx,
            )
            .await;
        await_event(rx, Duration::from_secs(5), move |evt| match evt {
            Event::Extras(ExtrasEvt::Choices {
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
    async fn fresh_install_defaults_to_local_and_uploads_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, ctx, mut rx, endpoint) = setup(dir.path()).await;
        let handler = ExtrasHandler::default();
        let set = RequestId::next();
        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::SetUserNote {
                request: set,
                user: UserId::from("@alice:example.org"),
                note: NoteText("Fresh local note".to_owned()),
            },
            set,
        )
        .await;
        assert!(
            matches!(
                &answer,
                Some(Event::Extras(ExtrasEvt::UserNotes { notes, .. }))
                    if notes.len() == 1 && notes[0].note.0 == "Fresh local note"
            ),
            "{answer:?}"
        );
        assert!(endpoint.puts.lock().unwrap().is_empty());
        assert!(endpoint.stored.lock().unwrap().is_none());
    }

    #[tokio::test]
    async fn failed_local_to_synced_upload_keeps_local_mode_and_notes() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, ctx, mut rx, endpoint) = setup(dir.path()).await;
        let handler = ExtrasHandler::default();
        let answer = set_choice(&handler, &ctx, &mut rx, USER_NOTES_LOCAL).await;
        assert!(
            matches!(answer, Some(Event::Extras(ExtrasEvt::Choices { .. }))),
            "{answer:?}"
        );
        let set = RequestId::next();
        send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::SetUserNote {
                request: set,
                user: UserId::from("@alice:example.org"),
                note: NoteText("Keep me".to_owned()),
            },
            set,
        )
        .await;
        endpoint.reject_put.store(true, AtomicOrdering::SeqCst);
        let answer = set_choice(&handler, &ctx, &mut rx, "synced").await;
        assert!(
            matches!(
                answer,
                Some(Event::Error {
                    area: Area::Extras,
                    ..
                })
            ),
            "{answer:?}"
        );
        // The choice stays local and the local note is still readable.
        let get = RequestId::next();
        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::GetUserNotes { request: get },
            get,
        )
        .await;
        assert!(
            matches!(
                &answer,
                Some(Event::Extras(ExtrasEvt::UserNotes { notes, .. }))
                    if notes.len() == 1 && notes[0].note.0 == "Keep me"
            ),
            "{answer:?}"
        );
        assert!(endpoint.puts.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn switching_does_not_resurrect_cleared_local_notes() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, ctx, mut rx, _endpoint) = setup(dir.path()).await;
        let handler = ExtrasHandler::default();
        let _ = set_choice(&handler, &ctx, &mut rx, USER_NOTES_LOCAL).await;
        let set = RequestId::next();
        send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::SetUserNote {
                request: set,
                user: UserId::from("@bob:example.org"),
                note: NoteText("Old local".to_owned()),
            },
            set,
        )
        .await;
        let _ = set_choice(&handler, &ctx, &mut rx, "synced").await;
        // Delete Bob from the synced notes.
        let clear = RequestId::next();
        send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::SetUserNote {
                request: clear,
                user: UserId::from("@bob:example.org"),
                note: NoteText(String::new()),
            },
            clear,
        )
        .await;
        // Back to local: the local copy must be replaced by the account notes (empty), not
        // resurrect the old local note.
        let _ = set_choice(&handler, &ctx, &mut rx, USER_NOTES_LOCAL).await;
        let get = RequestId::next();
        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::GetUserNotes { request: get },
            get,
        )
        .await;
        assert_eq!(
            answer,
            Some(Event::Extras(ExtrasEvt::UserNotes {
                request: Some(get),
                notes: Vec::new(),
            }))
        );
    }

    #[tokio::test]
    async fn total_account_data_budget_is_enforced() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, ctx, mut rx, endpoint) = setup(dir.path()).await;
        let mut content = serde_json::Map::new();
        for index in 0..12 {
            content.insert(
                format!("@user{index}:example.org"),
                Value::String("x".repeat(6000)),
            );
        }
        *endpoint.stored.lock().unwrap() = Some(Value::Object(content));
        endpoint.puts.lock().unwrap().clear();
        let handler = ExtrasHandler::default();
        let _ = set_choice(&handler, &ctx, &mut rx, "synced").await;
        let set = RequestId::next();
        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::SetUserNote {
                request: set,
                user: UserId::from("@new:example.org"),
                note: NoteText("small".to_owned()),
            },
            set,
        )
        .await;
        assert_eq!(
            answer,
            Some(Event::Error {
                area: Area::Extras,
                request: Some(set),
                kind: ErrorKind::Other(USER_NOTES_TOO_LARGE.to_owned()),
            })
        );
        assert!(endpoint.puts.lock().unwrap().is_empty());
    }

    #[test]
    fn per_note_byte_budget_is_enforced() {
        let note = NoteText("😀".repeat(USER_NOTE_MAX_CHARS));
        assert!(matches!(
            checked_note(&note),
            Err(ExtrasError::UserNotesTooLarge)
        ));
        let small = NoteText("a".repeat(USER_NOTE_MAX_CHARS));
        assert!(checked_note(&small).is_ok());
    }

    #[test]
    fn parse_keeps_only_non_blank_strings() {
        let value = serde_json::json!({
            "@alice:example.org": "Met at the conference",
            "@bob:example.org": "",
            "@carol:example.org": 12,
        });
        let notes = parse_value(&value);
        assert_eq!(
            notes.get("@alice:example.org").map(String::as_str),
            Some("Met at the conference")
        );
        assert!(!notes.contains_key("@bob:example.org"));
        assert!(!notes.contains_key("@carol:example.org"));
    }

    #[test]
    fn note_length_is_checked() {
        let ok = NoteText("x".repeat(USER_NOTE_MAX_CHARS));
        assert_eq!(
            checked_note(&ok).unwrap().map(|s| s.len()),
            Some(USER_NOTE_MAX_CHARS)
        );
        let too_long = NoteText("x".repeat(USER_NOTE_MAX_CHARS + 1));
        assert!(matches!(
            checked_note(&too_long),
            Err(ExtrasError::InvalidUserNote(_))
        ));
        assert_eq!(checked_note(&NoteText("  \n".to_owned())).unwrap(), None);
    }
}
