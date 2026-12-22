//! Settings area (W7). The handler only dispatches; features live in sibling files.

mod account_sync;
mod breadcrumbs;
mod error;
mod invite_rules;
mod store;

pub use error::SettingsError;
pub use store::SettingsStore;

use std::sync::Arc;

use crate::api::settings::SettingLevel;
use crate::api::{Area, Event, RequestId, SettingsCmd, SettingsEvt};
use crate::ctx::{AreaHandler, CoreCtx};

use account_sync::AccountSync;
use breadcrumbs::Breadcrumbs;
use invite_rules::InviteSync;

/// Name of the device settings file, in the data directory.
pub(crate) const FILE_NAME: &str = "settings.json";

/// Handles [`SettingsCmd`]. The store itself lives in [`CoreCtx::settings`], shared with
/// the areas that read settings at startup.
#[derive(Debug, Default)]
pub struct SettingsHandler {
    /// Account settings sync with the server (started with the store).
    account: Arc<AccountSync>,
    /// The invite rules sync ("who can invite me"), started with the handler.
    invites: Arc<InviteSync>,
    /// The recently viewed rooms (Spotlight breadcrumbs), written after a debounce.
    breadcrumbs: Arc<Breadcrumbs>,
}

impl SettingsHandler {
    /// The shared store (opened by [`CoreCtx::settings`]), with the account sync started.
    async fn open_store(&self, ctx: &CoreCtx) -> Result<Arc<SettingsStore>, SettingsError> {
        let store = ctx.settings().await?;
        self.account.ensure_started(ctx, Arc::clone(&store));
        Ok(store)
    }

    /// Reads the invite rules from the server and records the state the UI is given.
    async fn invite_read(&self, ctx: &CoreCtx) -> Result<invite_rules::Rules, SettingsError> {
        let client = ctx.client().ok_or(SettingsError::NoSession)?;
        self.invites.ensure_started(ctx);
        let rules = invite_rules::read(&client).await?;
        self.invites.record(rules.block_all);
        Ok(rules)
    }

    /// Blocks or allows every invite. The change is announced only if the server content
    /// changed and the UI does not have it yet (the sync echo may have announced it).
    async fn invite_write(
        &self,
        ctx: &CoreCtx,
        block: bool,
    ) -> Result<Option<SettingsEvt>, SettingsError> {
        let client = ctx.client().ok_or(SettingsError::NoSession)?;
        self.invites.ensure_started(ctx);
        let changed = invite_rules::write(&client, block).await?;
        let fresh = self.invites.record(block);
        Ok((changed && fresh).then_some(SettingsEvt::InviteRulesChanged { block_all: block }))
    }

    /// Runs `op` on the store in a blocking task. The store's lock and the file IO never run
    /// on an async worker, and no lock guard is held across an await.
    async fn run<T: Send + 'static>(
        &self,
        ctx: &CoreCtx,
        op: impl FnOnce(&SettingsStore) -> T + Send + 'static,
    ) -> Result<T, SettingsError> {
        let store = self.open_store(ctx).await?;
        tokio::task::spawn_blocking(move || op(&store))
            .await
            .map_err(task_failed)
    }

    /// Sets `key`, returning the `Changed` event when the value changed.
    async fn set(
        &self,
        ctx: &CoreCtx,
        key: String,
        level: SettingLevel,
        value: serde_json::Value,
    ) -> Result<Option<SettingsEvt>, SettingsError> {
        let (event_key, event_level, event_value) = (key.clone(), level.clone(), value.clone());
        let changed = match level {
            SettingLevel::Account => self.write_account(ctx, &key, Some(value)).await?,
            level => {
                self.run(ctx, move |store| store.set(&level, &key, value))
                    .await??
            }
        };
        if let Some(client) = ctx
            .client()
            .filter(|_| changed && event_level == SettingLevel::Device)
        {
            crate::crypto::on_device_setting(ctx, &client, &event_key, Some(&event_value));
        }
        Ok(changed.then_some(SettingsEvt::Changed {
            key: event_key,
            level: event_level,
            value: Some(event_value),
        }))
    }

    /// Removes `key`, returning the `Changed` event when it was present.
    async fn unset(
        &self,
        ctx: &CoreCtx,
        key: String,
        level: SettingLevel,
    ) -> Result<Option<SettingsEvt>, SettingsError> {
        let (event_key, event_level) = (key.clone(), level.clone());
        let changed = match level {
            SettingLevel::Account => self.write_account(ctx, &key, None).await?,
            level => {
                self.run(ctx, move |store| store.unset(&level, &key))
                    .await??
            }
        };
        if let Some(client) = ctx
            .client()
            .filter(|_| changed && event_level == SettingLevel::Device)
        {
            crate::crypto::on_device_setting(ctx, &client, &event_key, None);
        }
        Ok(changed.then_some(SettingsEvt::Changed {
            key: event_key,
            level: event_level,
            value: None,
        }))
    }

    /// Writes an account setting (`None` removes it): the store, then the server. The write is
    /// pending until the server echoes it. A failed push rolls the store and the pending write
    /// back (with a `Changed` for the store when it moved) and fails the command.
    async fn write_account(
        &self,
        ctx: &CoreCtx,
        key: &str,
        value: Option<serde_json::Value>,
    ) -> Result<bool, SettingsError> {
        let store = self.open_store(ctx).await?;
        let recorded = self.account.record(key, value.clone());
        let write_key = key.to_owned();
        let written = self
            .run(ctx, move |store| {
                let previous = store.get(&SettingLevel::Account, &write_key);
                let changed = match value {
                    Some(value) => store.set(&SettingLevel::Account, &write_key, value),
                    None => store.unset(&SettingLevel::Account, &write_key),
                };
                changed.map(|changed| (changed, previous))
            })
            .await
            .and_then(|written| written);
        let (changed, previous) = match written {
            Ok(written) => written,
            Err(err) => {
                self.account.restore(key, recorded);
                return Err(err);
            }
        };
        if let Err(err) = self.account.push(ctx, &store).await {
            self.account.restore(key, recorded);
            let (back_key, back) = (key.to_owned(), previous.clone());
            let restored = self
                .run(ctx, move |store| match back {
                    Some(value) => store.set(&SettingLevel::Account, &back_key, value),
                    None => store.unset(&SettingLevel::Account, &back_key),
                })
                .await
                .and_then(|restored| restored);
            if let Ok(true) = restored {
                ctx.emit(Event::Settings(SettingsEvt::Changed {
                    key: key.to_owned(),
                    level: SettingLevel::Account,
                    value: previous,
                }));
            }
            return Err(err);
        }
        Ok(changed)
    }
}

/// Maps a failed blocking task (panic or cancellation) to an I/O error.
pub(crate) fn task_failed(err: tokio::task::JoinError) -> SettingsError {
    SettingsError::Io(err.to_string())
}

/// Reads a boolean device-level setting from the settings file under `data_dir`, before any
/// core runs (the app needs the window settings before it opens its window). Blocking.
/// `default` when the setting is unset, not a boolean, or the file cannot be read (logged).
pub fn read_device_bool(data_dir: &std::path::Path, key: &str, default: bool) -> bool {
    read_device_value(data_dir, key)
        .and_then(|value| value.as_bool())
        .unwrap_or(default)
}

/// Reads a device-level setting from the settings file under `data_dir`, before any core runs.
/// Blocking. `None` when the setting is unset or the file cannot be read (logged).
pub fn read_device_value(data_dir: &std::path::Path, key: &str) -> Option<serde_json::Value> {
    match SettingsStore::open(data_dir.join(FILE_NAME)) {
        Ok(store) => store.get(&SettingLevel::Device, key),
        Err(err) => {
            tracing::warn!(%err, key, "settings file unreadable, using the default");
            None
        }
    }
}

/// Reads a boolean device-level setting, `default` when it is unset, not a boolean, or the
/// store cannot be opened (logged).
pub async fn device_bool(ctx: &CoreCtx, key: &'static str, default: bool) -> bool {
    level_bool(ctx, SettingLevel::Device, key, default).await
}

/// Reads a boolean account-level setting (the local copy of the synced account data), with the
/// same fallbacks as [`device_bool`].
pub async fn account_bool(ctx: &CoreCtx, key: &'static str, default: bool) -> bool {
    level_bool(ctx, SettingLevel::Account, key, default).await
}

/// Reads a boolean setting of `level`, `default` when it is unset, not a boolean, or the store
/// cannot be opened (logged).
async fn level_bool(ctx: &CoreCtx, level: SettingLevel, key: &'static str, default: bool) -> bool {
    let store = match ctx.settings().await {
        Ok(store) => store,
        Err(err) => {
            tracing::warn!(%err, key, "settings store unavailable, using the default");
            return default;
        }
    };
    tokio::task::spawn_blocking(move || store.get(&level, key))
        .await
        .ok()
        .flatten()
        .and_then(|value| value.as_bool())
        .unwrap_or(default)
}

impl AreaHandler for SettingsHandler {
    type Cmd = SettingsCmd;

    /// Opens the store and starts the account sync without waiting for a command, so it
    /// runs from login on.
    fn start(&self, ctx: &CoreCtx) {
        self.invites.ensure_started(ctx);
        let account = Arc::clone(&self.account);
        let task_ctx = ctx.clone();
        let task = tokio::spawn(async move {
            match task_ctx.settings().await {
                Ok(store) => account.ensure_started(&task_ctx, store),
                Err(err) => tracing::warn!(error = %err, "settings store failed to open at start"),
            }
        });
        ctx.replace_task("settings.start", task.abort_handle());
    }

    async fn handle(&self, cmd: SettingsCmd, ctx: &CoreCtx) {
        match cmd {
            SettingsCmd::Ping { request } => {
                ctx.emit(Event::Settings(SettingsEvt::Pong { request }))
            }
            SettingsCmd::Get {
                request,
                key,
                level,
            } => {
                let (lookup_key, lookup_level) = (key.clone(), level.clone());
                let result = self
                    .run(ctx, move |store| store.get(&lookup_level, &lookup_key))
                    .await
                    .map(|value| SettingsEvt::Value {
                        request,
                        key,
                        level,
                        value,
                    });
                answer(ctx, request, result);
            }
            SettingsCmd::Set {
                request,
                key,
                level,
                value,
            } => {
                let result = self.set(ctx, key, level, value).await;
                answer_write(ctx, request, result);
            }
            SettingsCmd::Unset {
                request,
                key,
                level,
            } => {
                let result = self.unset(ctx, key, level).await;
                answer_write(ctx, request, result);
            }
            SettingsCmd::GetAll { request, level } => {
                let lookup_level = level.clone();
                let result = self
                    .run(ctx, move |store| store.all(&lookup_level))
                    .await
                    .map(|values| SettingsEvt::All {
                        request,
                        level,
                        values,
                    });
                answer(ctx, request, result);
            }
            SettingsCmd::GetInviteRules { request } => {
                let result = self
                    .invite_read(ctx)
                    .await
                    .map(|rules| SettingsEvt::InviteRules {
                        request,
                        supported: rules.supported,
                        block_all: rules.block_all,
                    });
                answer(ctx, request, result);
            }
            SettingsCmd::SetInviteRulesBlockAll { request, block } => {
                let result = self.invite_write(ctx, block).await;
                answer_write(ctx, request, result);
            }
            SettingsCmd::GetBreadcrumbs { request } => {
                let result = self.breadcrumbs.get(request, ctx).await;
                answer(ctx, request, result);
            }
            SettingsCmd::RecordRecentlyViewed { room } => {
                if let Err(err) = self.breadcrumbs.record(room, ctx).await {
                    tracing::warn!(error = %err, "recording the viewed room failed");
                }
            }
        }
    }
}

/// Emits the answer of a read, or its failure tagged with the request.
fn answer(ctx: &CoreCtx, request: RequestId, result: Result<SettingsEvt, SettingsError>) {
    match result {
        Ok(evt) => ctx.emit(Event::Settings(evt)),
        Err(err) => fail(ctx, request, &err),
    }
}

/// Emits the answer of a write: `Changed` when something changed, then `Done`, which every
/// write gets exactly once. A failure is the one answer instead (`Event::Error`, no `Done`).
fn answer_write(
    ctx: &CoreCtx,
    request: RequestId,
    result: Result<Option<SettingsEvt>, SettingsError>,
) {
    match result {
        Ok(changed) => {
            if let Some(evt) = changed {
                ctx.emit(Event::Settings(evt));
            }
            ctx.emit(Event::Settings(SettingsEvt::Done { request }));
        }
        Err(err) => fail(ctx, request, &err),
    }
}

/// Emits `Event::Error` for a failed command.
fn fail(ctx: &CoreCtx, request: RequestId, err: &SettingsError) {
    tracing::warn!(error = %err, "settings command failed");
    ctx.error(Area::Settings, Some(request), err.kind());
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs;
    use std::time::Duration;

    use serde_json::json;

    use crate::Core;
    use crate::api::settings::SettingLevel;
    use crate::api::{Command, ErrorKind};
    use crate::test_util::{self, await_event};

    use super::*;

    #[tokio::test]
    async fn device_bool_reads_value_or_default() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = CoreCtx::new(
            test_util::test_config(dir.path()),
            tokio::sync::broadcast::Sender::new(16),
        );
        let key = crate::api::settings::EXCLUDE_INSECURE_DEVICES;
        assert!(!device_bool(&ctx, key, false).await);

        let store = ctx.settings().await.unwrap();
        store.set(&SettingLevel::Device, key, json!(true)).unwrap();
        assert!(device_bool(&ctx, key, false).await);

        store.set(&SettingLevel::Device, key, json!("yes")).unwrap();
        assert!(!device_bool(&ctx, key, false).await);
    }

    #[tokio::test]
    async fn handler_set_emits_changed_then_get_returns_value() {
        let dir = tempfile::tempdir().unwrap();
        let handle = Core::start(test_util::test_config(dir.path()));
        let mut rx = handle.subscribe();
        let set = RequestId::next();
        let get = RequestId::next();

        handle
            .send(Command::Settings(SettingsCmd::Set {
                request: set,
                key: "theme".to_owned(),
                level: SettingLevel::Device,
                value: json!("dark"),
            }))
            .unwrap();
        let changed = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Settings(SettingsEvt::Changed { .. }))
        })
        .await;

        assert_eq!(
            changed,
            Some(Event::Settings(SettingsEvt::Changed {
                key: "theme".to_owned(),
                level: SettingLevel::Device,
                value: Some(json!("dark")),
            }))
        );

        handle
            .send(Command::Settings(SettingsCmd::Get {
                request: get,
                key: "theme".to_owned(),
                level: SettingLevel::Device,
            }))
            .unwrap();
        let value = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Settings(SettingsEvt::Value { request, .. }) if *request == get)
        })
        .await;

        assert_eq!(
            value,
            Some(Event::Settings(SettingsEvt::Value {
                request: get,
                key: "theme".to_owned(),
                level: SettingLevel::Device,
                value: Some(json!("dark")),
            }))
        );
    }

    #[test]
    fn read_device_bool_reads_the_file_or_falls_back() {
        let dir = tempfile::tempdir().unwrap();
        assert!(read_device_bool(dir.path(), "a", true));
        let store = SettingsStore::open(dir.path().join(FILE_NAME)).unwrap();
        store.set(&SettingLevel::Device, "a", json!(false)).unwrap();
        assert!(!read_device_bool(dir.path(), "a", true));
        fs::write(dir.path().join(FILE_NAME), "{ not json").unwrap();
        assert!(read_device_bool(dir.path(), "a", true));
    }

    #[test]
    fn read_device_value_reads_the_file_or_none() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read_device_value(dir.path(), "langs"), None);
        let store = SettingsStore::open(dir.path().join(FILE_NAME)).unwrap();
        store
            .set(&SettingLevel::Device, "langs", json!(["en_US"]))
            .unwrap();
        assert_eq!(
            read_device_value(dir.path(), "langs"),
            Some(json!(["en_US"]))
        );
    }

    #[tokio::test]
    async fn handler_corrupt_file_emits_error_for_request() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        fs::create_dir_all(&data).unwrap();
        fs::write(data.join(FILE_NAME), "{ not json").unwrap();
        let handle = Core::start(test_util::test_config(dir.path()));
        let mut rx = handle.subscribe();
        let request = RequestId::next();

        handle
            .send(Command::Settings(SettingsCmd::GetAll {
                request,
                level: SettingLevel::Device,
            }))
            .unwrap();
        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Error { area: Area::Settings, request: Some(got), .. } if *got == request)
        })
        .await;

        assert!(
            matches!(
                got,
                Some(Event::Error {
                    area: Area::Settings,
                    request: Some(got),
                    kind: ErrorKind::Other(_),
                }) if got == request
            ),
            "{got:?}"
        );
        assert_eq!(
            fs::read_to_string(data.join(FILE_NAME)).unwrap(),
            "{ not json"
        );
    }

    #[tokio::test]
    async fn handler_get_all_answers_with_every_value() {
        let dir = tempfile::tempdir().unwrap();
        let handle = Core::start(test_util::test_config(dir.path()));
        let mut rx = handle.subscribe();
        let request = RequestId::next();

        handle
            .send(Command::Settings(SettingsCmd::Set {
                request: RequestId::next(),
                key: "zoom".to_owned(),
                level: SettingLevel::Device,
                value: json!(2),
            }))
            .unwrap();
        await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Settings(SettingsEvt::Changed { .. }))
        })
        .await;
        handle
            .send(Command::Settings(SettingsCmd::GetAll {
                request,
                level: SettingLevel::Device,
            }))
            .unwrap();
        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Settings(SettingsEvt::All { request: got, .. }) if *got == request)
        })
        .await;

        assert_eq!(
            got,
            Some(Event::Settings(SettingsEvt::All {
                request,
                level: SettingLevel::Device,
                values: BTreeMap::from([("zoom".to_owned(), json!(2))]),
            }))
        );
    }

    /// A context whose events are read back from the returned receiver.
    fn recording_ctx(
        dir: &tempfile::TempDir,
    ) -> (CoreCtx, tokio::sync::broadcast::Receiver<Event>) {
        let (events, rx) = tokio::sync::broadcast::channel(8);
        (CoreCtx::new(test_util::test_config(dir.path()), events), rx)
    }

    #[tokio::test]
    async fn unchanged_write_emits_done_without_changed() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = recording_ctx(&dir);
        let request = RequestId::next();

        answer_write(&ctx, request, Ok(None));

        assert_eq!(
            rx.try_recv().unwrap(),
            Event::Settings(SettingsEvt::Done { request })
        );
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn changed_write_emits_changed_then_done() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = recording_ctx(&dir);
        let request = RequestId::next();
        let changed = SettingsEvt::Changed {
            key: "zoom".to_owned(),
            level: SettingLevel::Device,
            value: Some(json!(3)),
        };

        answer_write(&ctx, request, Ok(Some(changed.clone())));

        assert_eq!(rx.try_recv().unwrap(), Event::Settings(changed));
        assert_eq!(
            rx.try_recv().unwrap(),
            Event::Settings(SettingsEvt::Done { request })
        );
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn failed_write_answers_with_error_only() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = recording_ctx(&dir);
        let request = RequestId::next();

        answer_write(&ctx, request, Err(SettingsError::Io("disk".to_owned())));

        assert_eq!(
            rx.try_recv().unwrap(),
            Event::Error {
                area: Area::Settings,
                request: Some(request),
                kind: ErrorKind::Other("settings file I/O failed: disk".to_owned()),
            }
        );
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn handler_set_answers_done_after_changed() {
        let dir = tempfile::tempdir().unwrap();
        let handle = Core::start(test_util::test_config(dir.path()));
        let mut rx = handle.subscribe();
        let request = RequestId::next();

        handle
            .send(Command::Settings(SettingsCmd::Set {
                request,
                key: "theme".to_owned(),
                level: SettingLevel::Device,
                value: json!("dark"),
            }))
            .unwrap();
        let changed = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Settings(SettingsEvt::Changed { .. }))
        })
        .await;
        let done = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Settings(SettingsEvt::Done { request: got }) if *got == request)
        })
        .await;

        assert!(changed.is_some(), "no Changed event");
        assert_eq!(done, Some(Event::Settings(SettingsEvt::Done { request })));
    }
}
