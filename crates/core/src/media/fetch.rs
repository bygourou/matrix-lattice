//! Media lookup, shared by `Fetch` and `SaveTo`: answers from the disk cache, or downloads into
//! it. Unencrypted media is cached as is. Encrypted media is cached as its ciphertext and
//! decrypted on each read, in memory for `Fetch` or into the file the user asked for with
//! `SaveTo`: decrypted content never sits in the cache (D22).

use std::path::{Path, PathBuf};

use matrix_sdk::media::{MediaFormat, MediaRequestParameters, MediaThumbnailSettings};
use matrix_sdk::ruma::UInt;
use matrix_sdk::ruma::api::client::media::get_content_thumbnail::v3::Method;
use matrix_sdk::ruma::events::room::MediaSource;
use matrix_sdk_base::crypto::MediaEncryptionInfo;

use crate::api::media::{MediaRef, ThumbnailSize};
use crate::api::{Area, Event, MediaEvt, RequestId};
use crate::ctx::CoreCtx;

use super::MediaError;
use super::cache::{self, MAX_CACHE_BYTES};

/// What a lookup found: the cache file of unencrypted media, or the cached ciphertext of
/// encrypted media with the key material that decrypts it.
pub(super) enum Cached {
    /// The cache file itself.
    Plain(PathBuf),
    /// The cached ciphertext, and what decrypts it.
    Encrypted {
        /// The ciphertext file in the cache.
        cipher: PathBuf,
        /// Key, IV and hash of the ciphertext.
        info: MediaEncryptionInfo,
    },
}

/// Handles `MediaCmd::Fetch`: answers with the cache file (unencrypted) or the decrypted bytes
/// (encrypted), or with an error.
pub(super) async fn handle(
    request: RequestId,
    source: MediaRef,
    thumbnail: Option<ThumbnailSize>,
    ctx: &CoreCtx,
) {
    let answer = match ensure_cached(&source, thumbnail, ctx, MAX_CACHE_BYTES).await {
        Ok(Cached::Plain(path)) => Ok(Event::Media(MediaEvt::Fetched { request, path })),
        Ok(Cached::Encrypted { cipher, info }) => decrypted(cipher, info, |path, info| {
            let mut bytes = Vec::new();
            cache::decrypt_into(path, info, &mut bytes)?;
            Ok(bytes)
        })
        .await
        .map(|bytes| Event::Media(MediaEvt::FetchedBytes { request, bytes })),
        Err(err) => Err(err),
    };
    match answer {
        Ok(evt) => ctx.emit(evt),
        Err(err) => {
            tracing::warn!(error = %err, "media fetch failed");
            ctx.error(Area::Media, Some(request), err.kind());
        }
    }
}

/// The full file of `source` in memory, decrypted when needed. It goes through the disk cache as
/// `Fetch` does (the file as stored, or the ciphertext of encrypted media), so a download is
/// written to the cache there; the decrypted bytes are only in memory. For in-process users such
/// as the chat export.
pub(crate) async fn fetch_bytes(source: &MediaRef, ctx: &CoreCtx) -> Result<Vec<u8>, MediaError> {
    match ensure_cached(source, None, ctx, MAX_CACHE_BYTES).await? {
        Cached::Plain(path) => blocking(move || std::fs::read(&path)).await,
        Cached::Encrypted { cipher, info } => {
            decrypted(cipher, info, |path, info| {
                let mut bytes = Vec::new();
                cache::decrypt_into(path, info, &mut bytes)?;
                Ok(bytes)
            })
            .await
        }
    }
}

/// The full file of `source` in memory, decrypted when needed, without the disk cache: nothing
/// is written to the cache, not even the ciphertext. Used for attachments whose size is not
/// declared. The SDK 0.19 media API has no streaming read, so the whole file is downloaded before
/// the caller can check its size: the gap is the download itself, which is bounded only by the
/// server.
pub(crate) async fn fetch_bytes_uncached(
    source: &MediaRef,
    ctx: &CoreCtx,
) -> Result<Vec<u8>, MediaError> {
    let client = ctx.client().ok_or(MediaError::NotLoggedIn)?;
    let media_source: MediaSource = serde_json::from_str(&source.source_json)?;
    let (request, info) = match &media_source {
        MediaSource::Plain(_) => (
            MediaRequestParameters {
                source: media_source.clone(),
                format: MediaFormat::File,
            },
            None,
        ),
        MediaSource::Encrypted(file) => (
            MediaRequestParameters {
                source: MediaSource::Plain(file.url.clone()),
                format: MediaFormat::File,
            },
            Some(MediaEncryptionInfo::from(file.as_ref().clone())),
        ),
    };
    // `false`: the SDK's own store is not used either.
    let cipher = client.media().get_media_content(&request, false).await?;
    match info {
        None => Ok(cipher),
        Some(info) => blocking(move || cache::decrypt_bytes(&cipher, info)).await,
    }
}

/// Returns the cached copy of `source`, downloading it first on a miss. `thumbnail` is `None`
/// for the full file; `max_bytes` is the cache bound that eviction enforces after a store.
pub(super) async fn ensure_cached(
    source: &MediaRef,
    thumbnail: Option<ThumbnailSize>,
    ctx: &CoreCtx,
    max_bytes: u64,
) -> Result<Cached, MediaError> {
    let dir = cache::dir(&ctx.config().cache_dir);
    let media_source: MediaSource = serde_json::from_str(&source.source_json)?;
    // Plain media is cached as is, per URI and thumbnail size. Encrypted media is cached as its
    // ciphertext, one copy per URI, downloaded without SDK decryption. A thumbnail request on an
    // encrypted source gets the full file: the ciphertext of a thumbnail is not available, and
    // the SDK ignores the format there too.
    let (request, info, key) = match &media_source {
        MediaSource::Plain(_) => (
            MediaRequestParameters {
                source: media_source.clone(),
                format: format(thumbnail),
            },
            None,
            cache::key(&source.uri, thumbnail)?,
        ),
        MediaSource::Encrypted(file) => (
            MediaRequestParameters {
                source: MediaSource::Plain(file.url.clone()),
                format: MediaFormat::File,
            },
            Some(MediaEncryptionInfo::from(file.as_ref().clone())),
            cache::ciphertext_key(&cache::key(&source.uri, None)?),
        ),
    };
    let cached = {
        let (dir, key) = (dir.clone(), key.clone());
        blocking(move || cache::lookup(&dir, &key)).await?
    };
    let stored = match cached {
        Some(path) => path,
        None => download(ctx, request, &dir, &key, max_bytes).await?,
    };
    Ok(match info {
        None => Cached::Plain(stored),
        Some(info) => Cached::Encrypted {
            cipher: stored,
            info,
        },
    })
}

/// Runs `op` on the ciphertext at `cipher`, off the runtime, with the key material `info`. A
/// ciphertext that does not decrypt is removed, so that the next read downloads it again.
pub(super) async fn decrypted<T: Send + 'static>(
    cipher: PathBuf,
    info: MediaEncryptionInfo,
    op: impl FnOnce(&Path, MediaEncryptionInfo) -> Result<T, MediaError> + Send + 'static,
) -> Result<T, MediaError> {
    let path = cipher.clone();
    let outcome = blocking(move || op(&path, info)).await;
    if let Err(MediaError::Decrypt(_)) = &outcome {
        discard(cipher).await;
    }
    outcome
}

/// Removes a cache file that cannot be used, so that the next read downloads it again.
async fn discard(path: PathBuf) {
    if let Err(err) = blocking(move || cache::discard(&path)).await {
        tracing::warn!(error = %err, "cannot discard corrupt media");
    }
}

/// Downloads `request`, stores the bytes under `key` and evicts the cache down to `max_bytes`,
/// never removing the file just stored.
async fn download(
    ctx: &CoreCtx,
    request: MediaRequestParameters,
    dir: &Path,
    key: &str,
    max_bytes: u64,
) -> Result<PathBuf, MediaError> {
    let client = ctx.client().ok_or(MediaError::NotLoggedIn)?;
    // The SDK's own media store is not used (`false`): the disk cache is the only cache.
    let bytes = client.media().get_media_content(&request, false).await?;
    let (store_dir, store_key) = (dir.to_path_buf(), key.to_owned());
    let stored = blocking(move || cache::store(&store_dir, &store_key, &bytes)).await?;
    let (evict_dir, keep) = (dir.to_path_buf(), stored.clone());
    if let Err(err) = blocking(move || cache::evict(&evict_dir, max_bytes, &keep)).await {
        tracing::warn!(error = %err, "media cache eviction failed");
    }
    Ok(stored)
}

/// Runs a blocking filesystem call off the async runtime.
pub(super) async fn blocking<T, E>(
    call: impl FnOnce() -> Result<T, E> + Send + 'static,
) -> Result<T, MediaError>
where
    T: Send + 'static,
    E: Into<MediaError> + Send + 'static,
{
    match tokio::task::spawn_blocking(call).await {
        Ok(result) => result.map_err(Into::into),
        Err(err) => Err(MediaError::Io(std::io::Error::other(err))),
    }
}

/// The SDK format for a fetch: the full file, or a thumbnail scaled or cropped to the box.
fn format(thumbnail: Option<ThumbnailSize>) -> MediaFormat {
    match thumbnail {
        None => MediaFormat::File,
        Some(size) => {
            let method = if size.crop {
                Method::Crop
            } else {
                Method::Scale
            };
            MediaFormat::Thumbnail(MediaThumbnailSettings::with_method(
                method,
                UInt::from(size.width),
                UInt::from(size.height),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::Duration;

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use tokio::sync::broadcast;

    use super::*;
    use crate::api::{Command, ErrorKind, MxcUri};
    use crate::media::test_support::{
        BYTES, await_answer, ctx_with_client, encrypted_ref, fetched_bytes, fetched_path,
        files_under, media_requests, mount_body, mount_download, plain_ref,
    };
    use crate::test_util::{self, await_event};

    /// Runs `handle` for `source` and returns the answer to that request.
    async fn answer(
        ctx: &CoreCtx,
        rx: &mut broadcast::Receiver<Event>,
        source: MediaRef,
        thumbnail: Option<ThumbnailSize>,
    ) -> Option<Event> {
        let request = RequestId::next();
        handle(request, source, thumbnail, ctx).await;
        await_answer(rx, request).await
    }

    /// The cache file of an unencrypted source, which must be cached.
    async fn plain_path(source: &MediaRef, ctx: &CoreCtx, max_bytes: u64) -> PathBuf {
        match ensure_cached(source, None, ctx, max_bytes).await.unwrap() {
            Cached::Plain(path) => path,
            Cached::Encrypted { .. } => panic!("encrypted source"),
        }
    }

    #[tokio::test]
    async fn fetch_downloads_then_serves_from_cache() {
        let server = MatrixMockServer::new().await;
        mount_download(&server).await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_client(&server, dir.path()).await;
        let source = plain_ref("abc");

        let downloaded = fetched_path(answer(&ctx, &mut rx, source.clone(), None).await);
        assert_eq!(std::fs::read(&downloaded).unwrap(), BYTES);
        assert_eq!(media_requests(&server).await.len(), 1);

        let again = fetched_path(answer(&ctx, &mut rx, source, None).await);
        assert_eq!(again, downloaded);
        assert_eq!(media_requests(&server).await.len(), 1);
    }

    #[tokio::test]
    async fn fetch_thumbnail_is_a_separate_cached_download() {
        let server = MatrixMockServer::new().await;
        mount_download(&server).await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_client(&server, dir.path()).await;
        let source = plain_ref("abc");
        let thumb = ThumbnailSize {
            width: 32,
            height: 16,
            crop: true,
        };

        let full_path = fetched_path(answer(&ctx, &mut rx, source.clone(), None).await);
        let thumb_path = fetched_path(answer(&ctx, &mut rx, source, Some(thumb)).await);

        assert_ne!(full_path, thumb_path);
        let requests = media_requests(&server).await;
        assert_eq!(requests.len(), 2, "{requests:?}");
        let (path, query) = &requests[1];
        assert!(path.contains("/thumbnail/"), "{path}");
        assert!(query.contains("method=crop"), "{query}");
        assert!(query.contains("width=32"), "{query}");
    }

    #[test]
    fn format_maps_thumbnail_method() {
        let size = ThumbnailSize {
            width: 32,
            height: 16,
            crop: true,
        };
        let MediaFormat::Thumbnail(crop) = format(Some(size)) else {
            panic!("not a thumbnail");
        };
        assert_eq!(crop.method, Method::Crop);
        assert_eq!(
            (crop.width, crop.height),
            (UInt::from(32_u32), UInt::from(16_u32))
        );

        let scale = ThumbnailSize {
            crop: false,
            ..size
        };
        let MediaFormat::Thumbnail(scaled) = format(Some(scale)) else {
            panic!("not a thumbnail");
        };
        assert_eq!(scaled.method, Method::Scale);
        assert!(matches!(format(None), MediaFormat::File));
    }

    #[tokio::test]
    async fn fetch_keeps_file_larger_than_bound() {
        let server = MatrixMockServer::new().await;
        mount_download(&server).await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, _rx) = ctx_with_client(&server, dir.path()).await;
        // The bound is smaller than any download, so every store is over it.
        let max = 4;

        let first = plain_path(&plain_ref("abc"), &ctx, max).await;
        assert_eq!(std::fs::read(&first).unwrap(), BYTES);

        // The next store evicts the older oversized file, and keeps its own.
        let second = plain_path(&plain_ref("def"), &ctx, max).await;
        assert!(!first.exists());
        assert_eq!(std::fs::read(&second).unwrap(), BYTES);
    }

    #[tokio::test]
    async fn encrypted_source_is_cached_as_ciphertext() {
        const PLAIN: &[u8] = b"a private attachment, never written in clear to the cache";
        let server = MatrixMockServer::new().await;
        let (source, ciphertext) = encrypted_ref("mxc://example.org/enc", PLAIN);
        mount_body(&server, ciphertext.clone()).await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_client(&server, dir.path()).await;
        let cache_root = dir.path().join("cache");

        let bytes = fetched_bytes(answer(&ctx, &mut rx, source.clone(), None).await);
        assert_eq!(bytes, PLAIN);

        // Nothing decrypted is under the cache directory; the cache holds the ciphertext only.
        let files = files_under(&cache_root);
        for file in &files {
            let stored = std::fs::read(file).unwrap();
            assert!(!stored.windows(PLAIN.len()).any(|window| window == PLAIN));
        }
        assert_eq!(files.len(), 1, "{files:?}");
        assert!(files[0].to_string_lossy().ends_with(".enc"), "{files:?}");
        assert_eq!(std::fs::read(&files[0]).unwrap(), ciphertext);

        // A second read is served from the ciphertext, decrypted again.
        let again = fetched_bytes(answer(&ctx, &mut rx, source, None).await);
        assert_eq!(again, PLAIN);
        assert_eq!(media_requests(&server).await.len(), 1);
    }

    #[tokio::test]
    async fn encrypted_thumbnail_returns_full_bytes() {
        const PLAIN: &[u8] = b"a private picture, full size";
        let server = MatrixMockServer::new().await;
        let (source, ciphertext) = encrypted_ref("mxc://example.org/pic", PLAIN);
        mount_body(&server, ciphertext).await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_client(&server, dir.path()).await;
        let thumb = ThumbnailSize {
            width: 32,
            height: 32,
            crop: true,
        };

        let as_thumbnail = fetched_bytes(answer(&ctx, &mut rx, source.clone(), Some(thumb)).await);
        let as_full = fetched_bytes(answer(&ctx, &mut rx, source, None).await);

        assert_eq!(as_thumbnail, PLAIN);
        assert_eq!(as_full, PLAIN);
        // One download and one cache entry, whatever the size asked for.
        let requests = media_requests(&server).await;
        assert_eq!(requests.len(), 1, "{requests:?}");
        assert!(!requests[0].0.contains("/thumbnail/"), "{requests:?}");
        assert_eq!(files_under(&dir.path().join("cache")).len(), 1);
    }

    #[tokio::test]
    async fn corrupt_ciphertext_is_discarded() {
        const PLAIN: &[u8] = b"a private file whose cache copy gets corrupted";
        let server = MatrixMockServer::new().await;
        let uri = "mxc://example.org/corrupt";
        let (source, _ciphertext) = encrypted_ref(uri, PLAIN);
        let dir = tempfile::tempdir().unwrap();
        let cache_root = dir.path().join("cache");
        let (ctx, mut rx) = ctx_with_client(&server, dir.path()).await;
        // A cached ciphertext that matches neither the key nor the hash of the source.
        let name = cache::ciphertext_key(&cache::key(&MxcUri::from(uri), None).unwrap());
        std::fs::create_dir_all(cache::dir(&cache_root)).unwrap();
        let corrupt = cache::dir(&cache_root).join(name);
        std::fs::write(&corrupt, b"not the ciphertext, the hash cannot match").unwrap();

        let got = answer(&ctx, &mut rx, source, None).await;

        let Some(Event::Error { kind, .. }) = got else {
            panic!("no Error event: {got:?}");
        };
        assert!(matches!(kind, ErrorKind::Crypto), "{kind:?}");
        assert!(!corrupt.exists());
        assert!(files_under(&cache_root).is_empty());
    }

    #[tokio::test]
    async fn plain_ref_thumbnail_reaches_the_thumbnail_endpoint() {
        let server = MatrixMockServer::new().await;
        mount_download(&server).await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_client(&server, dir.path()).await;
        let source = MediaRef::plain(MxcUri::from("mxc://example.org/emoji"));
        let thumb = ThumbnailSize {
            width: 32,
            height: 32,
            crop: true,
        };

        let path = fetched_path(answer(&ctx, &mut rx, source, Some(thumb)).await);

        assert_eq!(std::fs::read(&path).unwrap(), BYTES);
        let requests = media_requests(&server).await;
        assert_eq!(requests.len(), 1, "{requests:?}");
        assert!(requests[0].0.contains("/thumbnail/"), "{requests:?}");
    }

    #[tokio::test]
    async fn fetch_bad_source_json_reports_error() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), tx);
        let request = RequestId::next();
        let source = MediaRef {
            uri: MxcUri::from("mxc://example.org/abc"),
            source_json: "not a media source".to_owned(),
        };

        handle(request, source, None, &ctx).await;
        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Error { area: Area::Media, request: Some(got), .. } if *got == request)
        })
        .await;

        let Some(Event::Error { kind, .. }) = got else {
            panic!("no Error event: {got:?}");
        };
        assert!(matches!(kind, ErrorKind::Other(_)), "{kind:?}");
    }

    #[tokio::test]
    async fn fetch_without_session_reports_auth() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), tx);
        let request = RequestId::next();

        handle(request, plain_ref("abc"), None, &ctx).await;
        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Error { area: Area::Media, request: Some(got), .. } if *got == request)
        })
        .await;

        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Media,
                request: Some(request),
                kind: ErrorKind::Auth,
            })
        );
    }

    #[tokio::test]
    async fn fetch_command_is_dispatched_to_media() {
        let dir = tempfile::tempdir().unwrap();
        let handle_core = crate::Core::start(test_util::test_config(dir.path()));
        let mut rx = handle_core.subscribe();
        let request = RequestId::next();

        handle_core
            .send(Command::Media(crate::api::MediaCmd::Fetch {
                request,
                source: plain_ref("abc"),
                thumbnail: None,
            }))
            .unwrap();
        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Error { area: Area::Media, request: Some(got), .. } if *got == request)
        })
        .await;

        assert!(got.is_some(), "no answer from the media area");
    }
}
