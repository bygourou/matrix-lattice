//! Test helper of the extras: a handler with a logged-in account, for the tests of the mods.
//!
//! ```ignore
//! let mut account = logged_in().await;
//! account.turn_on(FeatureId::TextReplace).await;
//! let answer = account.send(|request| TextReplaceCmd::List { request }).await;
//! ```

use std::time::Duration;

use matrix_sdk::test_utils::mocks::MatrixMockServer;
use tokio::sync::broadcast;

use super::ExtrasHandler;
use super::features::{account_store, warm_account_store};
use crate::api::extras::FeatureId;
use crate::api::{Command, Event, ExtrasCmd, ExtrasEvt, RequestId};
use crate::ctx::{AreaHandler, CoreCtx};
use crate::extras::ExtrasStore;
use crate::test_util::{await_event, test_config};

/// How long an event is waited for.
// Longer than the usual 5 s: a login opens an encrypted store, seconds in a debug build under load.
const TIMEOUT: Duration = Duration::from_secs(30);

/// A started handler, the account logged in on it, and the events it sent.
pub(super) struct LoggedIn {
    /// The handler: its state is `handler.state`.
    pub(super) handler: ExtrasHandler,
    /// The context, to reach the keyring (`ctx.secrets()`) or log another client in.
    pub(super) ctx: CoreCtx,
    /// The homeserver of the account.
    pub(super) server: MatrixMockServer,
    events: broadcast::Receiver<Event>,
    _dir: tempfile::TempDir,
}

/// Logs an account in on a started handler, with an empty store. The login pushes are not read
/// yet: [`LoggedIn::pushed`] finds them.
pub(super) async fn logged_in() -> LoggedIn {
    let server = MatrixMockServer::new().await;
    let dir = tempfile::tempdir().expect("a temporary directory");
    let (sender, events) = broadcast::channel(1024);
    let ctx = CoreCtx::new(test_config(dir.path()), sender);
    let handler = ExtrasHandler::default();
    handler.start(&ctx);
    ctx.set_client(Some(server.client_builder().build().await));
    warm_account_store(&handler.state, &ctx).await;
    LoggedIn {
        handler,
        ctx,
        server,
        events,
        _dir: dir,
    }
}

impl LoggedIn {
    /// The open store of the account.
    pub(super) async fn store(&self) -> std::sync::Arc<ExtrasStore> {
        account_store(&self.handler.state, &self.ctx)
            .await
            .expect("the store opens")
    }

    /// Switches a feature on.
    pub(super) async fn turn_on(&mut self, feature: FeatureId) {
        let answer = self
            .send(|request| {
                Command::Extras(ExtrasCmd::SetFeature {
                    request,
                    feature,
                    enabled: true,
                })
            })
            .await;
        assert!(
            matches!(answer, Event::Extras(ExtrasEvt::Features { .. })),
            "{feature:?} was not switched on: {answer:?}"
        );
    }

    /// Handles a command and returns its answer: the event, or the error, that carries its
    /// request. The events before it are dropped.
    pub(super) async fn send<C: Into<Command>>(
        &mut self,
        command: impl FnOnce(RequestId) -> C,
    ) -> Event {
        let request = RequestId::next();
        let command = command(request).into();
        let shown = format!("{command:?}");
        let Command::Extras(command) = command else {
            panic!("not a command of the extras: {shown}");
        };
        self.handler.handle(command, &self.ctx).await;
        let wanted = serde_json::to_value(request).expect("a request");
        await_event(&mut self.events, TIMEOUT, |event| {
            request_of(event).as_ref() == Some(&wanted)
        })
        .await
        .unwrap_or_else(|| panic!("no answer to {shown}"))
    }

    /// The next event that `wanted` accepts. The events before it are dropped.
    pub(super) async fn pushed(&mut self, wanted: impl Fn(&Event) -> bool) -> Event {
        await_event(&mut self.events, TIMEOUT, wanted)
            .await
            .expect("the event was not pushed")
    }

    /// Logs the account out.
    pub(super) fn log_out(&self) {
        self.ctx.set_client(None);
    }

    /// Logs the account in again, after [`LoggedIn::log_out`].
    pub(super) async fn log_in(&self) {
        let client = self.server.client_builder().build().await;
        self.ctx.set_client(Some(client));
    }
}

/// The request an event carries, whatever its type: the first `request` field under its variants.
fn request_of(event: &Event) -> Option<serde_json::Value> {
    let mut value = serde_json::to_value(event).ok()?;
    loop {
        let fields = value.as_object_mut()?;
        if let Some(request) = fields.remove("request") {
            return Some(request);
        }
        // `{"Extras": {"Mod": {"TextReplace": {"Rules": {..}}}}}`: one key per enum.
        if fields.len() != 1 {
            return None;
        }
        value = fields.values_mut().next()?.take();
    }
}
