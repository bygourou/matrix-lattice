//! Key backup (4.6): room keys are uploaded automatically (progress is watched here), and a
//! missing room key is fetched from the backup on demand.

use futures_util::StreamExt;
use matrix_sdk::Client;
use matrix_sdk::encryption::backups::UploadState;
use matrix_sdk::encryption::{BackupDownloadStrategy, EncryptionSettings};
use matrix_sdk::ruma::OwnedRoomId;
use matrix_sdk_base::crypto::store::types::RoomKeyCounts;
use tokio::sync::watch;

use super::CryptoError;
use crate::api::{Area, CryptoEvt, ErrorKind, Event, RequestId, RoomId};
use crate::ctx::CoreCtx;

/// The client encryption settings Lattice wants (W1 passes them to the client builder).
pub fn encryption_settings() -> EncryptionSettings {
    EncryptionSettings {
        // Cross-signing is set up at login so that other devices can verify this one.
        auto_enable_cross_signing: true,
        // Keys are backed up without the user having to set up a backup first.
        auto_enable_backups: true,
        // Missing keys are fetched only when a message fails to decrypt, not on every sync.
        backup_download_strategy: BackupDownloadStrategy::AfterDecryptionFailure,
    }
}

/// Handles `CryptoCmd::WatchBackupProgress`. Spawns the watcher and returns at once.
pub(super) async fn watch_progress(ctx: &CoreCtx) {
    start_watcher(ctx.clone());
}

/// Replaces the running watcher of this `Core` with a new one (never two at once).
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
    match client
        .encryption()
        .backups()
        .download_room_key(&room_id, &session_id)
        .await
    {
        Ok(found) => ctx.emit(Event::Crypto(CryptoEvt::RoomKeyDownloaded {
            request,
            found,
        })),
        Err(err) => {
            tracing::warn!(error = %err, "room key download failed");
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
    fn encryption_settings_enable_backups_and_download_after_failure() {
        let settings = encryption_settings();

        assert!(settings.auto_enable_cross_signing);
        assert!(settings.auto_enable_backups);
        assert_eq!(
            settings.backup_download_strategy,
            BackupDownloadStrategy::AfterDecryptionFailure
        );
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
}
