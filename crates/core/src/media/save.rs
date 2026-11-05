//! `MediaCmd::SaveTo`: writes the full file to a destination the user chose. This is the only way
//! decrypted media reaches the disk (D22). The file is written under a temporary name next to
//! the destination and renamed once complete, so a failed save leaves no partial file.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use matrix_sdk_base::crypto::MediaEncryptionInfo;

use crate::api::media::MediaRef;
use crate::api::{Area, Event, MediaEvt, RequestId};
use crate::ctx::CoreCtx;

use super::MediaError;
use super::cache::{self, MAX_CACHE_BYTES};
use super::fetch::{self, Cached};

/// Suffix of the file written before its rename.
const PART_SUFFIX: &str = ".part";

/// Handles `MediaCmd::SaveTo`: answers with the destination, or with an error.
pub(super) async fn handle(
    request: RequestId,
    source: MediaRef,
    destination: PathBuf,
    ctx: &CoreCtx,
) {
    match save(&source, &destination, ctx).await {
        Ok(()) => ctx.emit(Event::Media(MediaEvt::Saved {
            request,
            path: destination,
        })),
        Err(err) => {
            tracing::warn!(error = %err, "media save failed");
            ctx.error(Area::Media, Some(request), err.kind());
        }
    }
}

/// Writes the full file of `source` to `destination`, decrypting it when needed.
async fn save(source: &MediaRef, destination: &Path, ctx: &CoreCtx) -> Result<(), MediaError> {
    let destination = destination.to_path_buf();
    match fetch::ensure_cached(source, None, ctx, MAX_CACHE_BYTES).await? {
        Cached::Plain(cached) => fetch::blocking(move || copy_to(&cached, &destination)).await,
        Cached::Encrypted { cipher, info } => {
            fetch::decrypted(cipher, info, move |cipher, info| {
                write_decrypted(cipher, info, &destination)
            })
            .await
        }
    }
}

/// Copies the cache file `cached` to `destination`.
fn copy_to(cached: &Path, destination: &Path) -> Result<(), MediaError> {
    write_via_part(destination, |out| {
        let mut input = File::open(cached)?;
        io::copy(&mut input, out)?;
        Ok(())
    })
}

/// Writes the plaintext of the ciphertext at `cipher` to `destination`.
fn write_decrypted(
    cipher: &Path,
    info: MediaEncryptionInfo,
    destination: &Path,
) -> Result<(), MediaError> {
    write_via_part(destination, |out| cache::decrypt_into(cipher, info, out))
}

/// Writes through a temporary file next to `destination`, renamed over it once `write` and the
/// flush have succeeded. Any failure removes the temporary file. A destination without a file
/// name is an I/O error; a missing parent directory fails the create.
fn write_via_part(
    destination: &Path,
    write: impl FnOnce(&mut File) -> Result<(), MediaError>,
) -> Result<(), MediaError> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let (Some(parent), Some(name)) = (destination.parent(), destination.file_name()) else {
        let err = io::Error::new(io::ErrorKind::InvalidInput, "destination has no file name");
        return Err(err.into());
    };
    let unique = NEXT.fetch_add(1, Ordering::Relaxed);
    let part = parent.join(format!(
        "{}.{}.{unique}{PART_SUFFIX}",
        name.to_string_lossy(),
        std::process::id()
    ));
    let result = File::create(&part)
        .map_err(MediaError::from)
        .and_then(|mut out| {
            write(&mut out)?;
            out.sync_all()?;
            Ok(())
        })
        .and_then(|()| std::fs::rename(&part, destination).map_err(MediaError::from));
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::ErrorKind;
    use crate::media::test_support::{
        BYTES, await_answer, ctx_with_client, encrypted_ref, files_under, mount_body,
        mount_download, plain_ref,
    };
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use tokio::sync::broadcast;

    /// Saves `source` to `destination` and returns the answer to that request.
    async fn save_answer(
        ctx: &CoreCtx,
        rx: &mut broadcast::Receiver<Event>,
        source: MediaRef,
        destination: PathBuf,
    ) -> Option<Event> {
        let request = RequestId::next();
        handle(request, source, destination, ctx).await;
        await_answer(rx, request).await
    }

    #[tokio::test]
    async fn save_to_writes_plain_file() {
        let server = MatrixMockServer::new().await;
        mount_download(&server).await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_client(&server, dir.path()).await;
        let out_dir = dir.path().join("out");
        std::fs::create_dir(&out_dir).unwrap();
        let destination = out_dir.join("picture.png");

        let got = save_answer(&ctx, &mut rx, plain_ref("abc"), destination.clone()).await;

        assert!(
            matches!(&got, Some(Event::Media(MediaEvt::Saved { path, .. })) if *path == destination),
            "{got:?}"
        );
        assert_eq!(std::fs::read(&destination).unwrap(), BYTES);
        // Only the destination is left in its directory: no temporary file.
        assert_eq!(std::fs::read_dir(&out_dir).unwrap().count(), 1);
    }

    #[tokio::test]
    async fn save_to_writes_decrypted_file() {
        const PLAIN: &[u8] = b"a private document, saved on request";
        let server = MatrixMockServer::new().await;
        let (source, ciphertext) = encrypted_ref("mxc://example.org/doc", PLAIN);
        mount_body(&server, ciphertext).await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_client(&server, dir.path()).await;
        let out_dir = dir.path().join("out");
        std::fs::create_dir(&out_dir).unwrap();
        let destination = out_dir.join("doc.bin");

        let got = save_answer(&ctx, &mut rx, source, destination.clone()).await;

        assert!(
            matches!(&got, Some(Event::Media(MediaEvt::Saved { .. }))),
            "{got:?}"
        );
        assert_eq!(std::fs::read(&destination).unwrap(), PLAIN);
        assert_eq!(std::fs::read_dir(&out_dir).unwrap().count(), 1);
    }

    #[tokio::test]
    async fn save_to_failure_leaves_no_partial_file() {
        const PLAIN: &[u8] = b"a private file whose cache copy is corrupt";
        let server = MatrixMockServer::new().await;
        mount_download(&server).await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_client(&server, dir.path()).await;
        let out_dir = dir.path().join("out");
        std::fs::create_dir(&out_dir).unwrap();

        // A corrupt ciphertext in the cache: decryption fails part way, nothing is saved.
        let (encrypted, _ciphertext) = encrypted_ref("mxc://example.org/corrupt", PLAIN);
        let cipher_name = cache::ciphertext_key(
            &cache::key(&crate::api::MxcUri::from("mxc://example.org/corrupt"), None).unwrap(),
        );
        let cache_media = cache::dir(&dir.path().join("cache"));
        std::fs::create_dir_all(&cache_media).unwrap();
        std::fs::write(cache_media.join(&cipher_name), b"garbage, not a ciphertext").unwrap();
        let destination = out_dir.join("corrupt.bin");

        let got = save_answer(&ctx, &mut rx, encrypted, destination.clone()).await;

        let Some(Event::Error { kind, .. }) = got else {
            panic!("no Error event: {got:?}");
        };
        assert!(matches!(kind, ErrorKind::Crypto), "{kind:?}");
        assert!(!destination.exists());
        assert_eq!(std::fs::read_dir(&out_dir).unwrap().count(), 0);
        assert!(files_under(&cache_media).is_empty());

        // A destination whose directory does not exist fails as an I/O error.
        let missing = dir.path().join("missing").join("x.png");
        let got = save_answer(&ctx, &mut rx, plain_ref("abc"), missing.clone()).await;
        let Some(Event::Error { kind, .. }) = got else {
            panic!("no Error event: {got:?}");
        };
        assert!(matches!(kind, ErrorKind::Other(_)), "{kind:?}");
        assert!(!missing.exists());
    }
}
