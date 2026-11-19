//! The GIF picker (W10): the GIF providers' search and the image previews over `https://`, the API
//! keys in the keyring, and the provider and favourites in the extras store. The handler in
//! `mod.rs` only dispatches here. Keys never leave the core: the settings only list the providers
//! that have one. Searches and previews need the GIF picker feature on for the account, and only
//! reach the hosts of the providers (`giphy.com`, `klipy.com`).

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use futures_util::StreamExt;
use reqwest::StatusCode;
use serde_json::Value;
use url::Url;

use crate::api::extras::{FeatureId, Gif, GifBytes, GifImage, GifProvider, Secret};
use crate::api::settings::{ProxyError, check_proxy_url};
use crate::api::{Area, Event, ExtrasEvt, RequestId};
use crate::ctx::CoreCtx;
use crate::ports::SecretStore;

use super::error::ExtrasError;
use super::features::{self, StoreState};
use super::store::{ExtrasStore, keyring_error};

/// The number of GIFs asked to a provider by one search.
const SEARCH_LIMIT: u32 = 24;
/// The time one request to a provider or a preview server may take.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
/// The time a full GIF download may take in all: it is bigger than a preview.
const FULL_TIMEOUT: Duration = Duration::from_secs(120);
/// The time a full GIF download may wait between two reads of its body.
const READ_TIMEOUT: Duration = Duration::from_secs(20);
/// The size of the largest answer of a provider that is read.
const MAX_JSON_BYTES: usize = 1024 * 1024;
/// The size of the largest image that is downloaded.
const MAX_PREVIEW_BYTES: usize = 10 * 1024 * 1024;
/// The size of the largest full GIF that is downloaded to be sent.
const MAX_GIF_BYTES: usize = 20 * 1024 * 1024;
/// The number of characters of the GIF ID kept in the file name of a download.
const MAX_NAME_CHARS: usize = 100;
/// The number of redirects followed by a preview download. Each target must be an allowed host.
const MAX_REDIRECTS: usize = 5;
/// The domains of the GIF providers: their hosts and the subdomains of them are allowed.
const ALLOWED_DOMAINS: [&str; 2] = ["giphy.com", "klipy.com"];
/// The Giphy search endpoint.
const GIPHY_SEARCH: &str = "https://api.giphy.com/v1/gifs/search";
/// The Klipy search endpoint.
const KLIPY_SEARCH: &str = "https://api.klipy.com/v2/search";

/// The HTTP client of the provider answers. It follows no redirect.
static API_CLIENT: ClientSlot = ClientSlot::new(api_client);
/// The HTTP client of the preview downloads.
static PREVIEW_CLIENT: ClientSlot = ClientSlot::new(preview_client);
/// The HTTP client of the full GIF downloads: a longer total timeout and a read timeout.
static FULL_CLIENT: ClientSlot = ClientSlot::new(full_client);

/// An HTTP client, built on first use by `build`, with the device proxy of that first call. The
/// proxy is fixed for the process (`CoreConfig::proxy`, a change needs a restart), so every later
/// call gets the same one. A build error is kept, so that every request fails the same way.
pub(super) struct ClientSlot {
    cell: OnceLock<Result<reqwest::Client, String>>,
    build: fn(Option<&str>) -> Result<reqwest::Client, String>,
}

impl ClientSlot {
    pub(super) const fn new(build: fn(Option<&str>) -> Result<reqwest::Client, String>) -> Self {
        Self {
            cell: OnceLock::new(),
            build,
        }
    }

    /// The client, built with `proxy` if it is the first call, or the error that building it gave.
    pub(super) fn get(
        &'static self,
        proxy: Option<&str>,
    ) -> Result<&'static reqwest::Client, ExtrasError> {
        self.cell
            .get_or_init(|| (self.build)(proxy))
            .as_ref()
            .map_err(|err| ExtrasError::Network(err.clone()))
    }
}

/// The settings of an account, as the UI sees them.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Settings {
    /// The provider the account uses.
    pub(super) provider: GifProvider,
    /// The providers with a non-empty API key stored.
    pub(super) has_key: Vec<GifProvider>,
    /// The favourite GIFs, newest added first.
    pub(super) favourites: Vec<Gif>,
}

/// The `GifSettings` event for `settings`, answering `request` or pushed when `request` is `None`.
pub(super) fn event(request: Option<RequestId>, settings: Settings) -> Event {
    Event::Extras(ExtrasEvt::GifSettings {
        request,
        provider: settings.provider,
        has_key: settings.has_key,
        favourites: settings.favourites,
    })
}

/// Handles `ExtrasCmd::GetGifSettings`.
pub(super) async fn get_settings(state: &Arc<StoreState>, request: RequestId, ctx: &CoreCtx) {
    let result = for_account(state, ctx, settings).await;
    answer_settings(request, result, ctx);
}

/// Handles `ExtrasCmd::SetGifProvider`: stores the provider, then answers with the settings.
pub(super) async fn set_provider(
    state: &Arc<StoreState>,
    request: RequestId,
    provider: GifProvider,
    ctx: &CoreCtx,
) {
    let result = for_account(state, ctx, move |store, secrets, user_id| {
        store.set_gif_provider(provider)?;
        settings(store, secrets, user_id)
    })
    .await;
    answer_settings(request, result, ctx);
}

/// Handles `ExtrasCmd::SetGifKey`: stores the trimmed key in the keyring, or deletes the stored one
/// when the key is missing or blank. Answers with the settings.
pub(super) async fn set_key(
    state: &Arc<StoreState>,
    request: RequestId,
    provider: GifProvider,
    key: Option<Secret>,
    ctx: &CoreCtx,
) {
    let key = key
        .map(|key| key.0.trim().to_owned())
        .filter(|key| !key.is_empty());
    let result = for_account(state, ctx, move |store, secrets, user_id| {
        let name = key_name(user_id, provider);
        match &key {
            Some(key) => secrets.set(&name, key).map_err(keyring_error)?,
            None => secrets.delete(&name).map_err(keyring_error)?,
        }
        settings(store, secrets, user_id)
    })
    .await;
    answer_settings(request, result, ctx);
}

/// Handles `ExtrasCmd::AddGifFavourite`: checks the GIF, adds it (or moves it to the top), then
/// answers with the settings. A GIF that is not usable is refused with `InvalidGif`.
pub(super) async fn add_favourite(
    state: &Arc<StoreState>,
    request: RequestId,
    gif: Gif,
    ctx: &CoreCtx,
) {
    let result = match valid_gif(&gif) {
        Ok(()) => {
            for_account(state, ctx, move |store, secrets, user_id| {
                store.add_gif_favourite(&gif)?;
                settings(store, secrets, user_id)
            })
            .await
        }
        Err(err) => Err(err),
    };
    answer_settings(request, result, ctx);
}

/// Handles `ExtrasCmd::RemoveGifFavourite`: removes the GIF if it is a favourite, then answers with
/// the settings.
pub(super) async fn remove_favourite(
    state: &Arc<StoreState>,
    request: RequestId,
    provider: GifProvider,
    id: String,
    ctx: &CoreCtx,
) {
    let result = for_account(state, ctx, move |store, secrets, user_id| {
        store.remove_gif_favourite(provider, &id)?;
        settings(store, secrets, user_id)
    })
    .await;
    answer_settings(request, result, ctx);
}

/// Handles `ExtrasCmd::SearchGifs`: asks the provider with the account's key, and answers with the
/// GIFs found. The query is trimmed; a blank one is refused.
pub(super) async fn search(
    state: &Arc<StoreState>,
    request: RequestId,
    provider: GifProvider,
    query: String,
    ctx: &CoreCtx,
) {
    let result = match query_of(&query) {
        Ok(query) => search_gifs(state, provider, &query, ctx)
            .await
            .map(|gifs| (query, gifs)),
        Err(err) => Err(err),
    };
    match result {
        Ok((query, gifs)) => ctx.emit(Event::Extras(ExtrasEvt::GifResults {
            request,
            provider,
            query,
            gifs,
        })),
        Err(err) => ctx.error(Area::Extras, Some(request), err.kind()),
    }
}

/// Handles `ExtrasCmd::FetchGifPreview`: downloads the image at an `https://` URL of a provider's
/// host, and answers with its bytes.
pub(super) async fn fetch_preview(
    state: &Arc<StoreState>,
    request: RequestId,
    url: String,
    ctx: &CoreCtx,
) {
    match fetch_image(state, &url, MAX_PREVIEW_BYTES, &PREVIEW_CLIENT, ctx).await {
        Ok(bytes) => ctx.emit(Event::Extras(ExtrasEvt::GifPreview {
            request,
            url,
            bytes,
        })),
        Err(err) => ctx.error(Area::Extras, Some(request), err.kind()),
    }
}

/// Handles `ExtrasCmd::DownloadGif`: checks the GIF, downloads its full image (at most
/// [`MAX_GIF_BYTES`]) and answers with the file, named after the GIF.
pub(super) async fn download(state: &Arc<StoreState>, request: RequestId, gif: Gif, ctx: &CoreCtx) {
    match download_full(state, &gif, ctx).await {
        Ok((name, mime, bytes)) => ctx.emit(Event::Extras(ExtrasEvt::GifFile {
            request,
            name,
            mime,
            bytes: GifBytes(Arc::new(bytes)),
        })),
        Err(err) => ctx.error(Area::Extras, Some(request), err.kind()),
    }
}

/// The file name, MIME type and bytes of the full image of `gif`. The MIME type is checked before
/// the download, so that no request is sent for a file that cannot be named.
async fn download_full(
    state: &Arc<StoreState>,
    gif: &Gif,
    ctx: &CoreCtx,
) -> Result<(String, String, Vec<u8>), ExtrasError> {
    valid_gif(gif)?;
    let name = file_name(&gif.id, &gif.full.mime)?;
    let bytes = fetch_image(state, &gif.full.url, MAX_GIF_BYTES, &FULL_CLIENT, ctx).await?;
    Ok((name, gif.full.mime.clone(), bytes))
}

/// The file name of a GIF: its ID without the characters that a file name should not carry (at
/// most [`MAX_NAME_CHARS`] of them), then the extension of `mime`. A stem that Windows reserves
/// (`CON`, `COM1`...) gets a `_` in front. `InvalidGif` for a MIME type that is not `image/gif` or
/// `image/webp`.
fn file_name(id: &str, mime: &str) -> Result<String, ExtrasError> {
    let extension = match mime {
        "image/gif" => "gif",
        "image/webp" => "webp",
        _ => return Err(ExtrasError::InvalidGif),
    };
    let stem: String = id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .take(MAX_NAME_CHARS)
        .collect();
    let stem = if stem.is_empty() { "gif" } else { &stem };
    if is_windows_reserved(stem) {
        return Ok(format!("_{stem}.{extension}"));
    }
    Ok(format!("{stem}.{extension}"))
}

/// Whether `stem` is a device name Windows reserves, whatever the case: `CON`, `PRN`, `AUX`, `NUL`,
/// `COM1` to `COM9` and `LPT1` to `LPT9`.
fn is_windows_reserved(stem: &str) -> bool {
    let upper = stem.to_ascii_uppercase();
    match upper.as_str() {
        "CON" | "PRN" | "AUX" | "NUL" => true,
        _ => {
            let number = upper
                .strip_prefix("COM")
                .or_else(|| upper.strip_prefix("LPT"));
            number.is_some_and(|digits| {
                digits.len() == 1 && digits.as_bytes()[0].is_ascii_digit() && digits != "0"
            })
        }
    }
}

/// The settings of the account: its provider, the providers with a key, and its favourites.
pub(super) fn settings(
    store: &ExtrasStore,
    secrets: &dyn SecretStore,
    user_id: &str,
) -> Result<Settings, ExtrasError> {
    Ok(Settings {
        provider: store.gif_provider()?,
        has_key: has_keys(secrets, user_id)?,
        favourites: store.gif_favourites()?,
    })
}

/// The settings pushed at login. A keyring that cannot be read gives no provider with a key, with a
/// warning: the other pushes of the login must still happen. The key itself is never logged.
pub(super) fn push_settings(
    store: &ExtrasStore,
    secrets: &dyn SecretStore,
    user_id: &str,
) -> Result<Settings, ExtrasError> {
    let has_key = match has_keys(secrets, user_id) {
        Ok(has_key) => has_key,
        Err(err) => {
            tracing::warn!(error = %err, "GIF keys unreadable at login");
            Vec::new()
        }
    };
    Ok(Settings {
        provider: store.gif_provider()?,
        has_key,
        favourites: store.gif_favourites()?,
    })
}

/// The providers that have a non-empty key for `user_id`.
fn has_keys(secrets: &dyn SecretStore, user_id: &str) -> Result<Vec<GifProvider>, ExtrasError> {
    let mut has_key = Vec::new();
    for provider in GifProvider::ALL {
        if stored_key(secrets, user_id, provider)?.is_some() {
            has_key.push(provider);
        }
    }
    Ok(has_key)
}

/// Runs `f` on a blocking thread with the store and the keyring of the logged-in account. Fails
/// with `NoAccount` when the account changed during the work: the answer must not go to another
/// account.
async fn for_account<T, F>(state: &Arc<StoreState>, ctx: &CoreCtx, f: F) -> Result<T, ExtrasError>
where
    F: FnOnce(&ExtrasStore, &dyn SecretStore, &str) -> Result<T, ExtrasError> + Send + 'static,
    T: Send + 'static,
{
    let owner = features::logged_in_user(ctx).ok_or(ExtrasError::NoAccount)?;
    let store = features::open_for(state, owner.clone(), ctx).await?;
    let secrets = Arc::clone(ctx.secrets());
    let user_id = owner.clone();
    let value = features::blocking(move || f(&store, secrets.as_ref(), &user_id)).await?;
    still_owner(ctx, &owner)?;
    Ok(value)
}

/// The logged-in account, once its GIF picker is checked to be on. Fails with `NoAccount` without an
/// account and with `FeatureOff` when the feature is off. No request is sent before this passes.
async fn picker_owner(state: &Arc<StoreState>, ctx: &CoreCtx) -> Result<String, ExtrasError> {
    let owner = features::logged_in_user(ctx).ok_or(ExtrasError::NoAccount)?;
    let store = features::open_for(state, owner.clone(), ctx).await?;
    let enabled = features::blocking(move || store.enabled_features()).await?;
    if !enabled.contains(&FeatureId::GifPicker) {
        return Err(ExtrasError::FeatureOff);
    }
    still_owner(ctx, &owner)?;
    Ok(owner)
}

/// Fails with `NoAccount` when the logged-in account is no longer `owner`.
fn still_owner(ctx: &CoreCtx, owner: &str) -> Result<(), ExtrasError> {
    if features::logged_in_user(ctx).as_deref() == Some(owner) {
        Ok(())
    } else {
        Err(ExtrasError::NoAccount)
    }
}

/// The trimmed search query, `EmptyQuery` when nothing is left.
fn query_of(raw: &str) -> Result<String, ExtrasError> {
    let query = raw.trim();
    if query.is_empty() {
        Err(ExtrasError::EmptyQuery)
    } else {
        Ok(query.to_owned())
    }
}

/// Searches with the key of the logged-in account. Fails with `NoAccount` without an account,
/// `FeatureOff` when the picker is off and `GifKeyMissing` without a key for the provider.
async fn search_gifs(
    state: &Arc<StoreState>,
    provider: GifProvider,
    query: &str,
    ctx: &CoreCtx,
) -> Result<Vec<Gif>, ExtrasError> {
    let owner = picker_owner(state, ctx).await?;
    let secrets = Arc::clone(ctx.secrets());
    let user_id = owner.clone();
    let key = features::blocking(move || stored_key(secrets.as_ref(), &user_id, provider))
        .await?
        .ok_or(ExtrasError::GifKeyMissing)?;
    let body = get_json(search_url(provider, &key, query)?, ctx).await?;
    let gifs = match provider {
        GifProvider::Giphy => parse_giphy(&body)?,
        GifProvider::Klipy => parse_klipy(&body)?,
    };
    still_owner(ctx, &owner)?;
    Ok(gifs)
}

/// The keyring entry of the key of `provider` for `user_id`.
fn key_name(user_id: &str, provider: GifProvider) -> String {
    format!("{user_id}/gif-key-{}", provider.key())
}

/// The API key of `provider` for `user_id`, `None` when none is stored or it is empty.
fn stored_key(
    secrets: &dyn SecretStore,
    user_id: &str,
    provider: GifProvider,
) -> Result<Option<String>, ExtrasError> {
    let key = secrets
        .get(&key_name(user_id, provider))
        .map_err(keyring_error)?;
    Ok(key.filter(|key| !key.is_empty()))
}

/// The search URL of `provider`, with the key and the query encoded as query parameters.
fn search_url(provider: GifProvider, key: &str, query: &str) -> Result<Url, ExtrasError> {
    let limit = SEARCH_LIMIT.to_string();
    let parsed = match provider {
        GifProvider::Giphy => Url::parse_with_params(
            GIPHY_SEARCH,
            [
                ("api_key", key),
                ("q", query),
                ("limit", limit.as_str()),
                ("rating", "g"),
                ("lang", "en"),
            ],
        ),
        GifProvider::Klipy => Url::parse_with_params(
            KLIPY_SEARCH,
            [
                ("key", key),
                ("q", query),
                ("limit", limit.as_str()),
                ("contentfilter", "high"),
                ("media_filter", "tinygif,gif"),
            ],
        ),
    };
    parsed.map_err(|err| ExtrasError::Provider(format!("bad search URL: {err}")))
}

/// Parses a Giphy search answer: the `data` items that have an ID and usable images.
fn parse_giphy(body: &Value) -> Result<Vec<Gif>, ExtrasError> {
    Ok(list(body, "data")?.iter().filter_map(giphy_gif).collect())
}

/// One Giphy item, `None` when it has no ID or no usable image.
fn giphy_gif(item: &Value) -> Option<Gif> {
    let id = item.get("id")?.as_str()?;
    let images = item.get("images")?;
    Some(Gif {
        provider: GifProvider::Giphy,
        id: id.to_owned(),
        title: text(item, "title"),
        preview: giphy_image(images, &["fixed_width", "preview_gif", "downsized"])?,
        full: giphy_image(images, &["original", "downsized"])?,
    })
}

/// The first usable image of the Giphy `images` named in `names`.
fn giphy_image(images: &Value, names: &[&str]) -> Option<GifImage> {
    names.iter().find_map(|name| {
        let media = images.get(*name)?;
        image(
            media.get("url")?.as_str()?,
            number(media.get("width")),
            number(media.get("height")),
        )
    })
}

/// Parses a Klipy search answer: the `results` items that have an ID and usable media.
fn parse_klipy(body: &Value) -> Result<Vec<Gif>, ExtrasError> {
    Ok(list(body, "results")?
        .iter()
        .filter_map(klipy_gif)
        .collect())
}

/// One Klipy item, `None` when it has no ID or no usable media.
fn klipy_gif(item: &Value) -> Option<Gif> {
    let id = match item.get("id")? {
        Value::String(id) => id.clone(),
        Value::Number(id) => id.to_string(),
        _ => return None,
    };
    let formats = item.get("media_formats")?;
    let mut title = text(item, "title");
    if title.is_empty() {
        title = text(item, "content_description");
    }
    Some(Gif {
        provider: GifProvider::Klipy,
        id,
        title,
        preview: klipy_image(formats, &["tinygif", "gif"])?,
        full: klipy_image(formats, &["gif", "mediumgif"])?,
    })
}

/// The first usable media of the Klipy `media_formats` named in `names`.
fn klipy_image(formats: &Value, names: &[&str]) -> Option<GifImage> {
    names.iter().find_map(|name| {
        let media = formats.get(*name)?;
        let dims = media.get("dims").and_then(Value::as_array);
        image(
            media.get("url")?.as_str()?,
            number(dims.and_then(|dims| dims.first())),
            number(dims.and_then(|dims| dims.get(1))),
        )
    })
}

/// An image of a GIF at `url`, `None` when the URL is not `https://` on an allowed host or the file
/// is a video. The MIME type comes from the extension: `image/webp` for `.webp`, `image/gif`
/// otherwise.
fn image(url: &str, width: u32, height: u32) -> Option<GifImage> {
    if !Url::parse(url).is_ok_and(|parsed| allowed_host(&parsed)) {
        return None;
    }
    let path = url.split(['?', '#']).next()?.to_ascii_lowercase();
    if path.ends_with(".mp4") || path.ends_with(".webm") {
        return None;
    }
    let mime = if path.ends_with(".webp") {
        "image/webp"
    } else {
        "image/gif"
    };
    Some(GifImage {
        url: url.to_owned(),
        width,
        height,
        mime: mime.to_owned(),
    })
}

/// Whether a GIF can be stored as a favourite: an ID, and two images on an allowed host, each one
/// an image. Fails with `InvalidGif` otherwise.
fn valid_gif(gif: &Gif) -> Result<(), ExtrasError> {
    let images_ok = [&gif.preview, &gif.full].into_iter().all(|image| {
        image.mime.starts_with("image/")
            && Url::parse(&image.url).is_ok_and(|url| allowed_host(&url))
    });
    if gif.id.trim().is_empty() || !images_ok {
        return Err(ExtrasError::InvalidGif);
    }
    Ok(())
}

/// Whether `url` is `https://` on a provider's domain: the domain itself or one of its subdomains.
fn allowed_host(url: &Url) -> bool {
    url.scheme() == "https"
        && url
            .host_str()
            .is_some_and(|host| ALLOWED_DOMAINS.iter().any(|domain| is_under(host, domain)))
}

/// Whether `host` is `domain` or a subdomain of it. `evilgiphy.com` is not under `giphy.com`.
fn is_under(host: &str, domain: &str) -> bool {
    host.strip_suffix(domain)
        .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
}

/// The array `field` of an answer. Fails with `Provider` when the answer has none.
fn list<'a>(body: &'a Value, field: &str) -> Result<&'a [Value], ExtrasError> {
    body.get(field)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(|| ExtrasError::Provider(format!("no `{field}` list in the answer")))
}

/// The string `field` of an item, empty when it is missing.
fn text(item: &Value, field: &str) -> String {
    item.get(field)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// A pixel size, written as a string (Giphy) or a number; 0 when missing or not a size.
fn number(value: Option<&Value>) -> u32 {
    let parsed = match value {
        Some(Value::String(text)) => text.parse::<u32>().ok(),
        Some(Value::Number(number)) => number.as_u64().and_then(|n| u32::try_from(n).ok()),
        _ => None,
    };
    parsed.unwrap_or(0)
}

/// The client of the provider answers: no redirect, the request timeout.
fn api_client(proxy: Option<&str>) -> Result<reqwest::Client, String> {
    build_client(
        reqwest::redirect::Policy::none(),
        REQUEST_TIMEOUT,
        None,
        proxy,
    )
}

/// The client of the previews: the request timeout, and the redirects of [`preview_redirect`].
fn preview_client(proxy: Option<&str>) -> Result<reqwest::Client, String> {
    build_client(preview_redirect(), REQUEST_TIMEOUT, None, proxy)
}

/// The client of the full GIFs: the longer [`FULL_TIMEOUT`], a [`READ_TIMEOUT`] between reads, and
/// the redirects of [`preview_redirect`].
fn full_client(proxy: Option<&str>) -> Result<reqwest::Client, String> {
    build_client(preview_redirect(), FULL_TIMEOUT, Some(READ_TIMEOUT), proxy)
}

/// Builds a client with the total `timeout`, an optional read timeout, the `redirect` rule, and
/// the device `proxy` (see [`with_proxy`]).
pub(super) fn build_client(
    redirect: reqwest::redirect::Policy,
    timeout: Duration,
    read_timeout: Option<Duration>,
    proxy: Option<&str>,
) -> Result<reqwest::Client, String> {
    let user_agent = format!("{} ({})", brand::APP_NAME, brand::APP_URL);
    let mut builder = reqwest::Client::builder()
        .user_agent(user_agent)
        .timeout(timeout)
        .redirect(redirect);
    if let Some(read_timeout) = read_timeout {
        builder = builder.read_timeout(read_timeout);
    }
    with_proxy(builder, proxy)
        .build()
        .map_err(|err| err.without_url().to_string())
}

/// Gives `builder` the device proxy, the same rule as the session clients. `None` or a blank value
/// keeps reqwest's defaults (`HTTP_PROXY`, `HTTPS_PROXY`, `NO_PROXY` from the environment). A value
/// that is not an `http` or `https` URL, or that reqwest does not parse, is logged and ignored.
/// The warning never shows the URL: it may hold a password.
pub(super) fn with_proxy(
    builder: reqwest::ClientBuilder,
    proxy: Option<&str>,
) -> reqwest::ClientBuilder {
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

/// Parses a proxy setting: the pure rule of [`check_proxy_url`], then the parser reqwest uses for
/// the proxy itself. The errors never carry the URL.
fn check_proxy(url: &str) -> Result<reqwest::Proxy, ProxyError> {
    check_proxy_url(url)?;
    reqwest::Proxy::all(url).map_err(|_| ProxyError::Invalid)
}

/// The redirects of a preview: followed only to an allowed host, at most [`MAX_REDIRECTS`].
fn preview_redirect() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if allowed_host(attempt.url()) && attempt.previous().len() < MAX_REDIRECTS {
            attempt.follow()
        } else {
            attempt.error("redirect refused: not an allowed host or too many redirects")
        }
    })
}

/// The preview URL as `https://` on an allowed host. `InsecureUrl` when it is not `https://`, and
/// `InvalidGif` when its host is not a provider's.
fn preview_url(raw: &str) -> Result<Url, ExtrasError> {
    let url = Url::parse(raw).map_err(|_| ExtrasError::InsecureUrl(raw.to_owned()))?;
    if url.scheme() != "https" {
        return Err(ExtrasError::InsecureUrl(raw.to_owned()));
    }
    if !allowed_host(&url) {
        return Err(ExtrasError::InvalidGif);
    }
    Ok(url)
}

/// A transport failure, without the URL (a search URL carries the key).
pub(super) fn network(err: reqwest::Error) -> ExtrasError {
    ExtrasError::Network(err.without_url().to_string())
}

/// `Http` for an error status.
pub(super) fn check_status(status: StatusCode) -> Result<(), ExtrasError> {
    if status.is_success() {
        Ok(())
    } else {
        Err(ExtrasError::Http(status.as_u16()))
    }
}

/// The body of `response`, at most `cap` bytes. Fails with `TooLarge` when it is bigger: judged by
/// the announced length first, then by the bytes received.
pub(super) async fn read_capped(
    response: reqwest::Response,
    cap: usize,
) -> Result<Vec<u8>, ExtrasError> {
    if response
        .content_length()
        .is_some_and(|len| len > cap as u64)
    {
        return Err(ExtrasError::TooLarge);
    }
    let mut bytes = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(network)?;
        if bytes.len() + chunk.len() > cap {
            return Err(ExtrasError::TooLarge);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

/// Fetches a JSON answer of a provider, at most [`MAX_JSON_BYTES`].
async fn get_json(url: Url, ctx: &CoreCtx) -> Result<Value, ExtrasError> {
    let client = API_CLIENT.get(ctx.config().proxy.as_deref())?;
    let response = client.get(url).send().await.map_err(network)?;
    check_status(response.status())?;
    let body = read_capped(response, MAX_JSON_BYTES).await?;
    serde_json::from_slice(&body).map_err(|err| ExtrasError::Provider(err.to_string()))
}

/// Downloads the image at `raw` with `client`, for the account with its GIF picker on, at most
/// `cap` bytes. The answer must still belong to that account when it is ready.
async fn fetch_image(
    state: &Arc<StoreState>,
    raw: &str,
    cap: usize,
    client: &'static ClientSlot,
    ctx: &CoreCtx,
) -> Result<Vec<u8>, ExtrasError> {
    let url = preview_url(raw)?;
    let owner = picker_owner(state, ctx).await?;
    let client = client.get(ctx.config().proxy.as_deref())?;
    let response = client.get(url).send().await.map_err(network)?;
    check_status(response.status())?;
    let bytes = read_capped(response, cap).await?;
    still_owner(ctx, &owner)?;
    Ok(bytes)
}

/// Emits the answer to a settings command, or the error the UI can show.
fn answer_settings(request: RequestId, result: Result<Settings, ExtrasError>, ctx: &CoreCtx) {
    match result {
        Ok(settings) => ctx.emit(event(Some(request), settings)),
        Err(err) => ctx.error(Area::Extras, Some(request), err.kind()),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::json;
    use tokio::sync::broadcast;

    use super::*;
    use crate::api::extras::Secret;
    use crate::api::{ErrorKind, ExtrasCmd};
    use crate::ctx::AreaHandler;
    use crate::extras::ExtrasHandler;
    use crate::ports::{CoreConfig, PortError, SecretStore};
    use crate::test_util::{self, MemorySecrets, await_event};

    /// A context over `config`, and the receiver for the events it emits.
    fn ctx_with(config: CoreConfig) -> (CoreCtx, broadcast::Receiver<Event>) {
        let (events, rx) = broadcast::channel(64);
        (CoreCtx::new(config, events), rx)
    }

    /// A context in `dir` with the in-memory fakes of `test_util`.
    fn new_ctx(dir: &Path) -> (CoreCtx, broadcast::Receiver<Event>) {
        ctx_with(test_util::test_config(dir))
    }

    /// The answer to `request`: a GIF answer or an error carrying the request.
    async fn next_answer(rx: &mut broadcast::Receiver<Event>, request: RequestId) -> Option<Event> {
        await_event(rx, Duration::from_secs(5), move |evt| match evt {
            Event::Extras(ExtrasEvt::GifSettings {
                request: Some(r), ..
            }) => *r == request,
            Event::Extras(ExtrasEvt::GifResults { request: r, .. }) => *r == request,
            Event::Extras(ExtrasEvt::GifPreview { request: r, .. }) => *r == request,
            Event::Extras(ExtrasEvt::GifFile { request: r, .. }) => *r == request,
            Event::Error {
                request: Some(r), ..
            } => *r == request,
            _ => false,
        })
        .await
    }

    /// Handles `cmd` and returns its answer.
    async fn send(
        handler: &ExtrasHandler,
        ctx: &CoreCtx,
        rx: &mut broadcast::Receiver<Event>,
        cmd: ExtrasCmd,
        request: RequestId,
    ) -> Option<Event> {
        handler.handle(cmd, ctx).await;
        next_answer(rx, request).await
    }

    /// Turns the GIF picker on for the logged-in account.
    async fn enable_picker(
        handler: &ExtrasHandler,
        ctx: &CoreCtx,
        rx: &mut broadcast::Receiver<Event>,
    ) {
        let set = RequestId::next();
        handler
            .handle(
                ExtrasCmd::SetFeature {
                    request: set,
                    feature: FeatureId::GifPicker,
                    enabled: true,
                },
                ctx,
            )
            .await;
        let answer = await_event(rx, Duration::from_secs(5), move |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::Features {
                    request: Some(r), ..
                }) if *r == set
            )
        })
        .await;
        assert!(answer.is_some(), "the feature was not set");
    }

    /// A GIF of Giphy with the ID `id`.
    fn sample(id: &str) -> Gif {
        let image = |name: &str| GifImage {
            url: format!("https://media.giphy.com/{id}/{name}.gif"),
            width: 200,
            height: 100,
            mime: "image/gif".to_owned(),
        };
        Gif {
            provider: GifProvider::Giphy,
            id: id.to_owned(),
            title: format!("GIF {id}"),
            preview: image("preview"),
            full: image("full"),
        }
    }

    /// A keyring whose GIF key entries cannot be read. The other entries are kept in `MemorySecrets`.
    #[derive(Default)]
    struct UnreadableGifKeys(MemorySecrets);

    impl SecretStore for UnreadableGifKeys {
        fn get(&self, key: &str) -> Result<Option<String>, PortError> {
            if key.contains("/gif-key-") {
                return Err(PortError::Failed("keyring locked".to_owned()));
            }
            self.0.get(key)
        }

        fn set(&self, key: &str, value: &str) -> Result<(), PortError> {
            self.0.set(key, value)
        }

        fn delete(&self, key: &str) -> Result<(), PortError> {
            self.0.delete(key)
        }
    }

    #[tokio::test]
    async fn settings_are_default_for_new_account() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = new_ctx(dir.path());
        ctx.set_client(Some(server.client_builder().build().await));
        let get = RequestId::next();

        let answer = send(
            &ExtrasHandler::default(),
            &ctx,
            &mut rx,
            ExtrasCmd::GetGifSettings { request: get },
            get,
        )
        .await;

        assert_eq!(
            answer,
            Some(Event::Extras(ExtrasEvt::GifSettings {
                request: Some(get),
                provider: GifProvider::Giphy,
                has_key: Vec::new(),
                favourites: Vec::new(),
            }))
        );
    }

    #[tokio::test]
    async fn settings_need_an_account() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = new_ctx(dir.path());
        let get = RequestId::next();

        let answer = send(
            &ExtrasHandler::default(),
            &ctx,
            &mut rx,
            ExtrasCmd::GetGifSettings { request: get },
            get,
        )
        .await;

        assert_eq!(
            answer,
            Some(Event::Error {
                area: Area::Extras,
                request: Some(get),
                kind: ErrorKind::Auth,
            })
        );
    }

    #[tokio::test]
    async fn set_provider_persists() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = new_ctx(dir.path());
        ctx.set_client(Some(server.client_builder().build().await));
        let handler = ExtrasHandler::default();
        let set = RequestId::next();

        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::SetGifProvider {
                request: set,
                provider: GifProvider::Klipy,
            },
            set,
        )
        .await;
        assert!(
            matches!(
                answer,
                Some(Event::Extras(ExtrasEvt::GifSettings {
                    provider: GifProvider::Klipy,
                    ..
                }))
            ),
            "{answer:?}"
        );

        let get = RequestId::next();
        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::GetGifSettings { request: get },
            get,
        )
        .await;
        assert!(
            matches!(
                answer,
                Some(Event::Extras(ExtrasEvt::GifSettings {
                    provider: GifProvider::Klipy,
                    ..
                }))
            ),
            "{answer:?}"
        );
    }

    #[tokio::test]
    async fn set_key_stores_trimmed_key_and_deletes_it() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let user_id = client.user_id().unwrap().to_string();
        let dir = tempfile::tempdir().unwrap();
        let secrets = Arc::new(MemorySecrets::default());
        let config = CoreConfig {
            secrets: secrets.clone() as Arc<dyn SecretStore>,
            ..test_util::test_config(dir.path())
        };
        let (ctx, mut rx) = ctx_with(config);
        ctx.set_client(Some(client));
        let handler = ExtrasHandler::default();

        let set = RequestId::next();
        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::SetGifKey {
                request: set,
                provider: GifProvider::Giphy,
                key: Some(Secret("  secret-key \n".to_owned())),
            },
            set,
        )
        .await;
        assert_eq!(
            answer,
            Some(Event::Extras(ExtrasEvt::GifSettings {
                request: Some(set),
                provider: GifProvider::Giphy,
                has_key: vec![GifProvider::Giphy],
                favourites: Vec::new(),
            }))
        );
        let name = format!("{user_id}/gif-key-giphy");
        assert_eq!(
            secrets.get(&name).unwrap().as_deref(),
            Some("secret-key"),
            "the key is stored trimmed in the keyring"
        );

        let delete = RequestId::next();
        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::SetGifKey {
                request: delete,
                provider: GifProvider::Giphy,
                key: Some(Secret("   ".to_owned())),
            },
            delete,
        )
        .await;
        assert_eq!(
            answer,
            Some(Event::Extras(ExtrasEvt::GifSettings {
                request: Some(delete),
                provider: GifProvider::Giphy,
                has_key: Vec::new(),
                favourites: Vec::new(),
            }))
        );
        assert_eq!(secrets.get(&name).unwrap(), None);
    }

    #[tokio::test]
    async fn favourites_newest_first_and_removable() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = new_ctx(dir.path());
        ctx.set_client(Some(server.client_builder().build().await));
        let handler = ExtrasHandler::default();
        for id in ["a", "b"] {
            let add = RequestId::next();
            send(
                &handler,
                &ctx,
                &mut rx,
                ExtrasCmd::AddGifFavourite {
                    request: add,
                    gif: sample(id),
                },
                add,
            )
            .await;
        }
        let remove = RequestId::next();

        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::RemoveGifFavourite {
                request: remove,
                provider: GifProvider::Giphy,
                id: "a".to_owned(),
            },
            remove,
        )
        .await;

        assert_eq!(
            answer,
            Some(Event::Extras(ExtrasEvt::GifSettings {
                request: Some(remove),
                provider: GifProvider::Giphy,
                has_key: Vec::new(),
                favourites: vec![sample("b")],
            }))
        );
    }

    #[tokio::test]
    async fn invalid_favourite_is_refused() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = new_ctx(dir.path());
        ctx.set_client(Some(server.client_builder().build().await));
        let handler = ExtrasHandler::default();
        let mut foreign = sample("x");
        foreign.full.url = "https://evil.example/x/full.gif".to_owned();
        let add = RequestId::next();

        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::AddGifFavourite {
                request: add,
                gif: foreign,
            },
            add,
        )
        .await;

        assert_eq!(
            answer,
            Some(Event::Error {
                area: Area::Extras,
                request: Some(add),
                kind: ErrorKind::Other(ExtrasError::InvalidGif.to_string()),
            })
        );
    }

    #[tokio::test]
    async fn blank_search_is_refused() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = new_ctx(dir.path());
        ctx.set_client(Some(server.client_builder().build().await));
        let search = RequestId::next();

        let answer = send(
            &ExtrasHandler::default(),
            &ctx,
            &mut rx,
            ExtrasCmd::SearchGifs {
                request: search,
                provider: GifProvider::Giphy,
                query: "   ".to_owned(),
            },
            search,
        )
        .await;

        assert!(
            matches!(
                answer,
                Some(Event::Error {
                    kind: ErrorKind::Other(_),
                    ..
                })
            ),
            "{answer:?}"
        );
    }

    #[tokio::test]
    async fn search_refuses_when_picker_is_off() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = new_ctx(dir.path());
        ctx.set_client(Some(server.client_builder().build().await));
        let search = RequestId::next();

        // No mock is mounted: a request would fail with a network error, not with FeatureOff.
        let answer = send(
            &ExtrasHandler::default(),
            &ctx,
            &mut rx,
            ExtrasCmd::SearchGifs {
                request: search,
                provider: GifProvider::Giphy,
                query: "cat".to_owned(),
            },
            search,
        )
        .await;

        assert_eq!(
            answer,
            Some(Event::Error {
                area: Area::Extras,
                request: Some(search),
                kind: ErrorKind::Other(ExtrasError::FeatureOff.to_string()),
            })
        );
    }

    #[tokio::test]
    async fn search_without_key_needs_key() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = new_ctx(dir.path());
        ctx.set_client(Some(server.client_builder().build().await));
        let handler = ExtrasHandler::default();
        enable_picker(&handler, &ctx, &mut rx).await;
        let search = RequestId::next();

        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::SearchGifs {
                request: search,
                provider: GifProvider::Klipy,
                query: "cat".to_owned(),
            },
            search,
        )
        .await;

        assert_eq!(
            answer,
            Some(Event::Error {
                area: Area::Extras,
                request: Some(search),
                kind: ErrorKind::Auth,
            })
        );
    }

    #[tokio::test]
    async fn search_without_account_needs_login() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = new_ctx(dir.path());
        let search = RequestId::next();

        let answer = send(
            &ExtrasHandler::default(),
            &ctx,
            &mut rx,
            ExtrasCmd::SearchGifs {
                request: search,
                provider: GifProvider::Giphy,
                query: "cat".to_owned(),
            },
            search,
        )
        .await;

        assert_eq!(
            answer,
            Some(Event::Error {
                area: Area::Extras,
                request: Some(search),
                kind: ErrorKind::Auth,
            })
        );
    }

    #[tokio::test]
    async fn preview_refuses_plain_http() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = new_ctx(dir.path());
        let fetch = RequestId::next();

        let answer = send(
            &ExtrasHandler::default(),
            &ctx,
            &mut rx,
            ExtrasCmd::FetchGifPreview {
                request: fetch,
                url: "http://media.giphy.com/a.gif".to_owned(),
            },
            fetch,
        )
        .await;

        assert!(
            matches!(
                answer,
                Some(Event::Error {
                    kind: ErrorKind::Other(_),
                    ..
                })
            ),
            "{answer:?}"
        );
    }

    #[tokio::test]
    async fn preview_refuses_when_picker_is_off() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = new_ctx(dir.path());
        ctx.set_client(Some(server.client_builder().build().await));
        let fetch = RequestId::next();

        let answer = send(
            &ExtrasHandler::default(),
            &ctx,
            &mut rx,
            ExtrasCmd::FetchGifPreview {
                request: fetch,
                url: "https://media.giphy.com/a/preview.gif".to_owned(),
            },
            fetch,
        )
        .await;

        assert_eq!(
            answer,
            Some(Event::Error {
                area: Area::Extras,
                request: Some(fetch),
                kind: ErrorKind::Other(ExtrasError::FeatureOff.to_string()),
            })
        );
    }

    #[tokio::test]
    async fn preview_without_account_needs_login() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = new_ctx(dir.path());
        let fetch = RequestId::next();

        let answer = send(
            &ExtrasHandler::default(),
            &ctx,
            &mut rx,
            ExtrasCmd::FetchGifPreview {
                request: fetch,
                url: "https://media.giphy.com/a/preview.gif".to_owned(),
            },
            fetch,
        )
        .await;

        assert_eq!(
            answer,
            Some(Event::Error {
                area: Area::Extras,
                request: Some(fetch),
                kind: ErrorKind::Auth,
            })
        );
    }

    #[tokio::test]
    async fn login_pushes_gif_settings_and_logout_resets_them() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let user_id = client.user_id().unwrap().to_string();
        let dir = tempfile::tempdir().unwrap();
        let secrets = Arc::new(MemorySecrets::default());
        let config = CoreConfig {
            secrets: secrets.clone() as Arc<dyn SecretStore>,
            ..test_util::test_config(dir.path())
        };
        // An earlier session stores the settings.
        let (ctx, _rx) = ctx_with(config.clone());
        ctx.set_client(Some(client.clone()));
        let handler = ExtrasHandler::default();
        let store = features::account_store(&handler.state, &ctx).await.unwrap();
        store.set_gif_provider(GifProvider::Klipy).unwrap();
        store.add_gif_favourite(&sample("kept")).unwrap();
        drop(store);
        secrets
            .set(&format!("{user_id}/gif-key-giphy"), "key")
            .unwrap();

        // A new session of the same account: the watcher pushes the settings at login.
        let (ctx, mut rx) = ctx_with(config);
        let handler = ExtrasHandler::default();
        handler.start(&ctx);
        ctx.set_client(Some(client));
        let login = Event::Extras(ExtrasEvt::GifSettings {
            request: None,
            provider: GifProvider::Klipy,
            has_key: vec![GifProvider::Giphy],
            favourites: vec![sample("kept")],
        });
        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::GifSettings {
                    request: None,
                    provider: GifProvider::Klipy,
                    ..
                })
            )
        })
        .await;
        assert_eq!(got, Some(login));

        // At logout the default settings are pushed.
        ctx.set_client(None);
        let logout = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::GifSettings {
                    request: None,
                    provider: GifProvider::Giphy,
                    has_key,
                    favourites,
                }) if has_key.is_empty() && favourites.is_empty()
            )
        })
        .await;
        assert_eq!(
            logout,
            Some(Event::Extras(ExtrasEvt::GifSettings {
                request: None,
                provider: GifProvider::Giphy,
                has_key: Vec::new(),
                favourites: Vec::new(),
            }))
        );
    }

    #[tokio::test]
    async fn login_pushes_other_settings_when_keyring_is_unreadable() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let dir = tempfile::tempdir().unwrap();
        let secrets = Arc::new(UnreadableGifKeys::default());
        let config = CoreConfig {
            secrets: secrets.clone() as Arc<dyn SecretStore>,
            ..test_util::test_config(dir.path())
        };
        // An earlier session stores the provider.
        let (ctx, _rx) = ctx_with(config.clone());
        ctx.set_client(Some(client.clone()));
        let handler = ExtrasHandler::default();
        let store = features::account_store(&handler.state, &ctx).await.unwrap();
        store.set_gif_provider(GifProvider::Klipy).unwrap();
        drop(store);

        // The new session cannot read the GIF keys: the login still pushes the rest.
        let (ctx, mut rx) = ctx_with(config);
        let handler = ExtrasHandler::default();
        handler.start(&ctx);
        ctx.set_client(Some(client));
        let features = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::Features { request: None, .. })
            )
        })
        .await;
        assert!(features.is_some(), "no login push of the features");
        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::GifSettings { request: None, .. })
            )
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Extras(ExtrasEvt::GifSettings {
                request: None,
                provider: GifProvider::Klipy,
                has_key: Vec::new(),
                favourites: Vec::new(),
            }))
        );
    }

    #[test]
    fn query_is_trimmed_and_blank_is_empty_query() {
        assert_eq!(query_of("  cat ").unwrap(), "cat");
        assert!(matches!(query_of("   "), Err(ExtrasError::EmptyQuery)));
    }

    #[test]
    fn preview_url_refuses_plain_http() {
        assert!(matches!(
            preview_url("http://media.giphy.com/a.gif"),
            Err(ExtrasError::InsecureUrl(_))
        ));
        assert!(matches!(
            preview_url("https://evil.example/a.gif"),
            Err(ExtrasError::InvalidGif)
        ));
        assert!(preview_url("https://media.giphy.com/a.gif").is_ok());
    }

    #[test]
    fn allowed_host_accepts_the_providers_only() {
        let allowed = |raw: &str| Url::parse(raw).is_ok_and(|url| allowed_host(&url));

        assert!(allowed("https://giphy.com/a.gif"));
        assert!(allowed("https://media.giphy.com/a.gif"));
        assert!(allowed("https://api.klipy.com/v2/search"));
        assert!(!allowed("http://media.giphy.com/a.gif"));
        assert!(!allowed("https://evilgiphy.com/a.gif"));
        assert!(!allowed("https://giphy.com.evil.example/a.gif"));
        assert!(!allowed("https://media.example/a.gif"));
    }

    #[test]
    fn favourite_must_be_a_usable_gif() {
        assert!(valid_gif(&sample("ok")).is_ok());

        let mut no_id = sample("x");
        no_id.id = " ".to_owned();
        assert!(matches!(valid_gif(&no_id), Err(ExtrasError::InvalidGif)));

        let mut video = sample("x");
        video.preview.mime = "video/mp4".to_owned();
        assert!(matches!(valid_gif(&video), Err(ExtrasError::InvalidGif)));

        let mut plain_http = sample("x");
        plain_http.full.url = "http://media.giphy.com/x/full.gif".to_owned();
        assert!(matches!(
            valid_gif(&plain_http),
            Err(ExtrasError::InvalidGif)
        ));
    }

    #[tokio::test]
    async fn read_capped_refuses_a_body_over_the_cap() {
        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::any())
            .respond_with(wiremock::ResponseTemplate::new(200).set_body_bytes(vec![7u8; 100]))
            .mount(&server)
            .await;
        let client = reqwest::Client::new();

        let fits = client.get(server.uri()).send().await.unwrap();
        assert_eq!(read_capped(fits, 100).await.unwrap().len(), 100);

        let too_big = client.get(server.uri()).send().await.unwrap();
        assert!(matches!(
            read_capped(too_big, 99).await,
            Err(ExtrasError::TooLarge)
        ));
    }

    #[tokio::test]
    async fn read_capped_refuses_a_gif_over_the_gif_cap() {
        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::any())
            .respond_with(wiremock::ResponseTemplate::new(200).set_body_bytes(vec![
                7u8;
                MAX_GIF_BYTES
                    + 1
            ]))
            .mount(&server)
            .await;
        let response = reqwest::Client::new()
            .get(server.uri())
            .send()
            .await
            .unwrap();
        assert!(matches!(
            read_capped(response, MAX_GIF_BYTES).await,
            Err(ExtrasError::TooLarge)
        ));
    }

    #[tokio::test]
    async fn build_client_sends_requests_through_a_valid_proxy() {
        // The host does not resolve, so the GIF can only come through the proxy, a mock server
        // that receives the absolute URL.
        let proxy = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::path("/preview.gif"))
            .respond_with(wiremock::ResponseTemplate::new(200).set_body_bytes(b"GIF89a".to_vec()))
            .expect(1)
            .mount(&proxy)
            .await;
        let client = build_client(
            reqwest::redirect::Policy::none(),
            REQUEST_TIMEOUT,
            None,
            Some(&proxy.uri()),
        )
        .unwrap();

        let body = client
            .get("http://previews.invalid/preview.gif")
            .send()
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap();

        assert_eq!(body.as_ref(), b"GIF89a");
    }

    #[tokio::test]
    async fn build_client_connects_directly_without_a_usable_proxy() {
        // No proxy, a blank one, and values refused by the check: all keep reqwest's defaults,
        // so the mock server answers directly.
        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::any())
            .respond_with(wiremock::ResponseTemplate::new(200))
            .mount(&server)
            .await;

        for proxy in [
            None,
            Some("   "),
            Some("ftp://127.0.0.1:1"),
            Some("not a url"),
        ] {
            let client = build_client(
                reqwest::redirect::Policy::none(),
                REQUEST_TIMEOUT,
                None,
                proxy,
            )
            .unwrap();

            let status = client.get(server.uri()).send().await.unwrap().status();
            assert_eq!(status, 200, "{proxy:?}");
        }
    }

    #[test]
    fn check_proxy_errors_do_not_show_the_url() {
        // The scheme is shown, the credentials of the URL never are.
        let err = check_proxy("ftp://user:secret@127.0.0.1:1").unwrap_err();

        assert_eq!(err, ProxyError::Scheme("ftp".to_owned()));
        assert!(!err.to_string().contains("secret"));
    }

    #[test]
    fn check_proxy_accepts_socks5_and_socks5h() {
        for url in [
            "socks5://127.0.0.1:1080",
            "socks5h://user:pw@proxy.test:1080",
        ] {
            assert!(check_proxy(url).is_ok(), "{url}");
        }
    }

    #[test]
    fn file_name_keeps_the_id_and_the_extension() {
        assert_eq!(file_name("abc-1_2", "image/gif").unwrap(), "abc-1_2.gif");
        assert_eq!(file_name("abc", "image/webp").unwrap(), "abc.webp");
        assert_eq!(file_name("../x y/", "image/gif").unwrap(), "xy.gif");
        assert_eq!(file_name("", "image/gif").unwrap(), "gif.gif");
        assert_eq!(file_name("!!", "image/gif").unwrap(), "gif.gif");
        let long = "a".repeat(300);
        let name = file_name(&long, "image/gif").unwrap();
        assert_eq!(name.len(), MAX_NAME_CHARS + ".gif".len());
    }

    #[test]
    fn file_name_prefixes_windows_reserved_stems() {
        for id in ["CON", "prn", "Aux", "nul", "COM1", "com9", "LPT1", "lpt9"] {
            assert_eq!(
                file_name(id, "image/gif").unwrap(),
                format!("_{id}.gif"),
                "{id}"
            );
        }
        // Not reserved: COM0 and LPT0 are not device names, nor are longer names.
        for id in ["COM0", "CONSOLE", "COM10", "abc"] {
            assert_eq!(
                file_name(id, "image/gif").unwrap(),
                format!("{id}.gif"),
                "{id}"
            );
        }
    }

    #[test]
    fn file_name_refuses_other_mime_types() {
        for mime in ["image/png", "video/mp4", "image/gif; charset=x", ""] {
            assert!(
                matches!(file_name("abc", mime), Err(ExtrasError::InvalidGif)),
                "{mime}"
            );
        }
    }

    #[tokio::test]
    async fn download_refuses_a_mime_type_that_cannot_be_named() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = new_ctx(dir.path());
        let download = RequestId::next();
        let mut gif = sample("abc");
        gif.full.mime = "image/png".to_owned();

        let answer = send(
            &ExtrasHandler::default(),
            &ctx,
            &mut rx,
            ExtrasCmd::DownloadGif {
                request: download,
                gif,
            },
            download,
        )
        .await;

        assert_eq!(
            answer,
            Some(Event::Error {
                area: Area::Extras,
                request: Some(download),
                kind: ErrorKind::Other(ExtrasError::InvalidGif.to_string()),
            })
        );
    }

    #[tokio::test]
    async fn download_refuses_a_full_url_that_is_not_https_or_not_a_provider() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = new_ctx(dir.path());
        ctx.set_client(Some(server.client_builder().build().await));
        let handler = ExtrasHandler::default();
        enable_picker(&handler, &ctx, &mut rx).await;

        // Refused before any request: the URL is checked with the GIF, not fetched.
        for url in [
            "http://media.giphy.com/x.gif",
            "https://evil.example.com/x.gif",
        ] {
            let download = RequestId::next();
            let mut gif = sample("abc");
            gif.full.url = url.to_owned();

            let answer = send(
                &handler,
                &ctx,
                &mut rx,
                ExtrasCmd::DownloadGif {
                    request: download,
                    gif,
                },
                download,
            )
            .await;

            assert_eq!(
                answer,
                Some(Event::Error {
                    area: Area::Extras,
                    request: Some(download),
                    kind: ErrorKind::Other(ExtrasError::InvalidGif.to_string()),
                }),
                "{url}"
            );
        }
    }

    #[tokio::test]
    async fn download_refuses_when_picker_is_off() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = new_ctx(dir.path());
        ctx.set_client(Some(server.client_builder().build().await));
        let download = RequestId::next();

        let answer = send(
            &ExtrasHandler::default(),
            &ctx,
            &mut rx,
            ExtrasCmd::DownloadGif {
                request: download,
                gif: sample("abc"),
            },
            download,
        )
        .await;

        assert_eq!(
            answer,
            Some(Event::Error {
                area: Area::Extras,
                request: Some(download),
                kind: ErrorKind::Other(ExtrasError::FeatureOff.to_string()),
            })
        );
    }

    #[tokio::test]
    async fn download_without_account_needs_login() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = new_ctx(dir.path());
        let download = RequestId::next();

        let answer = send(
            &ExtrasHandler::default(),
            &ctx,
            &mut rx,
            ExtrasCmd::DownloadGif {
                request: download,
                gif: sample("abc"),
            },
            download,
        )
        .await;

        assert_eq!(
            answer,
            Some(Event::Error {
                area: Area::Extras,
                request: Some(download),
                kind: ErrorKind::Auth,
            })
        );
    }

    #[test]
    fn giphy_answer_keeps_usable_items() {
        let body = json!({
            "data": [
                {
                    "id": "abc",
                    "title": "Cat",
                    "images": {
                        "fixed_width": { "url": "https://media.giphy.com/abc/200w.gif", "width": "200", "height": "150" },
                        "original": { "url": "https://media.giphy.com/abc/giphy.gif", "width": "480", "height": "360" }
                    }
                },
                {
                    "id": "video",
                    "images": {
                        "fixed_width": { "url": "https://media.giphy.com/video/200w.mp4", "width": "200", "height": "150" },
                        "original": { "url": "https://media.giphy.com/video/giphy.mp4", "width": "480", "height": "360" }
                    }
                },
                {
                    "id": "foreign",
                    "images": {
                        "fixed_width": { "url": "https://evil.example/foreign/200w.gif", "width": "200", "height": "150" },
                        "original": { "url": "https://evil.example/foreign/giphy.gif", "width": "480", "height": "360" }
                    }
                }
            ]
        });

        let gifs = parse_giphy(&body).unwrap();

        assert_eq!(
            gifs,
            vec![Gif {
                provider: GifProvider::Giphy,
                id: "abc".to_owned(),
                title: "Cat".to_owned(),
                preview: GifImage {
                    url: "https://media.giphy.com/abc/200w.gif".to_owned(),
                    width: 200,
                    height: 150,
                    mime: "image/gif".to_owned(),
                },
                full: GifImage {
                    url: "https://media.giphy.com/abc/giphy.gif".to_owned(),
                    width: 480,
                    height: 360,
                    mime: "image/gif".to_owned(),
                },
            }]
        );
    }

    #[test]
    fn klipy_answer_keeps_usable_items() {
        let body = json!({
            "results": [
                {
                    "id": 42,
                    "content_description": "dog",
                    "media_formats": {
                        "tinygif": { "url": "https://cdn.klipy.com/42/tiny.webp", "dims": [160, 90] },
                        "gif": { "url": "https://cdn.klipy.com/42/full.gif", "dims": [480, 270] }
                    }
                },
                {
                    "id": "no-gif",
                    "media_formats": {
                        "tinygif": { "url": "https://cdn.klipy.com/x/tiny.mp4", "dims": [160, 90] }
                    }
                }
            ]
        });

        let gifs = parse_klipy(&body).unwrap();

        assert_eq!(
            gifs,
            vec![Gif {
                provider: GifProvider::Klipy,
                id: "42".to_owned(),
                title: "dog".to_owned(),
                preview: GifImage {
                    url: "https://cdn.klipy.com/42/tiny.webp".to_owned(),
                    width: 160,
                    height: 90,
                    mime: "image/webp".to_owned(),
                },
                full: GifImage {
                    url: "https://cdn.klipy.com/42/full.gif".to_owned(),
                    width: 480,
                    height: 270,
                    mime: "image/gif".to_owned(),
                },
            }]
        );
    }

    #[test]
    fn answer_without_list_is_a_provider_error() {
        let body = json!({ "message": "unexpected" });

        assert!(matches!(parse_giphy(&body), Err(ExtrasError::Provider(_))));
    }

    #[test]
    fn search_url_carries_key_and_query_as_parameters() {
        let url = search_url(GifProvider::Giphy, "a b&c", "cat & dog").unwrap();

        assert_eq!(url.host_str(), Some("api.giphy.com"));
        let pairs: Vec<(String, String)> = url.query_pairs().into_owned().collect();
        assert!(pairs.contains(&("api_key".to_owned(), "a b&c".to_owned())));
        assert!(pairs.contains(&("q".to_owned(), "cat & dog".to_owned())));
        assert!(pairs.contains(&("limit".to_owned(), "24".to_owned())));

        let url = search_url(GifProvider::Klipy, "k", "cat").unwrap();
        assert_eq!(url.host_str(), Some("api.klipy.com"));
        assert!(
            url.query_pairs()
                .any(|(name, value)| name == "key" && value == "k")
        );
    }

    #[test]
    fn image_refuses_other_hosts_plain_http_and_videos() {
        assert!(image("http://media.giphy.com/a.gif", 1, 1).is_none());
        assert!(image("https://media.giphy.com/a.mp4", 1, 1).is_none());
        assert!(image("https://evil.example/a.gif", 1, 1).is_none());
        assert!(image("https://giphy.com.evil.example/a.gif", 1, 1).is_none());
        assert!(image("https://media.giphy.com/a.gif?x=1.mp4", 1, 1).is_some());
        assert_eq!(
            image("https://i.giphy.com/a.webp", 2, 3).map(|image| image.mime),
            Some("image/webp".to_owned())
        );
    }
}
