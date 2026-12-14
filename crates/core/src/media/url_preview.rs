//! Link previews (F30a): the homeserver's OpenGraph-like data for a link, cached in memory. Only
//! http and https links are sent; errors are answered and never cached.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use matrix_sdk::ruma::OwnedMxcUri;
use matrix_sdk::ruma::events::room::MediaSource;

use crate::api::media::{MediaRef, UrlPreview};
use crate::api::{Area, Event, MediaEvt, MxcUri, RequestId};
use crate::ctx::CoreCtx;

use super::MediaError;

/// Most previews kept in memory; the cache is emptied when it is full.
const MAX_CACHED: usize = 500;

/// Answers so far, by URL. `None` is a link with nothing to show.
#[derive(Debug, Default)]
pub(super) struct PreviewCache(Mutex<HashMap<String, Option<UrlPreview>>>);

impl PreviewCache {
    /// The answer kept for `url`, if one was stored.
    fn get(&self, url: &str) -> Option<Option<UrlPreview>> {
        self.lock().get(url).cloned()
    }

    /// Keeps `preview` for `url`, clearing the cache first when it is full.
    fn store(&self, url: &str, preview: Option<UrlPreview>) {
        let mut map = self.lock();
        if map.len() >= MAX_CACHED {
            map.clear();
        }
        map.insert(url.to_owned(), preview);
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, Option<UrlPreview>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Handles `MediaCmd::UrlPreview`: answers from the cache, or asks the homeserver once.
pub(super) async fn handle(cache: &PreviewCache, request: RequestId, url: String, ctx: &CoreCtx) {
    if !is_http(&url) {
        answer(request, url, None, ctx);
        return;
    }
    if let Some(preview) = cache.get(&url) {
        answer(request, url, preview, ctx);
        return;
    }
    match fetch(&url, ctx).await {
        Ok(data) => {
            let preview = data.as_ref().and_then(|data| to_vm(&url, data));
            cache.store(&url, preview.clone());
            answer(request, url, preview, ctx);
        }
        Err(err) => {
            tracing::warn!(error = %err, "url preview failed");
            ctx.error(Area::Media, Some(request), err.kind());
        }
    }
}

/// Emits the answer to a `UrlPreview` command.
fn answer(request: RequestId, url: String, preview: Option<UrlPreview>, ctx: &CoreCtx) {
    ctx.emit(Event::Media(MediaEvt::UrlPreview {
        request,
        url,
        preview,
    }));
}

/// True for an http or https URL; anything else is never sent to the homeserver.
fn is_http(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|parsed| matches!(parsed.scheme(), "http" | "https"))
}

/// Asks the homeserver for the preview data of `url`. `None` when it has no data.
///
/// The SDK picks the endpoint from the server's advertised versions: the authenticated
/// `/_matrix/client/v1/media/preview_url` when supported, else the legacy
/// `/_matrix/media/v3/preview_url`.
async fn fetch(url: &str, ctx: &CoreCtx) -> Result<Option<serde_json::Value>, MediaError> {
    let client = ctx.client().ok_or(MediaError::NotLoggedIn)?;
    let Some(raw) = client.media().get_media_preview(url, None).await? else {
        return Ok(None);
    };
    match serde_json::from_str(raw.get()) {
        Ok(data) => Ok(Some(data)),
        Err(err) => {
            tracing::warn!(error = %err, "url preview data is not JSON, no preview");
            Ok(None)
        }
    }
}

/// The preview of `url` from the homeserver's `data`; `None` when it has no title, description
/// or image. Empty strings count as absent, and only `mxc://` images are kept.
fn to_vm(url: &str, data: &serde_json::Value) -> Option<UrlPreview> {
    let title = text(data, "og:title");
    let description = text(data, "og:description");
    let image = text(data, "og:image")
        .filter(|uri| uri.starts_with("mxc://"))
        .and_then(|uri| plain_ref(&uri));
    if title.is_none() && description.is_none() && image.is_none() {
        return None;
    }
    Some(UrlPreview {
        url: url.to_owned(),
        title,
        description,
        site_name: text(data, "og:site_name"),
        image,
        image_width: size(data, "og:image:width"),
        image_height: size(data, "og:image:height"),
    })
}

/// A trimmed, non-empty string under `key`.
fn text(data: &serde_json::Value, key: &str) -> Option<String> {
    let value = data.get(key)?.as_str()?.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

/// A pixel size: a number, or a numeric string.
fn size(data: &serde_json::Value, key: &str) -> Option<u32> {
    match data.get(key)? {
        serde_json::Value::Number(number) => u32::try_from(number.as_u64()?).ok(),
        serde_json::Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

/// An unencrypted media reference to `uri`, built as the timeline builds them.
fn plain_ref(uri: &str) -> Option<MediaRef> {
    let source = MediaSource::Plain(OwnedMxcUri::from(uri));
    Some(MediaRef {
        uri: MxcUri::from(uri),
        source_json: serde_json::to_string(&source).ok()?,
    })
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::json;
    use tokio::sync::broadcast;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::media::test_support::ctx_with_client;
    use crate::test_util::{self, await_event};

    const PREVIEW_PATH: &str = "/_matrix/client/v1/media/preview_url";
    const PAGE: &str = "https://example.org/article";

    /// A context whose client has no cached versions and learns `versions` from the mocked
    /// `/_matrix/client/versions`, as a real homeserver would advertise them.
    async fn ctx_with_versions(
        server: &MatrixMockServer,
        dir: &Path,
        versions: Vec<&'static str>,
    ) -> (CoreCtx, broadcast::Receiver<Event>) {
        server
            .mock_versions()
            .with_versions(versions)
            .ok()
            .mount()
            .await;
        let (tx, rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir), tx);
        let client = server.client_builder().no_server_versions().build().await;
        ctx.set_client(Some(client));
        (ctx, rx)
    }

    /// Runs `handle` on `cache` and returns the answer to `request`: a preview event, or an
    /// error for it. None on timeout.
    async fn answer_of(
        cache: &PreviewCache,
        ctx: &CoreCtx,
        rx: &mut broadcast::Receiver<Event>,
        url: &str,
    ) -> (RequestId, Option<Event>) {
        let request = RequestId::next();
        handle(cache, request, url.to_owned(), ctx).await;
        let got = await_event(rx, Duration::from_secs(5), move |evt| match evt {
            Event::Media(MediaEvt::UrlPreview { request: got, .. }) => *got == request,
            Event::Error {
                area: Area::Media,
                request: Some(got),
                ..
            } => *got == request,
            _ => false,
        })
        .await;
        (request, got)
    }

    /// The preview of a `UrlPreview` answer; panics on any other answer.
    fn preview_of(evt: Option<Event>) -> Option<UrlPreview> {
        let Some(Event::Media(MediaEvt::UrlPreview { preview, .. })) = evt else {
            panic!("not a UrlPreview event: {evt:?}");
        };
        preview
    }

    #[test]
    fn url_preview_parses_open_graph() {
        let data = json!({
            "og:title": "  Matrix Blog  ",
            "og:description": "A post",
            "og:site_name": "matrix.org",
            "og:image": "mxc://example.org/abc",
            "og:image:width": 48,
            "og:image:height": 32,
            "matrix:image:size": 102_400,
        });

        let preview = to_vm(PAGE, &data).expect("a preview");

        assert_eq!(preview.url, PAGE);
        assert_eq!(preview.title.as_deref(), Some("Matrix Blog"));
        assert_eq!(preview.description.as_deref(), Some("A post"));
        assert_eq!(preview.site_name.as_deref(), Some("matrix.org"));
        assert_eq!(
            (preview.image_width, preview.image_height),
            (Some(48), Some(32))
        );
        let image = preview.image.expect("an image");
        assert_eq!(image.uri, MxcUri::from("mxc://example.org/abc"));
        let source: MediaSource = serde_json::from_str(&image.source_json).unwrap();
        assert!(matches!(source, MediaSource::Plain(uri) if uri == "mxc://example.org/abc"));
    }

    #[test]
    fn url_preview_none_without_fields() {
        assert_eq!(to_vm(PAGE, &json!({})), None);
        // Only a site name, an empty title and an image that is not mxc: nothing to show.
        let data = json!({
            "og:site_name": "matrix.org",
            "og:title": "   ",
            "og:image": "https://example.org/pic.png",
        });
        assert_eq!(to_vm(PAGE, &data), None);
    }

    #[test]
    fn url_preview_reads_numeric_string_size() {
        let data = json!({
            "og:title": "Title",
            "og:image:width": "640",
            "og:image:height": " 480 ",
        });
        let preview = to_vm(PAGE, &data).expect("a preview");
        assert_eq!(
            (preview.image_width, preview.image_height),
            (Some(640), Some(480))
        );

        let bad = json!({ "og:title": "Title", "og:image:width": "wide" });
        let preview = to_vm(PAGE, &bad).expect("a preview");
        assert_eq!(preview.image_width, None);
    }

    #[tokio::test]
    async fn url_preview_non_http_answers_none() {
        // No client: a request would answer an auth error, so a None answer shows none was sent.
        let dir = tempfile::tempdir().unwrap();
        let (tx, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), tx);
        let cache = PreviewCache::default();

        for url in ["file:///etc/passwd", "ftp://example.org/x", "not a url"] {
            let (_, got) = answer_of(&cache, &ctx, &mut rx, url).await;
            assert_eq!(preview_of(got), None, "{url}");
        }
    }

    #[tokio::test]
    async fn url_preview_parses_open_graph_from_server() {
        let server = MatrixMockServer::new().await;
        server
            .mock_authed_media_preview()
            .ok()
            .expect(1)
            .mount()
            .await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_versions(&server, dir.path(), vec!["v1.11"]).await;

        let (_, got) = answer_of(&PreviewCache::default(), &ctx, &mut rx, PAGE).await;

        let preview = preview_of(got).expect("a preview");
        assert_eq!(preview.url, PAGE);
        assert_eq!(preview.title.as_deref(), Some("Matrix Blog Post"));
        assert_eq!(
            (preview.image_width, preview.image_height),
            (Some(48), Some(48))
        );
    }

    #[tokio::test]
    async fn url_preview_falls_back_to_media_v3_below_v1_11() {
        let server = MatrixMockServer::new().await;
        server.mock_media_preview().ok().expect(1).mount().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_versions(&server, dir.path(), vec!["v1.10"]).await;

        let (_, got) = answer_of(&PreviewCache::default(), &ctx, &mut rx, PAGE).await;

        // The legacy mock serves the same data as the authenticated one, so the preview
        // parses exactly as in `url_preview_parses_open_graph_from_server`.
        let preview = preview_of(got).expect("a preview");
        assert_eq!(preview.url, PAGE);
        assert_eq!(preview.title.as_deref(), Some("Matrix Blog Post"));
        assert_eq!(
            preview.description.as_deref(),
            Some("This is a really cool blog post from matrix.org")
        );
        assert_eq!(
            (preview.image_width, preview.image_height),
            (Some(48), Some(48))
        );
        let image = preview.image.expect("an image");
        assert_eq!(
            image.uri,
            MxcUri::from("mxc://example.com/ascERGshawAWawugaAcauga")
        );
    }

    #[tokio::test]
    async fn url_preview_cached_second_time() {
        let server = MatrixMockServer::new().await;
        server
            .mock_authed_media_preview()
            .ok()
            .expect(1)
            .mount()
            .await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_client(&server, dir.path()).await;
        let cache = PreviewCache::default();

        let (_, first) = answer_of(&cache, &ctx, &mut rx, PAGE).await;
        let (_, second) = answer_of(&cache, &ctx, &mut rx, PAGE).await;

        assert!(preview_of(first).is_some());
        assert!(preview_of(second).is_some());
        // The mock expects exactly one call: the server checks it when the test ends.
    }

    #[tokio::test]
    async fn url_preview_error_answers_error() {
        let server = MatrixMockServer::new().await;
        Mock::given(method("GET"))
            .and(path(PREVIEW_PATH))
            .respond_with(ResponseTemplate::new(404).set_body_json(json!({
                "errcode": "M_NOT_FOUND",
                "error": "no preview",
            })))
            .expect(2)
            .mount(server.server())
            .await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_client(&server, dir.path()).await;
        let cache = PreviewCache::default();

        let (request, got) = answer_of(&cache, &ctx, &mut rx, PAGE).await;
        let Some(Event::Error { kind, .. }) = &got else {
            panic!("no Error event: {got:?}");
        };
        assert_eq!(kind, &crate::api::ErrorKind::NotFound);
        assert!(matches!(got, Some(Event::Error { request: Some(r), .. }) if r == request));

        // Errors are not cached: the same URL is asked again.
        let (_, again) = answer_of(&cache, &ctx, &mut rx, PAGE).await;
        assert!(matches!(again, Some(Event::Error { .. })), "{again:?}");
    }
}
