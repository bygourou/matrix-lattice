//! User notes (W10): private notes about people, kept in account data (synced across the user's
//! devices, not end-to-end encrypted) or, with the device-only choice on, in the extras store. The
//! handler in `mod.rs` only dispatches here.

use std::collections::BTreeMap;
use std::sync::Arc;

use matrix_sdk::Client;
use matrix_sdk::event_handler::EventHandlerHandle;
use matrix_sdk::ruma::events::{
    AnyGlobalAccountDataEvent, AnyGlobalAccountDataEventContent, GlobalAccountDataEventType,
};
use matrix_sdk::ruma::serde::Raw;
use serde_json::Value;

use crate::api::extras::{
    ModChoice, NoteText, USER_NOTE_MAX_CHARS, USER_NOTES_ACCOUNT_TYPE, USER_NOTES_LOCAL, UserNote,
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
/// last read or received from sync.
#[derive(Debug, Default)]
pub(super) struct Cache(std::sync::Mutex<Notes>);

impl Cache {
    fn get(&self) -> Notes {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn set(&self, notes: Notes) {
        *self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = notes;
    }

    fn clear(&self) {
        self.set(Notes::new());
    }
}

/// Handles `ExtrasCmd::GetUserNotes`: answers with the active notes (local or synced).
pub(super) async fn get(state: &Arc<StoreState>, request: RequestId, ctx: &CoreCtx) {
    match effective_notes(state, ctx, true).await {
        Ok(notes) => answer(request, Ok(notes), ctx),
        Err(err) => answer(request, Err(err), ctx),
    }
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
    Ok(Some(note.0.clone()))
}

/// Stores the note of `user` in the active storage and returns the active notes after the change.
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
        match &note {
            Some(text) => {
                notes.insert(user.as_str().to_owned(), text.clone());
            }
            None => {
                notes.remove(user.as_str());
            }
        }
        store.set_user_notes_local(&notes)?;
        to_user_notes(&notes)
    } else {
        let client = ctx.client().ok_or(ExtrasError::NoAccount)?;
        let mut notes = load_account(&client, state, true).await?;
        match &note {
            Some(text) => {
                notes.insert(user.as_str().to_owned(), text.clone());
            }
            None => {
                notes.remove(user.as_str());
            }
        }
        write_account(&client, &notes).await?;
        state.user_notes_cache.set(notes.clone());
        to_user_notes(&notes)
    };
    if features::logged_in_user(ctx).as_deref() != Some(owner.as_str()) {
        return Err(ExtrasError::NoAccount);
    }
    Ok(result)
}

/// Called after the UserNotesLocalOnly choice changed: copies notes to the newly active store on a
/// best-effort basis, then pushes the active notes.
pub(super) async fn local_only_changed(state: &Arc<StoreState>, ctx: &CoreCtx, local: bool) {
    let result = local_only_migrate(state, ctx, local).await;
    match result {
        Ok(notes) => ctx.emit(Event::Extras(ExtrasEvt::UserNotes {
            request: None,
            notes,
        })),
        Err(err) => {
            tracing::warn!(error = %err, "user notes storage switch failed");
        }
    }
}

/// Copies notes between the two stores when the storage choice flips, without dropping any.
async fn local_only_migrate(
    state: &Arc<StoreState>,
    ctx: &CoreCtx,
    local: bool,
) -> Result<Vec<UserNote>, ExtrasError> {
    let _order = state.user_notes_order.lock().await;
    let owner = features::logged_in_user(ctx).ok_or(ExtrasError::NoAccount)?;
    let store = features::open_for(state, owner.clone(), ctx).await?;
    let notes = if local {
        let mut local_notes = store.user_notes_local()?;
        let account = match ctx.client() {
            Some(client) => load_account(&client, state, true).await.unwrap_or_default(),
            None => state.user_notes_cache.get(),
        };
        local_notes.extend(account);
        store.set_user_notes_local(&local_notes)?;
        local_notes
    } else {
        let local_notes = store.user_notes_local()?;
        let mut account = match ctx.client() {
            Some(client) => load_account(&client, state, true).await?,
            None => state.user_notes_cache.get(),
        };
        if !local_notes.is_empty() {
            account.extend(local_notes);
            if let Some(client) = ctx.client() {
                if let Err(err) = write_account(&client, &account).await {
                    tracing::warn!(error = %err, "user notes could not be copied to account data");
                }
            }
            state.user_notes_cache.set(account.clone());
        }
        account
    };
    if features::logged_in_user(ctx).as_deref() != Some(owner.as_str()) {
        return Err(ExtrasError::NoAccount);
    }
    Ok(to_user_notes(&notes))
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
async fn write_account(client: &Client, notes: &Notes) -> Result<(), ExtrasError> {
    let map: serde_json::Map<String, Value> = notes
        .iter()
        .map(|(user, note)| (user.clone(), Value::String(note.clone())))
        .collect();
    let value = Value::Object(map);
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
    if features::logged_in_user(ctx).as_deref() != Some(owner) {
        return;
    }
    let notes = parse_value(&content);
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

/// Pushes the effective notes after login.
async fn push_login(state: &Arc<StoreState>, ctx: &CoreCtx, client: &Client, owner: &str) {
    let account = load_account(client, state, true).await.unwrap_or_default();
    state.user_notes_cache.set(account.clone());
    let effective = match features::open_for(state, owner.to_owned(), ctx).await {
        Ok(store) => match local_only(&store) {
            Ok(true) => store.user_notes_local().unwrap_or_default(),
            _ => account,
        },
        Err(_) => account,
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
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};
    use tokio::sync::broadcast;
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, Request, Respond, ResponseTemplate};

    use super::*;
    use crate::api::extras::{ExtrasCmd, USER_NOTE_MAX_CHARS};
    use crate::api::{ErrorKind, ExtrasEvt, UserId};
    use crate::ctx::AreaHandler;
    use crate::extras::ExtrasHandler;
    use crate::test_util::{self, await_event};

    #[derive(Clone, Default)]
    struct Endpoint {
        stored: Arc<Mutex<Option<Value>>>,
        puts: Arc<Mutex<Vec<Value>>>,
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
        let state = Arc::new(StoreState::default());
        let event = json!({
            "type": USER_NOTES_ACCOUNT_TYPE,
            "content": {"@carol:example.org": "From another device"}
        });
        let raw = Raw::from_json(serde_json::value::to_raw_value(&event).unwrap());
        on_sync(&state, &ctx, &owner, &raw).await;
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
