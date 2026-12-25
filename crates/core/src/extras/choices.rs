//! The choices of the mods (W10): a value among a few, stored per account, for a mod whose
//! feature may be off (the BlurMedia scope). The value is stored whether the feature is on or not,
//! and pushed at login so the UI can apply it. The handler in `mod.rs` only dispatches here.

use std::sync::Arc;

use crate::api::extras::ModChoice;
use crate::api::{Area, Event, ExtrasEvt, RequestId};
use crate::ctx::CoreCtx;

use super::error::ExtrasError;
use super::features::StoreState;
use super::mods::{Account, ModHooks};
use super::status::for_account;
use super::store::ExtrasStore;

/// The value of each choice, in [`ModChoice::ALL`] order.
type Choices = Vec<(ModChoice, String)>;

/// Handles `ExtrasCmd::GetChoices`: answers with the value of every choice.
pub(super) async fn get(state: &Arc<StoreState>, request: RequestId, ctx: &CoreCtx) {
    let result = for_account(state, ctx, read_all).await;
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::SetChoice`: stores the value, then answers with every choice after the
/// change. A value the choice does not allow is answered with an error, and nothing is stored.
pub(super) async fn set(
    state: &Arc<StoreState>,
    request: RequestId,
    choice: ModChoice,
    value: String,
    ctx: &CoreCtx,
) {
    if choice == ModChoice::UserNotesLocalOnly {
        if !choice.values().contains(&value.as_str()) {
            answer(
                request,
                Err(ExtrasError::InvalidChoice(
                    "the value is not allowed for this choice",
                )),
                ctx,
            );
            return;
        }
        let local = value == crate::api::extras::USER_NOTES_LOCAL;
        let result = match super::user_notes::set_local_only(state, ctx, local).await {
            Ok(()) => for_account(state, ctx, read_all).await,
            Err(err) => Err(err),
        };
        answer(request, result, ctx);
        return;
    }
    let result = for_account(state, ctx, move |store| {
        store.set_choice(choice, &value)?;
        read_all(store)
    })
    .await;
    answer(request, result, ctx);
}

/// The state of the choices: none.
#[derive(Debug, Default)]
pub(super) struct Mod;

impl ModHooks for Mod {
    async fn login(&self, account: &Account) {
        if let Some(choices) = account.read("mod choices", read_all).await {
            account.push(event(None, choices));
        }
    }

    fn logout(&self, ctx: &CoreCtx) {
        ctx.emit(event(None, Vec::new()));
    }
}

/// The `Choices` event, answering `request` or pushed when it is `None`.
fn event(request: Option<RequestId>, choices: Choices) -> Event {
    Event::Extras(ExtrasEvt::Choices { request, choices })
}

/// The value of every choice of the account.
fn read_all(store: &ExtrasStore) -> Result<Choices, ExtrasError> {
    ModChoice::ALL
        .into_iter()
        .map(|choice| Ok((choice, store.choice(choice)?)))
        .collect()
}

/// Emits the answer to a request, or the error the UI can show.
fn answer(request: RequestId, result: Result<Choices, ExtrasError>, ctx: &CoreCtx) {
    match result {
        Ok(choices) => ctx.emit(event(Some(request), choices)),
        Err(err) => ctx.error(Area::Extras, Some(request), err.kind()),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use tokio::sync::broadcast;

    use crate::api::ExtrasCmd;
    use crate::ctx::AreaHandler;
    use crate::extras::ExtrasHandler;
    use crate::test_util::{self, await_event};

    use super::*;

    /// A context over `config`, and the receiver for the events it emits.
    fn ctx_with(dir: &Path) -> (CoreCtx, broadcast::Receiver<Event>) {
        let (events, rx) = broadcast::channel(64);
        (CoreCtx::new(test_util::test_config(dir), events), rx)
    }

    /// The answer to `request`: a `Choices` answer or an error carrying the request.
    async fn next_answer(rx: &mut broadcast::Receiver<Event>, request: RequestId) -> Option<Event> {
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

    fn defaults() -> Choices {
        vec![
            (ModChoice::BlurMediaScope, "everywhere".to_owned()),
            (
                ModChoice::PreloadOnHoverAggressiveness,
                "balanced".to_owned(),
            ),
            (ModChoice::PlaybackSpeedDefault, "1".to_owned()),
            (ModChoice::PlaybackSpeedRemember, "off".to_owned()),
            (ModChoice::PlaybackSpeedLast, "1".to_owned()),
            (ModChoice::UserNotesLocalOnly, "local".to_owned()),
        ]
    }

    #[tokio::test]
    async fn choices_default_when_none_stored() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(dir.path());
        ctx.set_client(Some(server.client_builder().build().await));
        let get = RequestId::next();

        let answer = send(
            &ExtrasHandler::default(),
            &ctx,
            &mut rx,
            ExtrasCmd::GetChoices { request: get },
            get,
        )
        .await;

        assert_eq!(
            answer,
            Some(Event::Extras(ExtrasEvt::Choices {
                request: Some(get),
                choices: defaults(),
            }))
        );
    }

    #[tokio::test]
    async fn set_then_get_keeps_the_choice() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(dir.path());
        ctx.set_client(Some(server.client_builder().build().await));
        let handler = ExtrasHandler::default();
        let set = RequestId::next();

        // The BlurMedia feature stays off: the choice is stored anyway.
        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::SetChoice {
                request: set,
                choice: ModChoice::BlurMediaScope,
                value: "non-dm".to_owned(),
            },
            set,
        )
        .await;
        assert_eq!(
            answer,
            Some(Event::Extras(ExtrasEvt::Choices {
                request: Some(set),
                choices: vec![
                    (ModChoice::BlurMediaScope, "non-dm".to_owned()),
                    (
                        ModChoice::PreloadOnHoverAggressiveness,
                        "balanced".to_owned()
                    ),
                    (ModChoice::PlaybackSpeedDefault, "1".to_owned()),
                    (ModChoice::PlaybackSpeedRemember, "off".to_owned()),
                    (ModChoice::PlaybackSpeedLast, "1".to_owned()),
                    (ModChoice::UserNotesLocalOnly, "local".to_owned()),
                ],
            }))
        );

        let get = RequestId::next();
        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::GetChoices { request: get },
            get,
        )
        .await;
        assert_eq!(
            answer,
            Some(Event::Extras(ExtrasEvt::Choices {
                request: Some(get),
                choices: vec![
                    (ModChoice::BlurMediaScope, "non-dm".to_owned()),
                    (
                        ModChoice::PreloadOnHoverAggressiveness,
                        "balanced".to_owned()
                    ),
                    (ModChoice::PlaybackSpeedDefault, "1".to_owned()),
                    (ModChoice::PlaybackSpeedRemember, "off".to_owned()),
                    (ModChoice::PlaybackSpeedLast, "1".to_owned()),
                    (ModChoice::UserNotesLocalOnly, "local".to_owned()),
                ],
            }))
        );
    }

    #[tokio::test]
    async fn set_refuses_an_unknown_value() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(dir.path());
        ctx.set_client(Some(server.client_builder().build().await));
        let handler = ExtrasHandler::default();
        let set = RequestId::next();

        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::SetChoice {
                request: set,
                choice: ModChoice::BlurMediaScope,
                value: "nowhere".to_owned(),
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
                    kind: crate::api::ErrorKind::Other(_),
                }) if r == set
            ),
            "{answer:?}"
        );

        let get = RequestId::next();
        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::GetChoices { request: get },
            get,
        )
        .await;
        assert_eq!(
            answer,
            Some(Event::Extras(ExtrasEvt::Choices {
                request: Some(get),
                choices: defaults(),
            }))
        );
    }

    #[tokio::test]
    async fn choices_need_an_account() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(dir.path());
        let get = RequestId::next();
        let set = RequestId::next();
        let handler = ExtrasHandler::default();

        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::GetChoices { request: get },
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

        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::SetChoice {
                request: set,
                choice: ModChoice::BlurMediaScope,
                value: "non-dm".to_owned(),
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
}
