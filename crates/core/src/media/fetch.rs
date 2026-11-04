//! `MediaCmd::Fetch`: answers from the disk cache, or downloads (and decrypts) into it.

use std::path::{Path, PathBuf};

use matrix_sdk::media::{MediaFormat, MediaRequestParameters, MediaThumbnailSettings};
use matrix_sdk::ruma::UInt;
use matrix_sdk::ruma::api::client::media::get_content_thumbnail::v3::Method;
use matrix_sdk::ruma::events::room::{EncryptedFile, MediaSource};
use matrix_sdk_base::crypto::MediaEncryptionInfo;

use crate::api::media::{MediaRef, ThumbnailSize};
use crate::api::{Area, Event, MediaEvt, RequestId};
use crate::ctx::CoreCtx;

use super::MediaError;
use super::cache::{self, MAX_CACHE_BYTES};

/// Handles `MediaCmd::Fetch`: answers with the cache file or an error.
pub(super) async fn handle(
    request: RequestId,
    source: MediaRef,
    thumbnail: Option<ThumbnailSize>,
    ctx: &CoreCtx,
) {
    match fetch(&source, thumbnail, ctx, MAX_CACHE_BYTES).await {
        Ok(path) => ctx.emit(Event::Media(MediaEvt::Fetched { request, path })),
        Err(err) => {
            tracing::warn!(error = %err, "media fetch failed");
            ctx.error(Area::Media, Some(request), err.kind());
        }
    }
}

/// Returns a file with the content of `source`, downloading it first on a miss. `max_bytes` is
/// the cache bound that eviction enforces after a store.
async fn fetch(
    source: &MediaRef,
    thumbnail: Option<ThumbnailSize>,
    ctx: &CoreCtx,
    max_bytes: u64,
) -> Result<PathBuf, MediaError> {
    let dir = cache::dir(&ctx.config().cache_dir);
    let decrypted = cache::decrypted_dir(&ctx.config().cache_dir);
    if let Err(err) = blocking(move || cache::sweep_decrypted(&decrypted)).await {
        tracing::warn!(error = %err, "cannot sweep decrypted media");
    }
    let media_source: MediaSource = serde_json::from_str(&source.source_json)?;
    // Plain media is cached as is, per URI and thumbnail size. Encrypted media is cached as its
    // ciphertext, one copy per file, downloaded without SDK decryption and decrypted on each
    // read (D22). A thumbnail request on an encrypted source gets the full decrypted file: the
    // ciphertext of a thumbnail is not available, and the SDK ignores the format there too.
    let (request, encrypted, key) = match &media_source {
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
            Some(file.as_ref().clone()),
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
    match encrypted {
        None => Ok(stored),
        Some(file) => {
            let outcome = decrypt(ctx, &stored, file).await;
            if let Err(MediaError::Decrypt(_)) = &outcome {
                discard(stored).await;
            }
            outcome
        }
    }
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

/// Decrypts the cached ciphertext at `cipher` into a short-lived file of the decrypted directory.
async fn decrypt(ctx: &CoreCtx, cipher: &Path, file: EncryptedFile) -> Result<PathBuf, MediaError> {
    let dir = cache::decrypted_dir(&ctx.config().cache_dir);
    let cipher = cipher.to_path_buf();
    blocking(move || cache::decrypt(&cipher, MediaEncryptionInfo::from(file), &dir)).await
}

/// Runs a blocking filesystem call off the async runtime.
async fn blocking<T, E>(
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
    use std::io::Read;
    use std::time::Duration;

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_base::crypto::AttachmentEncryptor;
    use serde_json::json;
    use tokio::sync::broadcast;
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::api::{Command, ErrorKind, MxcUri};
    use crate::test_util::{self, await_event};

    const BYTES: &[u8] = b"\x89PNG fake image bytes";

    /// A plain `MediaRef` for `mxc://example.org/<id>`.
    fn plain_ref(id: &str) -> MediaRef {
        MediaRef {
            uri: format!("mxc://example.org/{id}").into(),
            source_json: json!({ "url": format!("mxc://example.org/{id}") }).to_string(),
        }
    }

    /// Mounts the authenticated and legacy download and thumbnail endpoints, serving `BYTES`.
    async fn mount_download(server: &MatrixMockServer) {
        mount_body(server, BYTES.to_vec()).await;
    }

    /// Mounts the download and thumbnail endpoints, serving `body`.
    async fn mount_body(server: &MatrixMockServer, body: Vec<u8>) {
        Mock::given(method("GET"))
            .and(path_regex(
                r"^/_matrix/(client/v1|media/v3)/(media/)?(download|thumbnail)/",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_raw(body, "application/octet-stream"))
            .mount(server.server())
            .await;
    }

    /// An encrypted `MediaRef` for `uri` that hides `plain`, and the ciphertext the server holds.
    fn encrypted_ref(uri: &str, plain: &[u8]) -> (MediaRef, Vec<u8>) {
        let mut reader = std::io::Cursor::new(plain.to_vec());
        let mut encryptor = AttachmentEncryptor::new(&mut reader);
        let mut ciphertext = Vec::new();
        encryptor.read_to_end(&mut ciphertext).unwrap();
        let info = encryptor.finish();
        // The `file` of an encrypted source: the key material, plus the URL of the ciphertext.
        let mut file = serde_json::to_value(&info).unwrap();
        file["url"] = json!(uri);
        let source = MediaRef {
            uri: MxcUri::from(uri),
            source_json: json!({ "file": file }).to_string(),
        };
        (source, ciphertext)
    }

    /// Download and thumbnail requests the mock server received, as (path, query).
    async fn media_requests(server: &MatrixMockServer) -> Vec<(String, String)> {
        server
            .server()
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .filter(|req| {
                let path = req.url.path();
                path.contains("/download/") || path.contains("/thumbnail/")
            })
            .map(|req| {
                (
                    req.url.path().to_owned(),
                    req.url.query().unwrap_or_default().to_owned(),
                )
            })
            .collect()
    }

    /// A context with a logged-in client on `server` and a cache under `dir`.
    async fn ctx_with_client(
        server: &MatrixMockServer,
        dir: &std::path::Path,
    ) -> (CoreCtx, broadcast::Receiver<Event>) {
        let (tx, rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir), tx);
        ctx.set_client(Some(server.client_builder().build().await));
        (ctx, rx)
    }

    #[tokio::test]
    async fn fetch_downloads_then_serves_from_cache() {
        let server = MatrixMockServer::new().await;
        mount_download(&server).await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_client(&server, dir.path()).await;
        let source = plain_ref("abc");
        let first = RequestId::next();
        let second = RequestId::next();

        handle(first, source.clone(), None, &ctx).await;
        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Media(MediaEvt::Fetched { request, .. }) if *request == first)
        })
        .await;
        let Some(Event::Media(MediaEvt::Fetched {
            path: downloaded, ..
        })) = got
        else {
            panic!("no Fetched event: {got:?}");
        };
        assert_eq!(std::fs::read(&downloaded).unwrap(), BYTES);
        assert_eq!(media_requests(&server).await.len(), 1);

        handle(second, source, None, &ctx).await;
        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Media(MediaEvt::Fetched { request, .. }) if *request == second)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Media(MediaEvt::Fetched {
                request: second,
                path: downloaded,
            }))
        );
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
        let full = RequestId::next();
        let small = RequestId::next();

        handle(full, source.clone(), None, &ctx).await;
        let full_path = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Media(MediaEvt::Fetched { request, .. }) if *request == full)
        })
        .await;
        handle(small, source, Some(thumb), &ctx).await;
        let thumb_path = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Media(MediaEvt::Fetched { request, .. }) if *request == small)
        })
        .await;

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

        let first = fetch(&plain_ref("abc"), None, &ctx, max).await.unwrap();
        assert_eq!(std::fs::read(&first).unwrap(), BYTES);

        // The next store evicts the older oversized file, and keeps its own.
        let second = fetch(&plain_ref("def"), None, &ctx, max).await.unwrap();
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
        let (ctx, _rx) = ctx_with_client(&server, dir.path()).await;

        let cache_root = dir.path().join("cache");
        let decrypted = fetch(&source, None, &ctx, MAX_CACHE_BYTES).await.unwrap();

        assert_eq!(std::fs::read(&decrypted).unwrap(), PLAIN);
        assert!(decrypted.starts_with(cache::decrypted_dir(&cache_root)));
        // The bounded cache holds the ciphertext under the `.enc` name, and no plaintext.
        let mut stored = Vec::new();
        for entry in std::fs::read_dir(cache::dir(&cache_root)).unwrap() {
            let entry = entry.unwrap();
            let bytes = std::fs::read(entry.path()).unwrap();
            assert!(!bytes.windows(PLAIN.len()).any(|window| window == PLAIN));
            stored.push((entry.file_name().to_string_lossy().into_owned(), bytes));
        }
        assert_eq!(stored.len(), 1, "{stored:?}");
        assert!(stored[0].0.ends_with(".enc"), "{}", stored[0].0);
        assert_eq!(stored[0].1, ciphertext);

        // A second read is served from the ciphertext, decrypted again.
        let again = fetch(&source, None, &ctx, MAX_CACHE_BYTES).await.unwrap();
        assert_eq!(std::fs::read(&again).unwrap(), PLAIN);
        assert_eq!(media_requests(&server).await.len(), 1);
    }

    #[tokio::test]
    async fn encrypted_thumbnail_returns_full_file() {
        const PLAIN: &[u8] = b"a private picture, full size";
        let server = MatrixMockServer::new().await;
        let (source, ciphertext) = encrypted_ref("mxc://example.org/pic", PLAIN);
        mount_body(&server, ciphertext).await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, _rx) = ctx_with_client(&server, dir.path()).await;
        let thumb = ThumbnailSize {
            width: 32,
            height: 32,
            crop: true,
        };

        let as_thumbnail = fetch(&source, Some(thumb), &ctx, MAX_CACHE_BYTES)
            .await
            .unwrap();
        let as_full = fetch(&source, None, &ctx, MAX_CACHE_BYTES).await.unwrap();

        assert_eq!(std::fs::read(&as_thumbnail).unwrap(), PLAIN);
        assert_eq!(std::fs::read(&as_full).unwrap(), PLAIN);
        // One download and one cache entry, whatever the size asked for.
        let requests = media_requests(&server).await;
        assert_eq!(requests.len(), 1, "{requests:?}");
        assert!(!requests[0].0.contains("/thumbnail/"), "{requests:?}");
        let cached = std::fs::read_dir(cache::dir(&dir.path().join("cache")))
            .unwrap()
            .count();
        assert_eq!(cached, 1);
    }

    #[tokio::test]
    async fn corrupt_ciphertext_is_discarded() {
        const PLAIN: &[u8] = b"a private file whose cache copy gets corrupted";
        let server = MatrixMockServer::new().await;
        let uri = "mxc://example.org/corrupt";
        let (source, _ciphertext) = encrypted_ref(uri, PLAIN);
        let dir = tempfile::tempdir().unwrap();
        let cache_root = dir.path().join("cache");
        let (ctx, _rx) = ctx_with_client(&server, dir.path()).await;
        // A cached ciphertext that matches neither the key nor the hash of the source.
        let name = cache::ciphertext_key(&cache::key(&MxcUri::from(uri), None).unwrap());
        std::fs::create_dir_all(cache::dir(&cache_root)).unwrap();
        let corrupt = cache::dir(&cache_root).join(name);
        std::fs::write(&corrupt, b"not the ciphertext, the hash cannot match").unwrap();

        let err = fetch(&source, None, &ctx, MAX_CACHE_BYTES)
            .await
            .unwrap_err();

        assert!(matches!(err, MediaError::Decrypt(_)), "{err:?}");
        assert!(!corrupt.exists());
        let leftovers = std::fs::read_dir(cache::decrypted_dir(&cache_root))
            .map(|entries| entries.count())
            .unwrap_or(0);
        assert_eq!(leftovers, 0);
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
