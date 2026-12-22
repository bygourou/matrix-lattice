//! Key backup (4.6): room keys are uploaded automatically (progress is watched here), and a
//! missing room key is fetched from the backup on demand.
//!
//! Downloads are driven here instead of by the SDK's `AfterDecryptionFailure` strategy: the
//! SDK backs off for a while and then asks again for the same missing key, which turns an old
//! account (whose backup lacks many sessions) into a 404 storm. Lattice asks at most once per
//! `(room, session id)` for a missing key during one app run, retries only transient failures
//! with a growing delay, and retries "no backup yet" keys once a backup is enabled.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use futures_util::StreamExt;
use matrix_sdk::Client;
use matrix_sdk::deserialized_responses::TimelineEventKind;
use matrix_sdk::encryption::backups::{BackupState, UploadState};
use matrix_sdk::encryption::{BackupDownloadStrategy, EncryptionSettings};
use matrix_sdk::event_handler::EventHandlerHandle;
use matrix_sdk::ruma::events::room::encrypted::{
    EncryptedEventScheme, OriginalSyncRoomEncryptedEvent,
};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{OwnedRoomId, RoomId as SdkRoomId};
use matrix_sdk_base::crypto::store::types::RoomKeyCounts;
use tokio::sync::watch;
use tokio::time::Instant;

use super::CryptoError;
use crate::api::{Area, CryptoEvt, ErrorKind, Event, RequestId, RoomId};
use crate::ctx::CoreCtx;

/// How long a UTD download waits before checking whether the key arrived meanwhile (as the SDK
/// does). Zero in tests so they never depend on a sleep.
#[cfg(not(test))]
const DOWNLOAD_DELAY: Duration = Duration::from_millis(100);
#[cfg(test)]
const DOWNLOAD_DELAY: Duration = Duration::ZERO;

/// First backoff after a transient backup download failure.
const BACKOFF_BASE: Duration = Duration::from_secs(30);
/// Longest backoff between two attempts of the same room key.
const BACKOFF_MAX: Duration = Duration::from_secs(15 * 60);
/// Attempts after a transient failure before giving up for this run.
const MAX_ATTEMPTS: u32 = 5;

/// The client encryption settings Lattice wants (W1 passes them to the client builder).
pub fn encryption_settings() -> EncryptionSettings {
    EncryptionSettings {
        // Cross-signing is set up at login so that other devices can verify this one.
        auto_enable_cross_signing: true,
        // Keys are backed up without the user having to set up a backup first.
        auto_enable_backups: true,
        // Lattice drives the downloads itself (see the module comment).
        backup_download_strategy: BackupDownloadStrategy::Manual,
    }
}

/// Key of a backup download: the room and the megolm session.
type DownloadKey = (OwnedRoomId, String);

/// What we know about one `(room, session id)` backup request in this run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Attempt {
    /// A task is checking the key and maybe downloading it.
    InFlight { attempt: u32 },
    /// The room key is now in the local store.
    Available,
    /// The backup has no such key (404): never ask again this run.
    Missing,
    /// No backup decryption key/version is enabled locally: retry once a backup is enabled.
    NoBackup,
    /// A transient failure; retry after `next_at`, up to [`MAX_ATTEMPTS`].
    Failed { attempts: u32, next_at: Instant },
}

/// Per-run state of the backup downloads, shared by the sync hook and the timeline scanner.
#[derive(Debug, Default)]
pub(crate) struct Downloads {
    entries: Mutex<HashMap<DownloadKey, Attempt>>,
}

impl Downloads {
    /// Claims one attempt for `key`; `None` means it must not be asked again now.
    fn claim(&self, key: &DownloadKey) -> Option<u32> {
        let now = Instant::now();
        let mut entries = lock(&self.entries);
        let attempt = match entries.get(key) {
            None => 1,
            Some(
                Attempt::InFlight { .. }
                | Attempt::Available
                | Attempt::Missing
                | Attempt::NoBackup,
            ) => {
                return None;
            }
            Some(Attempt::Failed {
                attempts, next_at, ..
            }) => {
                if *attempts >= MAX_ATTEMPTS || now < *next_at {
                    return None;
                }
                *attempts + 1
            }
        };
        entries.insert(key.clone(), Attempt::InFlight { attempt });
        Some(attempt)
    }

    /// Sets the verdict of one key.
    fn set(&self, key: DownloadKey, attempt: Attempt) {
        lock(&self.entries).insert(key, attempt);
    }

    /// Whether the key is known to be available, for an explicit `DownloadRoomKey` command.
    fn is_available(&self, key: &DownloadKey) -> bool {
        matches!(lock(&self.entries).get(key), Some(Attempt::Available))
    }

    /// Claims every key that had no backup enabled yet, once a backup becomes available.
    fn claim_no_backup(&self) -> Vec<DownloadKey> {
        let mut entries = lock(&self.entries);
        let mut keys = Vec::new();
        for (key, attempt) in entries.iter_mut() {
            if matches!(attempt, Attempt::NoBackup) {
                *attempt = Attempt::InFlight { attempt: 1 };
                keys.push(key.clone());
            }
        }
        keys
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Wait before retrying a transient failure (`attempt` is the number that just failed).
fn backoff(attempt: u32) -> Duration {
    let shift = attempt.saturating_sub(1).min(8);
    let secs = BACKOFF_BASE.as_secs().saturating_mul(1u64 << shift);
    Duration::from_secs(secs).clamp(BACKOFF_BASE, BACKOFF_MAX)
}

/// Handles `CryptoCmd::WatchBackupProgress`. Spawns the watcher and returns at once.
pub(super) async fn watch_progress(ctx: &CoreCtx) {
    start_watcher(ctx.clone());
}

/// Starts the backup download hook at core start: follows the client, attaches the sync UTD
/// hook and watches the backup state.
pub(super) fn start_downloads(ctx: &CoreCtx) {
    let task = tokio::spawn(follow_downloads(ctx.clone()));
    ctx.replace_task("crypto.backup_downloads", task.abort_handle());
}

/// Removes one client's sync handler when dropped (client change, logout or core stop).
struct Registration {
    client: Client,
    handle: Option<EventHandlerHandle>,
}

impl Drop for Registration {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            self.client.remove_event_handler(handle);
        }
    }
}

/// Follows the client changes for the backup download hook.
async fn follow_downloads(ctx: CoreCtx) {
    let mut changes = ctx.client_changes();
    loop {
        let Some(client) = next_client(&mut changes).await else {
            return;
        };
        let registration = register_utd_handler(&client, &ctx);
        let backup_state = tokio::spawn(watch_backup_state(client.clone(), ctx.clone()));
        if changes.changed().await.is_err() {
            backup_state.abort();
            drop(registration);
            return;
        }
        backup_state.abort();
        drop(registration);
    }
}

/// Registers the sync hook that notices encrypted events we cannot decrypt yet. The
/// decryption check runs in the spawned task, after the grace delay, like the SDK task did.
fn register_utd_handler(client: &Client, ctx: &CoreCtx) -> Registration {
    let handle = client.add_event_handler({
        let ctx = ctx.clone();
        move |event: Raw<OriginalSyncRoomEncryptedEvent>, room: matrix_sdk::Room| {
            let ctx = ctx.clone();
            async move {
                let Some(session_id) = session_id_of(&event) else {
                    return;
                };
                request_utd(&ctx, room.room_id(), &session_id, Some(event));
            }
        }
    });
    Registration {
        client: client.clone(),
        handle: Some(handle),
    }
}

/// Retries the keys that failed only because no backup was enabled at the time.
async fn watch_backup_state(client: Client, ctx: CoreCtx) {
    let mut states = client.encryption().backups().state_stream();
    while let Some(state) = states.next().await {
        if matches!(state, Ok(BackupState::Enabled)) {
            for key in ctx.backup_downloads().claim_no_backup() {
                spawn_attempt(ctx.clone(), client.clone(), key, 1, None);
            }
        }
    }
}

/// The session id of a megolm encrypted event, if it is one.
fn session_id_of(event: &Raw<OriginalSyncRoomEncryptedEvent>) -> Option<String> {
    let event = event.deserialize().ok()?;
    match event.content.scheme {
        EncryptedEventScheme::MegolmV1AesSha2(content) => Some(content.session_id),
        _ => None,
    }
}

/// Asks for the backup key of a UTD event, unless this run already decided about that
/// `(room, session id)`. Synchronous: the check and download run in a spawned task.
pub(crate) fn request_utd(
    ctx: &CoreCtx,
    room: &SdkRoomId,
    session_id: &str,
    event: Option<Raw<OriginalSyncRoomEncryptedEvent>>,
) {
    let Some(client) = ctx.client() else {
        return;
    };
    let key = (room.to_owned(), session_id.to_owned());
    let Some(attempt) = ctx.backup_downloads().claim(&key) else {
        return;
    };
    spawn_attempt(ctx.clone(), client, key, attempt, event);
}

/// Runs one download attempt in the background.
fn spawn_attempt(
    ctx: CoreCtx,
    client: Client,
    key: DownloadKey,
    attempt: u32,
    event: Option<Raw<OriginalSyncRoomEncryptedEvent>>,
) {
    tokio::spawn(async move {
        let _ = run_attempt(&ctx, &client, key, attempt, event).await;
    });
}

/// Checks whether the event is still undecryptable and downloads its key from the backup.
async fn run_attempt(
    ctx: &CoreCtx,
    client: &Client,
    key: DownloadKey,
    attempt: u32,
    event: Option<Raw<OriginalSyncRoomEncryptedEvent>>,
) -> Result<bool, matrix_sdk::Error> {
    let downloads = ctx.backup_downloads();
    if !DOWNLOAD_DELAY.is_zero() {
        tokio::time::sleep(DOWNLOAD_DELAY).await;
    }
    if let Some(event) = &event
        && decrypts_now(client, &key.0, event).await
    {
        downloads.set(key, Attempt::Available);
        return Ok(true);
    }
    let result = client
        .encryption()
        .backups()
        .download_room_key(&key.0, &key.1)
        .await;
    finish_attempt(ctx, key, attempt, result.as_ref());
    result
}

/// Whether the event decrypts now (the key arrived while we waited): no download needed.
async fn decrypts_now(
    client: &Client,
    room_id: &OwnedRoomId,
    event: &Raw<OriginalSyncRoomEncryptedEvent>,
) -> bool {
    let Some(room) = client.get_room(room_id) else {
        return false;
    };
    match room.decrypt_event(event, None).await {
        Ok(decrypted) => matches!(decrypted.kind, TimelineEventKind::Decrypted(_)),
        Err(_) => false,
    }
}

/// Records the outcome of one attempt in the cache and logs it.
fn finish_attempt(
    ctx: &CoreCtx,
    key: DownloadKey,
    attempt: u32,
    result: Result<&bool, &matrix_sdk::Error>,
) {
    let next = match result {
        Ok(true) => Attempt::Available,
        Ok(false) => Attempt::NoBackup,
        Err(err) if is_not_found(err) => {
            tracing::debug!(
                room = %key.0,
                session = %key.1,
                "backup has no key for this session"
            );
            Attempt::Missing
        }
        Err(err) => {
            let delay = backoff(attempt);
            tracing::warn!(
                error = %err,
                room = %key.0,
                session = %key.1,
                retry_in_s = delay.as_secs(),
                "room key backup download failed"
            );
            Attempt::Failed {
                attempts: attempt,
                next_at: Instant::now() + delay,
            }
        }
    };
    ctx.backup_downloads().set(key, next);
}

/// Whether an SDK error is the expected 404 of a session the backup does not hold.
fn is_not_found(err: &matrix_sdk::Error) -> bool {
    matches!(
        err,
        matrix_sdk::Error::Http(http)
            if http.client_api_error_kind()
                == Some(&matrix_sdk::ruma::api::error::ErrorKind::NotFound)
    )
}

/// Replaces the running upload watcher of this `Core` with a new one (never two at once).
fn start_watcher(ctx: CoreCtx) {
    let handle = tokio::spawn(run(ctx.clone()));
    ctx.replace_task("crypto.backup", handle.abort_handle());
}

/// Follows the upload of the current client, and of each later client. The task holds a
/// `CoreCtx` and is registered in the core task registry; it waits for the next client after a
/// logout, so it lives as long as the runtime (see contract note on `CoreCtx` task ownership).
async fn run(ctx: CoreCtx) {
    let mut changes = ctx.client_changes();
    loop {
        let Some(client) = next_client(&mut changes).await else {
            return;
        };
        if !follow(&client, &mut changes, &ctx).await {
            return;
        }
    }
}

/// Waits until a client is set (login, restore) and returns it.
async fn next_client(changes: &mut watch::Receiver<Option<Client>>) -> Option<Client> {
    // The read guard is a temporary: it must be released before the next await.
    changes.wait_for(Option::is_some).await.ok()?.clone()
}

/// Emits the upload progress of `client`. Returns `true` when the client changed (follow the
/// new one), `false` when the core stopped.
async fn follow(
    client: &Client,
    changes: &mut watch::Receiver<Option<Client>>,
    ctx: &CoreCtx,
) -> bool {
    let mut progress = client
        .encryption()
        .backups()
        .wait_for_steady_state()
        .subscribe_to_progress();
    let mut last_sent = None;
    let mut total = None;
    loop {
        tokio::select! {
            changed = changes.changed() => return changed.is_ok(),
            // A `None` (sender gone) disables this branch; only a client change ends the watch.
            Some(item) = progress.next() => {
                // A lagged update is skipped; if it was the final `Done`, no event follows.
                if let Some((uploaded, all)) = item
                    .ok()
                    .and_then(|state| progress_step(&state, &mut last_sent, &mut total))
                {
                    ctx.emit(Event::Crypto(CryptoEvt::BackupProgress { uploaded, total: all }));
                }
            }
        }
    }
}

/// `(uploaded, total)` of a room key upload round.
fn counts_to_progress(counts: &RoomKeyCounts) -> (u64, u64) {
    (counts.backed_up as u64, counts.total as u64)
}

/// The progress to emit for one upload state, or `None` to emit nothing. `last` is the last
/// (uploaded, total) sent, to skip repeats; `total` is the total of the current round, which
/// the `Done` state (that carries no counts) reports as `(total, total)`.
fn progress_step(
    state: &UploadState,
    last: &mut Option<(u64, u64)>,
    total: &mut Option<u64>,
) -> Option<(u64, u64)> {
    match state {
        UploadState::Uploading(counts) => {
            let (uploaded, all) = counts_to_progress(counts);
            *total = Some(all);
            if *last == Some((uploaded, all)) {
                return None;
            }
            *last = Some((uploaded, all));
            Some((uploaded, all))
        }
        UploadState::Done => {
            let all = total.take()?;
            *last = None;
            Some((all, all))
        }
        // The round stopped on an error (the SDK retries by itself): `(0, 0)` tells the UI that
        // nothing is being uploaded now, so a stale count is not left on screen.
        UploadState::Error => {
            total.take()?;
            *last = None;
            Some((0, 0))
        }
        // No counts: nothing to report.
        UploadState::Idle => None,
    }
}

/// Handles `CryptoCmd::DownloadRoomKey`: answers `RoomKeyDownloaded` or an error.
pub(super) async fn download_room_key(
    request: RequestId,
    room: RoomId,
    session_id: String,
    ctx: &CoreCtx,
) {
    let Some(client) = ctx.client() else {
        ctx.error(Area::Crypto, Some(request), CryptoError::NoClient.kind());
        return;
    };
    let room_id = match parse_room_id(room.as_str()) {
        Ok(room_id) => room_id,
        Err(msg) => {
            ctx.error(Area::Crypto, Some(request), ErrorKind::Other(msg));
            return;
        }
    };
    let key = (room_id, session_id);
    let Some(attempt) = ctx.backup_downloads().claim(&key) else {
        let found = ctx.backup_downloads().is_available(&key);
        ctx.emit(Event::Crypto(CryptoEvt::RoomKeyDownloaded {
            request,
            found,
        }));
        return;
    };
    match run_attempt(ctx, &client, key, attempt, None).await {
        Ok(found) => ctx.emit(Event::Crypto(CryptoEvt::RoomKeyDownloaded {
            request,
            found,
        })),
        Err(err) => {
            // A missing key is an expected answer from the backup, not a warning.
            if !is_not_found(&err) {
                tracing::warn!(error = %err, "room key download failed");
            }
            ctx.error(Area::Crypto, Some(request), CryptoError::from(err).kind());
        }
    }
}

/// Parses a room id of the contract. The error text is the message for the UI.
fn parse_room_id(room: &str) -> Result<OwnedRoomId, String> {
    matrix_sdk::ruma::RoomId::parse(room).map_err(|err| format!("invalid room id `{room}`: {err}"))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use matrix_sdk::ruma::{OwnedDeviceId, OwnedUserId};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use tokio::sync::broadcast;

    use super::*;
    use crate::test_util::{self, await_event};

    #[test]
    fn encryption_settings_enable_backups_and_manual_downloads() {
        let settings = encryption_settings();

        assert!(settings.auto_enable_cross_signing);
        assert!(settings.auto_enable_backups);
        assert_eq!(
            settings.backup_download_strategy,
            BackupDownloadStrategy::Manual
        );
    }

    #[test]
    fn backoff_grows_until_the_cap() {
        assert_eq!(backoff(1), Duration::from_secs(30));
        assert_eq!(backoff(2), Duration::from_secs(60));
        assert_eq!(backoff(3), Duration::from_secs(120));
        assert_eq!(backoff(5), Duration::from_secs(480));
        assert_eq!(backoff(6), BACKOFF_MAX);
        assert_eq!(backoff(99), BACKOFF_MAX);
    }

    #[test]
    fn download_cache_keeps_negative_and_no_backup_verdicts() {
        let downloads = Downloads::default();
        let key = ("!room:example.org".parse().unwrap(), "session".to_owned());

        assert_eq!(downloads.claim(&key), Some(1));
        downloads.set(key.clone(), Attempt::Missing);
        assert_eq!(downloads.claim(&key), None, "a 404 is never asked again");

        let other = ("!room:example.org".parse().unwrap(), "other".to_owned());
        assert_eq!(downloads.claim(&other), Some(1));
        downloads.set(other.clone(), Attempt::NoBackup);
        assert_eq!(downloads.claim(&other), None);
        assert_eq!(downloads.claim_no_backup(), vec![other.clone()]);
        assert_eq!(downloads.claim(&other), None, "the retry is in flight");
    }

    #[test]
    fn download_cache_backs_off_transient_failures_until_the_cap() {
        let downloads = Downloads::default();
        let key = ("!room:example.org".parse().unwrap(), "session".to_owned());
        let now = Instant::now();

        downloads.set(
            key.clone(),
            Attempt::Failed {
                attempts: 1,
                next_at: now + Duration::from_secs(60),
            },
        );
        assert_eq!(downloads.claim(&key), None, "still in the backoff");

        downloads.set(
            key.clone(),
            Attempt::Failed {
                attempts: 1,
                next_at: now,
            },
        );
        assert_eq!(downloads.claim(&key), Some(2));

        downloads.set(
            key.clone(),
            Attempt::Failed {
                attempts: MAX_ATTEMPTS,
                next_at: now,
            },
        );
        assert_eq!(downloads.claim(&key), None, "gave up for this run");
    }

    #[test]
    fn counts_to_progress_maps_backed_up_and_total() {
        let counts = RoomKeyCounts {
            total: 10,
            backed_up: 4,
        };

        assert_eq!(counts_to_progress(&counts), (4, 10));
        assert_eq!(
            counts_to_progress(&RoomKeyCounts {
                total: 0,
                backed_up: 0,
            }),
            (0, 0)
        );
    }

    fn uploading(backed_up: usize, total: usize) -> UploadState {
        UploadState::Uploading(RoomKeyCounts { total, backed_up })
    }

    #[test]
    fn progress_step_skips_repeated_counts() {
        let (mut last, mut total) = (None, None);

        assert_eq!(
            progress_step(&uploading(4, 10), &mut last, &mut total),
            Some((4, 10))
        );
        assert_eq!(
            progress_step(&uploading(4, 10), &mut last, &mut total),
            None
        );
        assert_eq!(
            progress_step(&uploading(5, 10), &mut last, &mut total),
            Some((5, 10))
        );
    }

    #[test]
    fn progress_step_done_after_uploading_emits_total() {
        let (mut last, mut total) = (None, None);
        progress_step(&uploading(4, 10), &mut last, &mut total);

        assert_eq!(
            progress_step(&UploadState::Done, &mut last, &mut total),
            Some((10, 10))
        );
        // The round is over: a second Done has nothing to report.
        assert_eq!(
            progress_step(&UploadState::Done, &mut last, &mut total),
            None
        );
    }

    #[test]
    fn progress_step_done_without_round_emits_nothing() {
        let (mut last, mut total) = (None, None);

        assert_eq!(
            progress_step(&UploadState::Done, &mut last, &mut total),
            None
        );
    }

    #[test]
    fn progress_step_idle_and_error_without_round_emit_nothing() {
        let (mut last, mut total) = (None, None);

        assert_eq!(
            progress_step(&UploadState::Idle, &mut last, &mut total),
            None
        );
        assert_eq!(
            progress_step(&UploadState::Error, &mut last, &mut total),
            None
        );
    }

    #[test]
    fn progress_step_error_during_a_round_reports_nothing_running() {
        let (mut last, mut total) = (None, None);
        progress_step(&uploading(1, 2), &mut last, &mut total);

        assert_eq!(
            progress_step(&UploadState::Error, &mut last, &mut total),
            Some((0, 0))
        );
        assert_eq!(
            progress_step(&UploadState::Idle, &mut last, &mut total),
            None
        );
        // The retry of the same round is reported again.
        assert_eq!(
            progress_step(&uploading(1, 2), &mut last, &mut total),
            Some((1, 2))
        );
    }

    #[test]
    fn parse_room_id_rejects_non_room_ids() {
        assert!(parse_room_id("!room:example.org").is_ok());
        assert!(parse_room_id("#alias:example.org").is_err());
        assert!(parse_room_id("not a room").is_err());
    }

    #[tokio::test]
    async fn download_room_key_fails_without_client() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, mut rx) = broadcast::channel(8);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), tx);
        let request = RequestId::next();

        download_room_key(
            request,
            RoomId::from("!room:example.org"),
            "session".to_owned(),
            &ctx,
        )
        .await;

        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Error { area: Area::Crypto, request: Some(got), .. } if *got == request)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Crypto,
                request: Some(request),
                kind: ErrorKind::Auth,
            })
        );
    }

    #[tokio::test]
    async fn backup_run_survives_logout() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (events, _rx) = broadcast::channel(8);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(server.client_builder().build().await));
        let mut task = tokio::spawn(run(ctx.clone()));
        // Let the watcher subscribe to the client and to the upload progress.
        tokio::task::yield_now().await;

        ctx.set_client(None);
        let finished = tokio::time::timeout(Duration::from_millis(300), &mut task).await;

        // Logout only ends the current client's upload watch: the task waits for the next login.
        assert!(finished.is_err(), "the backup watcher ended at logout");
        task.abort();
    }

    #[tokio::test]
    async fn download_room_key_reports_not_found_without_backup() {
        let server = MatrixMockServer::new().await;
        let user: OwnedUserId = "@alice:localhost".parse().unwrap();
        let device: OwnedDeviceId = "DEVICEID".into();
        // A restored session has an olm machine; with no backup key stored, the SDK answers
        // `Ok(false)` without any request to the server.
        let client = server
            .client_builder()
            .logged_in_with_token("1234".to_owned(), user, device)
            .build()
            .await;
        let dir = tempfile::tempdir().unwrap();
        let (events, mut rx) = broadcast::channel(8);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(client));
        let request = RequestId::next();

        download_room_key(
            request,
            RoomId::from("!room:example.org"),
            "session".to_owned(),
            &ctx,
        )
        .await;

        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Crypto(CryptoEvt::RoomKeyDownloaded { request: got, .. }) if *got == request)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Crypto(CryptoEvt::RoomKeyDownloaded {
                request,
                found: false,
            }))
        );
    }

    #[tokio::test]
    async fn download_404_is_requested_once_and_cached_missing() {
        use matrix_sdk::ruma::OwnedRoomId;
        use serde_json::json;
        use wiremock::matchers::{method, path_regex};
        use wiremock::{Mock, ResponseTemplate};

        use crate::crypto::recovery;
        use crate::crypto::status::Nudge;
        use crate::crypto::test_support::{AccountData, ctx_with_client, logged_in};

        let dir = tempfile::tempdir().unwrap();
        let (server, client, _data) = logged_in(AccountData::default()).await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client.clone()));
        recovery::enable(RequestId::next(), None, &Nudge::default(), &ctx).await;
        while rx.try_recv().is_ok() {}

        Mock::given(method("GET"))
            .and(path_regex(r"^/_matrix/client/v3/room_keys/keys/"))
            .respond_with(ResponseTemplate::new(404).set_body_json(json!({
                "errcode": "M_NOT_FOUND",
                "error": "No room_keys found"
            })))
            .expect(1)
            .mount(server.server())
            .await;

        let room: OwnedRoomId = "!room:example.org".parse().unwrap();
        let key = (room, "session".to_owned());
        let attempt = ctx.backup_downloads().claim(&key);
        assert_eq!(attempt, Some(1));
        let result = run_attempt(&ctx, &client, key.clone(), 1, None).await;

        assert!(result.is_err(), "the server answered 404");
        assert_eq!(
            ctx.backup_downloads().claim(&key),
            None,
            "the missing key must not be asked again in this run"
        );
        server.verify().await;
    }
}
