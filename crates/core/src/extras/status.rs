//! The forced presence of the account (W10 status control): Automatic, or Online, Away, Busy or
//! Offline, chosen from the own avatar. The mode is stored per account whether the StatusControl
//! feature is on or not, and pushed at login so the UI can re-apply it. The handler in `mod.rs` only
//! dispatches here.

use std::sync::Arc;

use crate::api::extras::StatusMode;
use crate::api::{Area, Event, ExtrasEvt, RequestId};
use crate::ctx::CoreCtx;

use super::error::ExtrasError;
use super::features::{self, StoreState};
use super::store::ExtrasStore;

/// Handles `ExtrasCmd::GetStatusMode`: answers with the forced mode.
pub(super) async fn get(state: &Arc<StoreState>, request: RequestId, ctx: &CoreCtx) {
    let result = for_account(state, ctx, |store| store.status_mode()).await;
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::SetStatusMode`: stores the mode, then answers with the mode after the change.
pub(super) async fn set(
    state: &Arc<StoreState>,
    request: RequestId,
    mode: StatusMode,
    ctx: &CoreCtx,
) {
    let result = for_account(state, ctx, move |store| {
        store.set_status_mode(mode)?;
        store.status_mode()
    })
    .await;
    answer(request, result, ctx);
}

/// The mode pushed at login, `None` when the store cannot read it: the mode is not pushed, with a
/// warning, and the other pushes of the login still happen. Automatic would drop a stored forced mode.
pub(super) fn login_mode(store: &ExtrasStore) -> Option<StatusMode> {
    match store.status_mode() {
        Ok(mode) => Some(mode),
        Err(err) => {
            tracing::warn!(error = %err, "status mode unreadable at login");
            None
        }
    }
}

/// Runs `f` on a blocking thread with the store of the logged-in account. The store is opened for
/// `owner`, the account the work starts for, so the write is bound to `owner` by construction: a
/// switch of account during the write cannot reach the new account's file. It only makes the answer
/// `NoAccount`, when the account changed during the work: the answer must not go to another account.
pub(super) async fn for_account<T, F>(
    state: &Arc<StoreState>,
    ctx: &CoreCtx,
    f: F,
) -> Result<T, ExtrasError>
where
    F: FnOnce(&ExtrasStore) -> Result<T, ExtrasError> + Send + 'static,
    T: Send + 'static,
{
    let owner = features::logged_in_user(ctx).ok_or(ExtrasError::NoAccount)?;
    let store = features::open_for(state, owner.clone(), ctx).await?;
    let value = features::blocking(move || f(&store)).await?;
    if features::logged_in_user(ctx).as_deref() != Some(owner.as_str()) {
        return Err(ExtrasError::NoAccount);
    }
    Ok(value)
}

/// Emits the answer to a request, or the error the UI can show.
fn answer(request: RequestId, result: Result<StatusMode, ExtrasError>, ctx: &CoreCtx) {
    match result {
        Ok(mode) => ctx.emit(Event::Extras(ExtrasEvt::StatusMode {
            request: Some(request),
            mode,
        })),
        Err(err) => ctx.error(Area::Extras, Some(request), err.kind()),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use tokio::sync::broadcast;

    use super::*;
    use crate::api::ExtrasCmd;
    use crate::ctx::AreaHandler;
    use crate::extras::ExtrasHandler;
    use crate::extras::store::{passphrase, store_path};
    use crate::ports::{CoreConfig, SecretStore};
    use crate::test_util::{self, MemorySecrets, await_event};

    /// A config in `dir` whose keyring holds a passphrase that does not open the account's store:
    /// the store file was written with another key.
    fn unreadable_config(dir: &Path, user_id: &str) -> CoreConfig {
        let secrets = Arc::new(MemorySecrets::default());
        secrets
            .set(
                &format!("{user_id}/extras-passphrase"),
                "passphrase-in-keyring",
            )
            .unwrap();
        let config = CoreConfig {
            secrets: secrets.clone() as Arc<dyn SecretStore>,
            ..test_util::test_config(dir)
        };
        let path = store_path(&config.data_dir, user_id);
        drop(ExtrasStore::open(&path, "passphrase-of-another-store").unwrap());
        config
    }

    /// A context over `config`, and the receiver for the events it emits.
    fn ctx_with(config: CoreConfig) -> (CoreCtx, broadcast::Receiver<Event>) {
        let (events, rx) = broadcast::channel(64);
        (CoreCtx::new(config, events), rx)
    }

    /// The answer to `request`: a `StatusMode` answer or an error carrying the request.
    async fn next_answer(rx: &mut broadcast::Receiver<Event>, request: RequestId) -> Option<Event> {
        await_event(rx, Duration::from_secs(5), move |evt| match evt {
            Event::Extras(ExtrasEvt::StatusMode {
                request: Some(r), ..
            }) => *r == request,
            Event::Error {
                request: Some(r), ..
            } => *r == request,
            _ => false,
        })
        .await
    }

    /// Handles `cmd` and returns its answer.
    async fn send(
        handler: &ExtrasHandler,
        ctx: &CoreCtx,
        rx: &mut broadcast::Receiver<Event>,
        cmd: ExtrasCmd,
        request: RequestId,
    ) -> Option<Event> {
        handler.handle(cmd, ctx).await;
        next_answer(rx, request).await
    }

    #[tokio::test]
    async fn mode_defaults_to_automatic() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(test_util::test_config(dir.path()));
        ctx.set_client(Some(server.client_builder().build().await));
        let get = RequestId::next();

        let answer = send(
            &ExtrasHandler::default(),
            &ctx,
            &mut rx,
            ExtrasCmd::GetStatusMode { request: get },
            get,
        )
        .await;

        assert_eq!(
            answer,
            Some(Event::Extras(ExtrasEvt::StatusMode {
                request: Some(get),
                mode: StatusMode::Automatic,
            }))
        );
    }

    #[tokio::test]
    async fn set_then_get_keeps_mode() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(test_util::test_config(dir.path()));
        ctx.set_client(Some(server.client_builder().build().await));
        let handler = ExtrasHandler::default();
        let set = RequestId::next();

        // The StatusControl feature stays off: the mode is stored anyway.
        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::SetStatusMode {
                request: set,
                mode: StatusMode::Busy,
            },
            set,
        )
        .await;
        assert_eq!(
            answer,
            Some(Event::Extras(ExtrasEvt::StatusMode {
                request: Some(set),
                mode: StatusMode::Busy,
            }))
        );

        let get = RequestId::next();
        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::GetStatusMode { request: get },
            get,
        )
        .await;
        assert_eq!(
            answer,
            Some(Event::Extras(ExtrasEvt::StatusMode {
                request: Some(get),
                mode: StatusMode::Busy,
            }))
        );
    }

    #[tokio::test]
    async fn get_needs_an_account() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(test_util::test_config(dir.path()));
        let get = RequestId::next();

        let answer = send(
            &ExtrasHandler::default(),
            &ctx,
            &mut rx,
            ExtrasCmd::GetStatusMode { request: get },
            get,
        )
        .await;

        assert_eq!(
            answer,
            Some(Event::Error {
                area: Area::Extras,
                request: Some(get),
                kind: crate::api::ErrorKind::Auth,
            })
        );
    }

    #[tokio::test]
    async fn login_pushes_stored_mode() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let dir = tempfile::tempdir().unwrap();
        // The config is shared by both contexts: the same data dir and the same keyring.
        let config = test_util::test_config(dir.path());
        // An earlier session forces the offline mode.
        let (ctx, mut rx) = ctx_with(config.clone());
        ctx.set_client(Some(client.clone()));
        let set = RequestId::next();
        let answer = send(
            &ExtrasHandler::default(),
            &ctx,
            &mut rx,
            ExtrasCmd::SetStatusMode {
                request: set,
                mode: StatusMode::Offline,
            },
            set,
        )
        .await;
        assert!(answer.is_some(), "no answer to set");

        // A new session of the same account: the watcher pushes the mode at login.
        let (ctx, mut rx) = ctx_with(config);
        let handler = ExtrasHandler::default();
        handler.start(&ctx);
        ctx.set_client(Some(client));
        features::warm_account_store(&handler.state, &ctx).await;

        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::StatusMode { request: None, .. })
            )
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Extras(ExtrasEvt::StatusMode {
                request: None,
                mode: StatusMode::Offline,
            }))
        );
    }

    #[tokio::test]
    async fn switch_during_write_answers_no_account_and_writes_owner_store() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let owner = client.user_id().unwrap().to_string();
        let dir = tempfile::tempdir().unwrap();
        let config = test_util::test_config(dir.path());
        let (ctx, _rx) = ctx_with(config.clone());
        ctx.set_client(Some(client));
        let state = Arc::new(StoreState::default());
        // The work logs the account out, then writes: the write is bound to the owner's store.
        let during = ctx.clone();
        let result = for_account(&state, &ctx, move |store| {
            during.set_client(None);
            store.set_status_mode(StatusMode::Busy)?;
            store.status_mode()
        })
        .await;
        assert!(matches!(result, Err(ExtrasError::NoAccount)));

        let key = passphrase(ctx.secrets().as_ref(), &owner, true).unwrap();
        let store = ExtrasStore::open(&store_path(&config.data_dir, &owner), &key).unwrap();
        assert_eq!(store.status_mode().unwrap(), StatusMode::Busy);
    }

    #[tokio::test]
    async fn status_commands_report_unreadable_store() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let user_id = client.user_id().unwrap().to_string();
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(unreadable_config(dir.path(), &user_id));
        ctx.set_client(Some(client));
        let handler = ExtrasHandler::default();
        let get = RequestId::next();
        let set = RequestId::next();

        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::GetStatusMode { request: get },
            get,
        )
        .await;
        assert_eq!(
            answer,
            Some(Event::Error {
                area: Area::Extras,
                request: Some(get),
                kind: crate::api::ErrorKind::Crypto,
            })
        );

        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::SetStatusMode {
                request: set,
                mode: StatusMode::Busy,
            },
            set,
        )
        .await;
        assert_eq!(
            answer,
            Some(Event::Error {
                area: Area::Extras,
                request: Some(set),
                kind: crate::api::ErrorKind::Crypto,
            })
        );
    }

    #[tokio::test]
    async fn set_status_mode_needs_an_account() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(test_util::test_config(dir.path()));
        let set = RequestId::next();

        let answer = send(
            &ExtrasHandler::default(),
            &ctx,
            &mut rx,
            ExtrasCmd::SetStatusMode {
                request: set,
                mode: StatusMode::Busy,
            },
            set,
        )
        .await;

        assert_eq!(
            answer,
            Some(Event::Error {
                area: Area::Extras,
                request: Some(set),
                kind: crate::api::ErrorKind::Auth,
            })
        );
    }

    #[tokio::test]
    async fn login_without_readable_status_pushes_no_status_mode() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let user_id = client.user_id().unwrap().to_string();
        let dir = tempfile::tempdir().unwrap();
        let config = test_util::test_config(dir.path());
        // The store opens, but its stored mode is a blob, which the text read refuses. Only that
        // read fails: the other login reads are not affected.
        let key = passphrase(config.secrets.as_ref(), &user_id, false).unwrap();
        let store = ExtrasStore::open(&store_path(&config.data_dir, &user_id), &key).unwrap();
        store
            .with_conn(|conn| {
                conn.execute(
                    "INSERT INTO settings (key, value) VALUES ('status_mode', X'00')",
                    [],
                )
            })
            .unwrap();
        drop(store);

        let (ctx, mut rx) = ctx_with(config);
        let handler = ExtrasHandler::default();
        handler.start(&ctx);
        ctx.set_client(Some(client));
        features::warm_account_store(&handler.state, &ctx).await;

        // The status push comes after the room list sections push, in the same burst: once the
        // sections push is seen, the burst is queued and any status push is among it.
        let sections = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::RoomListSections { request: None, .. })
            )
        })
        .await;
        assert!(sections.is_some(), "no login push of the sections");
        let mut rest = Vec::new();
        while let Ok(evt) = rx.try_recv() {
            rest.push(evt);
        }
        assert!(
            !rest
                .iter()
                .any(|evt| matches!(evt, Event::Extras(ExtrasEvt::StatusMode { .. }))),
            "a status push from an unreadable mode: {rest:?}"
        );
    }

    #[tokio::test]
    async fn logout_pushes_automatic_mode() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(test_util::test_config(dir.path()));
        let handler = ExtrasHandler::default();
        handler.start(&ctx);
        ctx.set_client(Some(client));
        features::warm_account_store(&handler.state, &ctx).await;
        // The watcher pushes the login state first.
        let login = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::StatusMode { request: None, .. })
            )
        })
        .await;
        assert!(login.is_some(), "no login push of the status mode");
        let set = RequestId::next();
        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::SetStatusMode {
                request: set,
                mode: StatusMode::Away,
            },
            set,
        )
        .await;
        assert!(answer.is_some(), "no answer to set");

        ctx.set_client(None);

        let logout = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::StatusMode {
                    request: None,
                    mode: StatusMode::Automatic,
                })
            )
        })
        .await;
        assert_eq!(
            logout,
            Some(Event::Extras(ExtrasEvt::StatusMode {
                request: None,
                mode: StatusMode::Automatic,
            }))
        );
    }
}
