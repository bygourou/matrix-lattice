//! Index stats and deletion (4.11b).

use std::io;
use std::path::{Path, PathBuf};

use super::{SearchError, store};
use crate::api::search::{IndexStats, SearchEvt};
use crate::api::{Area, ErrorKind, Event, RequestId};
use crate::ctx::CoreCtx;

/// Handles `SearchCmd::GetIndexStats`. The directory is measured on a blocking task.
pub(super) async fn stats(request: RequestId, ctx: &CoreCtx) {
    let Some(user) = ctx
        .client()
        .and_then(|client| client.user_id().map(|user| user.to_string()))
    else {
        ctx.error(Area::Search, Some(request), SearchError::NoClient.kind());
        return;
    };
    let dir = store::index_dir(ctx.config(), &user);
    match tokio::task::spawn_blocking(move || measure(&dir)).await {
        Ok(Ok(stats)) => ctx.emit(Event::Search(SearchEvt::IndexStats { request, stats })),
        Ok(Err(err)) => ctx.error(Area::Search, Some(request), SearchError::Io(err).kind()),
        Err(err) => ctx.error(
            Area::Search,
            Some(request),
            ErrorKind::Other(err.to_string()),
        ),
    }
}

/// Handles `SearchCmd::DeleteIndex`. The files go before the next client build (the store honours
/// the marker), so the answer says a restart is required.
pub(super) async fn delete(request: RequestId, ctx: &CoreCtx) {
    let Some(user) = ctx
        .client()
        .and_then(|client| client.user_id().map(|user| user.to_string()))
    else {
        ctx.error(Area::Search, Some(request), SearchError::NoClient.kind());
        return;
    };
    let config = ctx.config().clone();
    match tokio::task::spawn_blocking(move || store::mark_for_deletion(&config, &user)).await {
        Ok(Ok(())) => ctx.emit(Event::Search(SearchEvt::IndexDeleted {
            request,
            restart_required: true,
        })),
        Ok(Err(err)) => ctx.error(Area::Search, Some(request), err.kind()),
        Err(_) => ctx.error(
            Area::Search,
            Some(request),
            ErrorKind::Other("delete task failed".into()),
        ),
    }
}

/// Rooms (immediate subdirectories of `dir`) and bytes (every file under `dir`, recursively).
/// A missing directory is an empty index. Files that vanish while measuring (the index writer
/// merges segments) are not counted.
pub(super) fn measure(dir: &Path) -> io::Result<IndexStats> {
    let Some(entries) = tolerate_missing(std::fs::read_dir(dir))? else {
        return Ok(IndexStats {
            rooms: 0,
            size_bytes: 0,
        });
    };
    let mut rooms = 0u64;
    let mut size_bytes = 0u64;
    for entry in entries {
        let Some(entry) = tolerate_missing(entry)? else {
            continue;
        };
        let Some(file_type) = tolerate_missing(entry.file_type())? else {
            continue;
        };
        if file_type.is_dir() {
            rooms += 1;
            size_bytes += tree_bytes(&entry.path())?;
        } else if file_type.is_file() {
            size_bytes += file_len(&entry.path())?;
        }
    }
    Ok(IndexStats { rooms, size_bytes })
}

/// Total size of the files under `root`, following no symbolic link.
fn tree_bytes(root: &Path) -> io::Result<u64> {
    let mut total = 0u64;
    let mut pending: Vec<PathBuf> = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let Some(entries) = tolerate_missing(std::fs::read_dir(&dir))? else {
            continue;
        };
        for entry in entries {
            let Some(entry) = tolerate_missing(entry)? else {
                continue;
            };
            let Some(file_type) = tolerate_missing(entry.file_type())? else {
                continue;
            };
            if file_type.is_dir() {
                pending.push(entry.path());
            } else if file_type.is_file() {
                total += file_len(&entry.path())?;
            }
        }
    }
    Ok(total)
}

/// Length of a file, 0 when it vanished since it was listed.
fn file_len(path: &Path) -> io::Result<u64> {
    Ok(tolerate_missing(std::fs::metadata(path))?.map_or(0, |meta| meta.len()))
}

/// `None` for a file that does not exist (any more), the error otherwise.
fn tolerate_missing<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tokio::sync::broadcast;

    use super::*;
    use crate::test_util::test_config;

    /// `root/room-a/000.seg` (10 bytes), `root/room-a/sub/001.seg` (5 bytes),
    /// `root/room-b/002.seg` (7 bytes), `root/key` (3 bytes, not a room).
    fn index_tree(root: &Path) {
        fs::create_dir_all(root.join("room-a/sub")).unwrap();
        fs::create_dir_all(root.join("room-b")).unwrap();
        fs::write(root.join("room-a/000.seg"), [0u8; 10]).unwrap();
        fs::write(root.join("room-a/sub/001.seg"), [0u8; 5]).unwrap();
        fs::write(root.join("room-b/002.seg"), [0u8; 7]).unwrap();
        fs::write(root.join("key"), [0u8; 3]).unwrap();
    }

    #[test]
    fn measure_counts_rooms_and_all_bytes() {
        let dir = tempfile::tempdir().unwrap();
        index_tree(dir.path());

        let stats = measure(dir.path()).unwrap();

        assert_eq!(
            stats,
            IndexStats {
                rooms: 2,
                size_bytes: 25,
            }
        );
    }

    #[test]
    fn measure_missing_directory_is_zero() {
        let dir = tempfile::tempdir().unwrap();

        let stats = measure(&dir.path().join("missing")).unwrap();

        assert_eq!(
            stats,
            IndexStats {
                rooms: 0,
                size_bytes: 0,
            }
        );
    }

    #[test]
    fn measure_empty_directory_is_zero() {
        let dir = tempfile::tempdir().unwrap();

        let stats = measure(dir.path()).unwrap();

        assert_eq!(stats.rooms, 0);
        assert_eq!(stats.size_bytes, 0);
    }

    #[test]
    fn measure_of_a_file_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("plain-file");
        fs::write(&file, [0u8; 4]).unwrap();

        assert!(measure(&file).is_err());
    }

    #[tokio::test]
    async fn stats_without_client_is_an_auth_error() {
        let dir = tempfile::tempdir().unwrap();
        let (events, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_config(dir.path()), events);
        let request = RequestId::next();

        stats(request, &ctx).await;

        assert_eq!(
            rx.try_recv().ok(),
            Some(Event::Error {
                area: Area::Search,
                request: Some(request),
                kind: ErrorKind::Auth,
            })
        );
    }

    #[tokio::test]
    async fn stats_with_client_answers_once() {
        let dir = tempfile::tempdir().unwrap();
        let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let (events, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_config(dir.path()), events);
        ctx.set_client(Some(client));
        let request = RequestId::next();

        stats(request, &ctx).await;

        let mut answers = Vec::new();
        while let Ok(event) = rx.try_recv() {
            answers.push(event);
        }
        assert_eq!(answers.len(), 1, "{answers:?}");
        assert!(
            matches!(
                &answers[0],
                Event::Search(SearchEvt::IndexStats { request: got, .. }) if *got == request
            ),
            "{answers:?}"
        );
    }

    #[tokio::test]
    async fn delete_without_client_is_an_auth_error() {
        let dir = tempfile::tempdir().unwrap();
        let (events, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_config(dir.path()), events);
        let request = RequestId::next();

        delete(request, &ctx).await;

        assert_eq!(
            rx.try_recv().ok(),
            Some(Event::Error {
                area: Area::Search,
                request: Some(request),
                kind: ErrorKind::Auth,
            })
        );
    }
}
