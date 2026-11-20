//! Map tiles (M5b): one raster tile of the configured tile server, fetched with the device proxy and
//! kept in memory. Only https tiles, or http on a loopback host (tests). Errors never carry the URL:
//! a tile URL reveals the place.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use futures_util::StreamExt;
use reqwest::header::{CONTENT_TYPE, HeaderValue};
use url::{Host, Url};

use crate::api::media::MapTileError;
use crate::api::settings::{ProxyError, check_proxy_url};
use crate::api::{Event, MediaEvt, RequestId};
use crate::ctx::CoreCtx;

/// The longest a tile download takes, the body included.
const TIMEOUT: Duration = Duration::from_secs(15);
/// The redirects followed by a tile download. Each target must be https, or loopback http reached
/// from a loopback host.
const MAX_REDIRECTS: usize = 3;
/// The largest tile accepted, in bytes.
const MAX_TILE_BYTES: usize = 1024 * 1024;
/// The tiles kept in memory; the oldest one is dropped first.
const CACHE_TILES: usize = 64;
/// The content types a tile may have.
const IMAGE_TYPES: [&str; 3] = ["image/png", "image/jpeg", "image/webp"];

/// The HTTP client of the tile downloads, built on first use with the device proxy of that call. The
/// proxy is fixed for the process (`CoreConfig::proxy`), so every later call gets the same one. A
/// build error is kept, so that every request fails the same way.
static CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();

/// The tiles fetched so far, by URL, oldest first. Only successful downloads are kept.
#[derive(Debug, Default)]
pub(super) struct TileCache(Mutex<VecDeque<(String, Vec<u8>)>>);

impl TileCache {
    /// The bytes kept for `url`, if any.
    fn get(&self, url: &str) -> Option<Vec<u8>> {
        self.lock()
            .iter()
            .find(|(key, _)| key == url)
            .map(|(_, bytes)| bytes.clone())
    }

    /// Keeps `bytes` for `url`, dropping the oldest tile when the cache is full.
    fn store(&self, url: &str, bytes: Vec<u8>) {
        let mut tiles = self.lock();
        if tiles.iter().any(|(key, _)| key == url) {
            return;
        }
        if tiles.len() >= CACHE_TILES {
            tiles.pop_front();
        }
        tiles.push_back((url.to_owned(), bytes));
    }

    fn lock(&self) -> MutexGuard<'_, VecDeque<(String, Vec<u8>)>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Handles `MediaCmd::MapTile`: answers from the cache, or downloads the tile once and keeps it.
pub(super) async fn handle(cache: &TileCache, request: RequestId, url: String, ctx: &CoreCtx) {
    let result = match device_client(ctx) {
        Ok(client) => tile(cache, client, &url).await,
        Err(err) => Err(err),
    };
    if let Err(err) = &result {
        tracing::warn!(error = ?err, "map tile failed");
    }
    ctx.emit(Event::Media(MediaEvt::MapTile { request, result }));
}

/// The client of the tile downloads, built with the device proxy on the first call.
fn device_client(ctx: &CoreCtx) -> Result<&'static reqwest::Client, MapTileError> {
    CLIENT
        .get_or_init(|| build_client(ctx.config().proxy.as_deref()))
        .as_ref()
        .map_err(|err| {
            tracing::warn!(error = %err, "map tile client could not be built");
            MapTileError::Network
        })
}

/// The bytes of the tile at `raw`: from the cache, or downloaded with `client` and then kept.
async fn tile(
    cache: &TileCache,
    client: &reqwest::Client,
    raw: &str,
) -> Result<Vec<u8>, MapTileError> {
    let url = checked_url(raw)?;
    if let Some(bytes) = cache.get(raw) {
        return Ok(bytes);
    }
    let bytes = download(client, url).await?;
    cache.store(raw, bytes.clone());
    Ok(bytes)
}

/// The tile `url` as a parsed URL: https, or http on a loopback host, with no credentials.
fn checked_url(raw: &str) -> Result<Url, MapTileError> {
    let url = Url::parse(raw).map_err(|_| MapTileError::InvalidUrl)?;
    let scheme_ok = match url.scheme() {
        "https" => true,
        "http" => is_loopback(&url),
        _ => false,
    };
    if scheme_ok && has_no_credentials(&url) {
        Ok(url)
    } else {
        Err(MapTileError::InvalidUrl)
    }
}

/// True for `localhost` and for loopback IP addresses.
fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(name)) => name.eq_ignore_ascii_case("localhost"),
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

/// True when the URL carries no user name and no password.
fn has_no_credentials(url: &Url) -> bool {
    url.username().is_empty() && url.password().is_none()
}

/// The redirects of a tile: at most [`MAX_REDIRECTS`], each target allowed by [`may_redirect`].
fn redirect_policy() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        let allowed = attempt
            .previous()
            .last()
            .is_some_and(|from| may_redirect(from, attempt.url()))
            && attempt.previous().len() <= MAX_REDIRECTS;
        if allowed {
            attempt.follow()
        } else {
            attempt.error("tile redirect refused")
        }
    })
}

/// A redirect from `from` to `to` is followed when `to` has no credentials and is https, or is
/// http on a loopback host reached from a loopback host.
fn may_redirect(from: &Url, to: &Url) -> bool {
    if !has_no_credentials(to) {
        return false;
    }
    match to.scheme() {
        "https" => true,
        "http" => is_loopback(from) && is_loopback(to),
        _ => false,
    }
}

/// The client settings of the tile downloads: the identifying user agent (tile servers require
/// one), the timeout and the redirect rule.
fn configure(builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    builder
        .user_agent(format!("{}/{}", brand::APP_NAME, env!("CARGO_PKG_VERSION")))
        .timeout(TIMEOUT)
        .redirect(redirect_policy())
}

/// Builds the device client: [`configure`] with the device `proxy`. The error never carries a URL.
fn build_client(proxy: Option<&str>) -> Result<reqwest::Client, String> {
    with_proxy(configure(reqwest::Client::builder()), proxy)
        .build()
        .map_err(|err| err.without_url().to_string())
}

/// Gives `builder` the device proxy, the same rule as the other clients. `None` or a blank value
/// keeps reqwest's defaults. A value that is not usable is logged and ignored, without the URL: it
/// may hold a password.
fn with_proxy(builder: reqwest::ClientBuilder, proxy: Option<&str>) -> reqwest::ClientBuilder {
    match proxy.map(str::trim).filter(|url| !url.is_empty()) {
        None => builder,
        Some(url) => match check_proxy(url) {
            Ok(proxy) => builder.proxy(proxy),
            Err(err) => {
                tracing::warn!(error = %err, "proxy setting ignored, connecting directly");
                builder
            }
        },
    }
}

/// Parses a proxy setting: the pure rule of [`check_proxy_url`], then the parser reqwest uses.
fn check_proxy(url: &str) -> Result<reqwest::Proxy, ProxyError> {
    check_proxy_url(url)?;
    reqwest::Proxy::all(url).map_err(|_| ProxyError::Invalid)
}

/// Downloads the tile at `url`: a success status, an image content type, at most
/// [`MAX_TILE_BYTES`].
async fn download(client: &reqwest::Client, url: Url) -> Result<Vec<u8>, MapTileError> {
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|_| MapTileError::Network)?;
    let status = response.status();
    if !status.is_success() {
        return Err(MapTileError::Status(status.as_u16()));
    }
    if !is_image(response.headers().get(CONTENT_TYPE)) {
        return Err(MapTileError::NotAnImage);
    }
    read_capped(response, MAX_TILE_BYTES).await
}

/// True when the content type starts with one of [`IMAGE_TYPES`] (case and leading spaces ignored).
fn is_image(content_type: Option<&HeaderValue>) -> bool {
    content_type
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            let value = value.trim_start().to_ascii_lowercase();
            IMAGE_TYPES.iter().any(|kind| value.starts_with(*kind))
        })
}

/// The body of `response`, at most `cap` bytes. Fails with `TooLarge` when it is bigger: judged by
/// the announced length first, then by the bytes received.
async fn read_capped(response: reqwest::Response, cap: usize) -> Result<Vec<u8>, MapTileError> {
    if response
        .content_length()
        .is_some_and(|len| len > cap as u64)
    {
        return Err(MapTileError::TooLarge);
    }
    let mut bytes = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| MapTileError::Network)?;
        if bytes.len() + chunk.len() > cap {
            return Err(MapTileError::TooLarge);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use wiremock::matchers::any;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    /// A client like the device one, but without the environment proxy: the loopback mocks are
    /// reached directly.
    fn test_client() -> reqwest::Client {
        configure(reqwest::Client::builder().no_proxy())
            .build()
            .unwrap()
    }

    /// A PNG signature and a few more bytes.
    fn png() -> Vec<u8> {
        vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 1, 2, 3]
    }

    /// A server that answers every request with `status`, `content_type` and `body`.
    async fn serve(status: u16, content_type: &str, body: Vec<u8>) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(any())
            .respond_with(
                ResponseTemplate::new(status)
                    .insert_header("content-type", content_type)
                    .set_body_bytes(body),
            )
            .mount(&server)
            .await;
        server
    }

    #[tokio::test]
    async fn map_tile_fetches_png() {
        let server = serve(200, "image/png", png()).await;
        let url = format!("{}/12/2048/1360.png", server.uri());
        assert_eq!(
            tile(&TileCache::default(), &test_client(), &url).await,
            Ok(png())
        );
    }

    #[tokio::test]
    async fn map_tile_rejects_http_remote() {
        let url = "http://tiles.example.org/12/2048/1360.png";
        assert_eq!(
            tile(&TileCache::default(), &test_client(), url).await,
            Err(MapTileError::InvalidUrl)
        );
    }

    #[tokio::test]
    async fn map_tile_rejects_userinfo() {
        let url = "https://user:secret@tiles.example.org/12/2048/1360.png";
        assert_eq!(
            tile(&TileCache::default(), &test_client(), url).await,
            Err(MapTileError::InvalidUrl)
        );
    }

    #[tokio::test]
    async fn map_tile_rejects_non_image() {
        let server = serve(200, "text/html; charset=utf-8", b"<html>".to_vec()).await;
        let url = format!("{}/1/0/0.png", server.uri());
        assert_eq!(
            tile(&TileCache::default(), &test_client(), &url).await,
            Err(MapTileError::NotAnImage)
        );
    }

    #[tokio::test]
    async fn map_tile_rejects_oversized() {
        let server = serve(200, "image/png", vec![0u8; MAX_TILE_BYTES + 1]).await;
        let url = format!("{}/1/0/0.png", server.uri());
        assert_eq!(
            tile(&TileCache::default(), &test_client(), &url).await,
            Err(MapTileError::TooLarge)
        );
    }

    #[tokio::test]
    async fn map_tile_reports_status() {
        let server = serve(503, "text/plain", b"busy".to_vec()).await;
        let url = format!("{}/1/0/0.png", server.uri());
        assert_eq!(
            tile(&TileCache::default(), &test_client(), &url).await,
            Err(MapTileError::Status(503))
        );
    }

    /// The number of requests the server has received so far.
    async fn hits(server: &MockServer) -> usize {
        server
            .received_requests()
            .await
            .map_or(0, |requests| requests.len())
    }

    #[tokio::test]
    async fn map_tile_cache_hits_without_network() {
        let server = serve(200, "image/png", png()).await;
        let url = format!("{}/1/0/0.png", server.uri());
        let cache = TileCache::default();
        let client = test_client();
        assert_eq!(tile(&cache, &client, &url).await, Ok(png()));
        assert_eq!(hits(&server).await, 1);
        // The second answer comes from the cache: the server sees no new request.
        assert_eq!(tile(&cache, &client, &url).await, Ok(png()));
        assert_eq!(hits(&server).await, 1);
    }

    #[tokio::test]
    async fn map_tile_cache_evicts_oldest() {
        let server = serve(200, "image/png", png()).await;
        let cache = TileCache::default();
        let client = test_client();
        let urls: Vec<String> = (0..=CACHE_TILES)
            .map(|i| format!("{}/{i}/0/0.png", server.uri()))
            .collect();
        for url in &urls {
            assert!(tile(&cache, &client, url).await.is_ok());
        }
        assert_eq!(hits(&server).await, CACHE_TILES + 1);
        // The second tile is still kept: no new request.
        assert_eq!(tile(&cache, &client, &urls[1]).await, Ok(png()));
        assert_eq!(hits(&server).await, CACHE_TILES + 1);
        // The first tile was the oldest, so it was evicted: the server is asked again.
        assert_eq!(tile(&cache, &client, &urls[0]).await, Ok(png()));
        assert_eq!(hits(&server).await, CACHE_TILES + 2);
    }
}
