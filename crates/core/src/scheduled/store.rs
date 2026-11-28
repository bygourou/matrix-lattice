//! The pending scheduled messages of one account, in `accounts/<hex>/scheduled.json`.
//!
//! The file is rewritten whole on each change: a temporary file, then a rename, so a crash
//! leaves the previous list. A file that is not a list is an error and is left alone.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;

use super::error::ScheduledError;
use crate::api::ScheduledMessage;

/// The file name under the account directory.
pub(super) const FILE_NAME: &str = "scheduled.json";

/// The version written in the file. Only this one is read.
const VERSION: u32 = 1;

/// A scheduled message as stored: the message, and the delayed event that holds it on the
/// homeserver (`None` when this device sends it).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Entry {
    /// The message as listed.
    pub(super) item: ScheduledMessage,
    /// The MSC4140 delay ID, for a message the homeserver holds.
    pub(super) delay_id: Option<String>,
}

/// The file's shape.
#[derive(Serialize, Deserialize)]
struct File {
    /// Format version.
    version: u32,
    /// The pending messages, in the order they were scheduled.
    items: Vec<Entry>,
}

/// The path of the file of the account directory `dir`.
pub(super) fn path_in(dir: &Path) -> PathBuf {
    dir.join(FILE_NAME)
}

/// Reads the pending messages at `path`. A missing file is an empty list.
pub(super) async fn load(path: &Path) -> Result<Vec<Entry>, ScheduledError> {
    match tokio::fs::read(path).await {
        Ok(bytes) => serde_json::from_slice::<File>(&bytes)
            .map(|file| file.items)
            .map_err(|err| ScheduledError::Corrupt(err.to_string())),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(err) => Err(ScheduledError::Io(err.to_string())),
    }
}

/// Writes `entries` to `path`, replacing the file: a temporary file that is synced to the disk,
/// then a rename, so a crash leaves either the previous list or the new one.
pub(super) async fn save(path: &Path, entries: &[Entry]) -> Result<(), ScheduledError> {
    if let Some(dir) = path.parent() {
        tokio::fs::create_dir_all(dir)
            .await
            .map_err(|err| ScheduledError::Io(err.to_string()))?;
    }
    let file = File {
        version: VERSION,
        items: entries.to_vec(),
    };
    let bytes = serde_json::to_vec_pretty(&file)?;
    let tmp = path.with_extension("json.tmp");
    let io = |err: std::io::Error| ScheduledError::Io(err.to_string());
    let mut out = tokio::fs::File::create(&tmp).await.map_err(io)?;
    out.write_all(&bytes).await.map_err(io)?;
    out.sync_all().await.map_err(io)?;
    drop(out);
    tokio::fs::rename(&tmp, path)
        .await
        .map_err(|err| ScheduledError::Io(err.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::timeline::{TextFormat, TextMessage};
    use crate::api::{RoomId, ScheduleMode, ScheduledId, ScheduledState};

    fn entry(id: &str, delay_id: Option<&str>) -> Entry {
        Entry {
            item: ScheduledMessage {
                id: ScheduledId(id.to_owned()),
                room: RoomId::from("!room:localhost"),
                message: TextMessage {
                    body: "hello".to_owned(),
                    format: TextFormat::Plain,
                    kind: Default::default(),
                    emoticons: Vec::new(),
                },
                send_at_ms: 1_700_000_000_000,
                mode: if delay_id.is_some() {
                    ScheduleMode::Server
                } else {
                    ScheduleMode::Local
                },
                state: ScheduledState::Pending,
            },
            delay_id: delay_id.map(str::to_owned),
        }
    }

    #[tokio::test]
    async fn save_then_load_round_trips_every_entry() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = path_in(dir.path());
        let entries = vec![entry("txn_1", None), entry("txn_2", Some("syd_9"))];

        save(&path, &entries).await.expect("save");
        let loaded = load(&path).await.expect("load");

        assert_eq!(loaded, entries);
    }

    #[tokio::test]
    async fn file_without_kind_or_emoticons_loads_with_the_defaults() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = path_in(dir.path());
        // An entry written before the message kept its kind and its custom emoji.
        let old = br#"{"version":1,"items":[{"item":{"id":"txn_1","room":"!room:localhost","body":"hello","format":"Plain","send_at_ms":1700000000000,"mode":"Local","state":"Pending"},"delay_id":null}]}"#;
        tokio::fs::write(&path, old).await.expect("write");

        let loaded = load(&path).await.expect("load");

        assert_eq!(loaded, vec![entry("txn_1", None)]);
        assert_eq!(
            loaded[0].item.message.kind,
            crate::api::timeline::TextKind::Text
        );
        assert!(loaded[0].item.message.emoticons.is_empty());
    }

    #[tokio::test]
    async fn missing_file_loads_as_empty_list() {
        let dir = tempfile::tempdir().expect("temp dir");

        let loaded = load(&path_in(dir.path())).await.expect("load");

        assert!(loaded.is_empty());
    }

    #[tokio::test]
    async fn corrupt_file_is_an_error_and_is_kept() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = path_in(dir.path());
        tokio::fs::write(&path, b"not json").await.expect("write");

        let result = load(&path).await;

        assert!(matches!(result, Err(ScheduledError::Corrupt(_))));
        let kept = tokio::fs::read(&path).await.expect("read");
        assert_eq!(kept, b"not json");
    }

    #[tokio::test]
    async fn save_replaces_the_previous_list() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = path_in(dir.path());
        save(&path, &[entry("txn_1", None)]).await.expect("save");

        save(&path, &[entry("txn_2", None)]).await.expect("save");

        let loaded = load(&path).await.expect("load");
        assert_eq!(loaded, vec![entry("txn_2", None)]);
        assert!(!path.with_extension("json.tmp").exists());
    }

    #[tokio::test]
    async fn save_creates_the_account_directory() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("accounts").join("6e").join(FILE_NAME);

        save(&path, &[entry("txn_1", None)]).await.expect("save");

        assert!(path.exists());
    }
}
