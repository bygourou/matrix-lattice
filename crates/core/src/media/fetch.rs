//! `MediaCmd::Fetch`: answers from the disk cache, or downloads (and decrypts) into it.

use std::io;
use std::path::PathBuf;

use matrix_sdk::media::{MediaFormat, MediaRequestParameters, MediaThumbnailSettings};
use matrix_sdk::ruma::UInt;
use matrix_sdk::ruma::api::client::media::get_content_thumbnail::v3::Method;
use matrix_sdk::ruma::events::room::MediaSource;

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

/// Returns the cache file of `source`, downloading it first on a miss. `max_bytes` is the
/// cache bound that eviction enforces after a store.
async fn fetch(
    source: &MediaRef,
    thumbnail: Option<ThumbnailSize>,
    ctx: &CoreCtx,
    max_bytes: u64,
) -> Result<PathBuf, MediaError> {
    let dir = cache::dir(&ctx.config().cache_dir);
    let key = cache::key(&source.uri, thumbnail)?;
    let hit = {
        let (dir, key) = (dir.clone(), key.clone());
        blocking(move || cache::lookup(&dir, &key)).await?
    };
    if let Some(path) = hit {
        return Ok(path);
    }
    let media_source: MediaSource = serde_json::from_str(&source.source_json)?;
    let client = ctx.client().ok_or(MediaError::NotLoggedIn)?;
    let request = MediaRequestParameters {
        source: media_source,
        format: format(thumbnail),
    };
    // The SDK decrypts encrypted sources itself. Its own media store is not used (`false`):
    // the disk cache above is the only cache.
    let bytes = client.media().get_media_content(&request, false).await?;
    let stored = {
        let (dir, key) = (dir.clone(), key.clone());
        blocking(move || cache::store(&dir, &key, &bytes)).await?
    };
    let keep = stored.clone();
    let evicted = blocking(move || cache::evict(&dir, max_bytes, &keep)).await;
    if let Err(err) = evicted {
        tracing::warn!(error = %err, "media cache eviction failed");
    }
    Ok(stored)
}

/// Runs a blocking filesystem call off the async runtime.
async fn blocking<T: Send + 'static>(
    call: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> Result<T, MediaError> {
    let joined = tokio::task::spawn_blocking(call)
        .await
        .map_err(io::Error::other)?;
    Ok(joined?)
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
    use std::time::Duration;

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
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
        Mock::given(method("GET"))
            .and(path_regex(
                r"^/_matrix/(client/v1|media/v3)/(media/)?(download|thumbnail)/",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_raw(BYTES, "image/png"))
            .mount(server.server())
            .await;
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
