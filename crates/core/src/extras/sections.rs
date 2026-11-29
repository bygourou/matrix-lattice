//! The hidden room list sections of the account (W10 room list sections): the filter chips the user
//! hides. A UI setting: the core stores it and tells the UI, and publishes it nowhere else.
//! Setting a section works whether the RoomListSections feature is on or not. The handler in
//! `mod.rs` only dispatches here.

use std::sync::Arc;

use crate::api::extras::RoomListSection;
use crate::api::{Area, Event, ExtrasEvt, RequestId};
use crate::ctx::CoreCtx;

use super::error::ExtrasError;
use super::features::{StoreState, account_store, blocking};

/// Handles `ExtrasCmd::GetRoomListSections`: answers with the hidden sections.
pub(super) async fn get(state: &Arc<StoreState>, request: RequestId, ctx: &CoreCtx) {
    let result = read(state, ctx).await;
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::SetRoomListSection`: stores the visibility of one section, then answers
/// with the hidden sections after the change.
pub(super) async fn set(
    state: &Arc<StoreState>,
    request: RequestId,
    section: RoomListSection,
    visible: bool,
    ctx: &CoreCtx,
) {
    let result = write_then_read(state, section, visible, ctx).await;
    answer(request, result, ctx);
}

/// The hidden sections of the logged-in account.
async fn read(state: &Arc<StoreState>, ctx: &CoreCtx) -> Result<Vec<RoomListSection>, ExtrasError> {
    let store = account_store(state, ctx).await?;
    blocking(move || store.hidden_sections()).await
}

/// Stores the visibility of one section and returns the hidden sections after the change.
async fn write_then_read(
    state: &Arc<StoreState>,
    section: RoomListSection,
    visible: bool,
    ctx: &CoreCtx,
) -> Result<Vec<RoomListSection>, ExtrasError> {
    let store = account_store(state, ctx).await?;
    blocking(move || {
        store.set_section_visible(section, visible)?;
        store.hidden_sections()
    })
    .await
}

/// Emits the answer to a request, or the error the UI can show.
fn answer(request: RequestId, result: Result<Vec<RoomListSection>, ExtrasError>, ctx: &CoreCtx) {
    match result {
        Ok(hidden) => ctx.emit(Event::Extras(ExtrasEvt::RoomListSections {
            request: Some(request),
            hidden,
        })),
        Err(err) => ctx.error(Area::Extras, Some(request), err.kind()),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use tokio::sync::broadcast;

    use super::*;
    use crate::api::ExtrasCmd;
    use crate::ctx::AreaHandler;
    use crate::extras::ExtrasHandler;
    use crate::ports::CoreConfig;
    use crate::test_util::{self, await_event};

    /// A context over `config`, and the receiver for the events it emits.
    fn ctx_with(config: CoreConfig) -> (CoreCtx, broadcast::Receiver<Event>) {
        let (events, rx) = broadcast::channel(64);
        (CoreCtx::new(config, events), rx)
    }

    /// The answer to `request`: a `RoomListSections` answer or an error carrying the request.
    async fn next_answer(rx: &mut broadcast::Receiver<Event>, request: RequestId) -> Option<Event> {
        await_event(rx, Duration::from_secs(5), move |evt| match evt {
            Event::Extras(ExtrasEvt::RoomListSections {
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
    async fn set_hidden_then_get_lists_it() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(test_util::test_config(dir.path()));
        ctx.set_client(Some(server.client_builder().build().await));
        let handler = ExtrasHandler::default();
        let set = RequestId::next();

        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::SetRoomListSection {
                request: set,
                section: RoomListSection::Unreads,
                visible: false,
            },
            set,
        )
        .await;
        assert_eq!(
            answer,
            Some(Event::Extras(ExtrasEvt::RoomListSections {
                request: Some(set),
                hidden: vec![RoomListSection::Unreads],
            }))
        );

        let get = RequestId::next();
        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::GetRoomListSections { request: get },
            get,
        )
        .await;
        assert_eq!(
            answer,
            Some(Event::Extras(ExtrasEvt::RoomListSections {
                request: Some(get),
                hidden: vec![RoomListSection::Unreads],
            }))
        );
    }

    #[tokio::test]
    async fn set_visible_removes_it() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(test_util::test_config(dir.path()));
        ctx.set_client(Some(server.client_builder().build().await));
        let handler = ExtrasHandler::default();
        let hide = RequestId::next();
        send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::SetRoomListSection {
                request: hide,
                section: RoomListSection::People,
                visible: false,
            },
            hide,
        )
        .await;
        let show = RequestId::next();

        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::SetRoomListSection {
                request: show,
                section: RoomListSection::People,
                visible: true,
            },
            show,
        )
        .await;

        assert_eq!(
            answer,
            Some(Event::Extras(ExtrasEvt::RoomListSections {
                request: Some(show),
                hidden: Vec::new(),
            }))
        );
    }

    #[tokio::test]
    async fn login_pushes_hidden_sections() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let dir = tempfile::tempdir().unwrap();
        // The config is shared by both contexts: the same data dir and the same keyring.
        let config = test_util::test_config(dir.path());
        // An earlier session hides the Unreads section.
        let (ctx, mut rx) = ctx_with(config.clone());
        ctx.set_client(Some(client.clone()));
        let hide = RequestId::next();
        let answer = send(
            &ExtrasHandler::default(),
            &ctx,
            &mut rx,
            ExtrasCmd::SetRoomListSection {
                request: hide,
                section: RoomListSection::Unreads,
                visible: false,
            },
            hide,
        )
        .await;
        assert!(answer.is_some(), "no answer to set");

        // A new session of the same account: the watcher pushes the hidden sections at login.
        let (ctx, mut rx) = ctx_with(config);
        let handler = ExtrasHandler::default();
        handler.start(&ctx);
        ctx.set_client(Some(client));
        crate::extras::features::warm_account_store(&handler.state, &ctx).await;

        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::RoomListSections { request: None, .. })
            )
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Extras(ExtrasEvt::RoomListSections {
                request: None,
                hidden: vec![RoomListSection::Unreads],
            }))
        );
    }

    #[tokio::test]
    async fn logout_pushes_no_hidden_section() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(test_util::test_config(dir.path()));
        let handler = ExtrasHandler::default();
        handler.start(&ctx);
        ctx.set_client(Some(server.client_builder().build().await));
        crate::extras::features::warm_account_store(&handler.state, &ctx).await;
        // The watcher pushes the login state first.
        let login = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::RoomListSections { request: None, .. })
            )
        })
        .await;
        assert!(login.is_some(), "no login push of the room list sections");

        ctx.set_client(None);

        let logout = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::RoomListSections { request: None, hidden })
                    if hidden.is_empty()
            )
        })
        .await;
        assert_eq!(
            logout,
            Some(Event::Extras(ExtrasEvt::RoomListSections {
                request: None,
                hidden: Vec::new(),
            }))
        );
    }
}
