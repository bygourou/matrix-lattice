//! The GIF picker (W10): the GIF and meme providers' search and the image previews over
//! `https://`, the API keys in the keyring, and the provider and favourites in the extras store.
//! The handler in `mod.rs` only dispatches here. Keys never leave the core: the settings only
//! list the providers that have one. Searches and previews need the GIF picker feature on for the
//! account, and only reach the hosts of the providers (`giphy.com`, `klipy.com`, `urgif.com`,
//! `imgflip.com`, `wikimedia.org`). Giphy and Klipy need a stored key; urGIF, Imgflip and
//! Wikimedia Commons answer without one.

use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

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
/// The domains of the GIF and meme providers: their hosts and the subdomains of them are
/// allowed.
const ALLOWED_DOMAINS: [&str; 5] = [
    "giphy.com",
    "klipy.com",
    "urgif.com",
    "imgflip.com",
    "wikimedia.org",
];
/// The Giphy search endpoint.
const GIPHY_SEARCH: &str = "https://api.giphy.com/v1/gifs/search";
/// The Klipy search endpoint.
const KLIPY_SEARCH: &str = "https://api.klipy.com/v2/search";
/// The urGIF search endpoint.
const URGIF_SEARCH: &str = "https://api.urgif.com/v1/search";
/// The Imgflip list of meme templates.
const IMGFLIP_MEMES: &str = "https://api.imgflip.com/get_memes";
/// The Wikimedia Commons API endpoint.
const WIKIMEDIA_API: &str = "https://commons.wikimedia.org/w/api.php";
/// The width of the Wikimedia Commons preview thumbnail, in pixels.
const WIKIMEDIA_THUMB_WIDTH: u32 = 320;
/// How long the Imgflip meme list is kept before it is fetched again (a few hours).
const IMGFLIP_CACHE_TTL: Duration = Duration::from_secs(4 * 60 * 60);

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
        // A keyless provider never stores or uses a key: its commands leave the keyring and the
        // settings as they are.
        if provider.needs_key() {
            let name = key_name(user_id, provider);
            match &key {
                Some(key) => secrets.set(&name, key).map_err(keyring_error)?,
                None => secrets.delete(&name).map_err(keyring_error)?,
            }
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
    let result = match query_for(provider, &query) {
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

/// The file name of a GIF or static image: its ID without the characters that a file name should
/// not carry (at most [`MAX_NAME_CHARS`] of them), then the extension of `mime`. A stem that
/// Windows reserves (`CON`, `COM1`...) gets a `_` in front. `InvalidGif` for a MIME type that is
/// not `image/gif`, `image/webp`, `image/jpeg` or `image/png`.
fn file_name(id: &str, mime: &str) -> Result<String, ExtrasError> {
    let extension = match mime {
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/jpeg" => "jpg",
        "image/png" => "png",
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
        if provider.needs_key() && stored_key(secrets, user_id, provider)?.is_some() {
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

/// The trimmed search query of `provider`: Imgflip accepts a blank query, which lists its popular
/// templates; the other providers need a non-blank query.
fn query_for(provider: GifProvider, raw: &str) -> Result<String, ExtrasError> {
    if provider == GifProvider::Imgflip {
        Ok(raw.trim().to_owned())
    } else {
        query_of(raw)
    }
}

/// Searches with the key of the logged-in account when the provider needs one. Fails with
/// `NoAccount` without an account, `FeatureOff` when the picker is off and `GifKeyMissing`
/// without a key for a provider that needs one.
async fn search_gifs(
    state: &Arc<StoreState>,
    provider: GifProvider,
    query: &str,
    ctx: &CoreCtx,
) -> Result<Vec<Gif>, ExtrasError> {
    let owner = picker_owner(state, ctx).await?;
    let key = if provider.needs_key() {
        let secrets = Arc::clone(ctx.secrets());
        let user_id = owner.clone();
        features::blocking(move || stored_key(secrets.as_ref(), &user_id, provider))
            .await?
            .ok_or(ExtrasError::GifKeyMissing)?
    } else {
        String::new()
    };
    let gifs = match provider {
        GifProvider::Imgflip => imgflip_search(query, ctx).await?,
        _ => {
            let body = get_json(search_url(provider, &key, query)?, ctx).await?;
            match provider {
                GifProvider::Giphy => parse_giphy(&body)?,
                GifProvider::Klipy => parse_klipy(&body)?,
                GifProvider::UrGif => parse_urgif(&body)?,
                GifProvider::Wikimedia => parse_wikimedia(&body)?,
                GifProvider::Imgflip => Vec::new(),
            }
        }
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

/// The search URL of `provider`, with the key (when the provider needs one) and the query
/// encoded as query parameters.
fn search_url(provider: GifProvider, key: &str, query: &str) -> Result<Url, ExtrasError> {
    let limit = SEARCH_LIMIT.to_string();
    let gsrsearch = format!("{query} filemime:image.gif");
    let thumb_width = WIKIMEDIA_THUMB_WIDTH.to_string();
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
        GifProvider::UrGif => {
            Url::parse_with_params(URGIF_SEARCH, [("q", query), ("limit", limit.as_str())])
        }
        GifProvider::Imgflip => Url::parse(IMGFLIP_MEMES),
        GifProvider::Wikimedia => Url::parse_with_params(
            WIKIMEDIA_API,
            [
                ("action", "query"),
                ("format", "json"),
                ("generator", "search"),
                ("gsrnamespace", "6"),
                ("gsrsearch", gsrsearch.as_str()),
                ("gsrlimit", limit.as_str()),
                ("prop", "imageinfo"),
                ("iiprop", "url|size|mime"),
                ("iiurlwidth", thumb_width.as_str()),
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
            bytes(media.get("size")),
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
            bytes(media.get("size")),
        )
    })
}

/// A cached Imgflip meme list and when it was fetched.
struct ImgflipCache {
    fetched_at: Instant,
    memes: Vec<Gif>,
}

/// The Imgflip meme list, kept for this session until [`IMGFLIP_CACHE_TTL`] runs out.
static IMGFLIP_CACHE: OnceLock<Mutex<Option<ImgflipCache>>> = OnceLock::new();

/// The Imgflip cache, created empty on first use.
fn imgflip_cache() -> &'static Mutex<Option<ImgflipCache>> {
    IMGFLIP_CACHE.get_or_init(|| Mutex::new(None))
}

/// The cached Imgflip memes while they are still fresh at `now`.
fn cached_imgflip(now: Instant) -> Option<Vec<Gif>> {
    let cache = imgflip_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let cache = cache.as_ref()?;
    (now.saturating_duration_since(cache.fetched_at) < IMGFLIP_CACHE_TTL)
        .then(|| cache.memes.clone())
}

/// Keeps `memes` as the Imgflip list fetched at `now`.
fn store_imgflip(now: Instant, memes: Vec<Gif>) {
    let mut cache = imgflip_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *cache = Some(ImgflipCache {
        fetched_at: now,
        memes,
    });
}

/// Searches Imgflip: its meme list is fetched once and cached for the session, then filtered by
/// name locally. Refreshes the list once the cache is older than [`IMGFLIP_CACHE_TTL`].
async fn imgflip_search(query: &str, ctx: &CoreCtx) -> Result<Vec<Gif>, ExtrasError> {
    let memes = match cached_imgflip(Instant::now()) {
        Some(memes) => memes,
        None => {
            let url = Url::parse(IMGFLIP_MEMES)
                .map_err(|err| ExtrasError::Provider(format!("bad search URL: {err}")))?;
            let body = get_json(url, ctx).await?;
            let memes = parse_imgflip(&body)?;
            store_imgflip(Instant::now(), memes.clone());
            memes
        }
    };
    Ok(filter_imgflip(memes, query))
}

/// The Imgflip memes whose name contains `query`, ignoring case and diacritics.
fn filter_imgflip(memes: Vec<Gif>, query: &str) -> Vec<Gif> {
    let needle = fold_text(query.trim());
    if needle.is_empty() {
        return memes;
    }
    memes
        .into_iter()
        .filter(|meme| fold_text(&meme.title).contains(&needle))
        .collect()
}

/// `text` folded for a case- and diacritics-insensitive comparison: lowercased, with the common
/// Latin accents turned into their base letters (and combining marks dropped).
fn fold_text(text: &str) -> String {
    let mut folded = String::with_capacity(text.len());
    for ch in text.chars().flat_map(char::to_lowercase) {
        match ch {
            '\u{0300}'..='\u{036f}' => {}
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => folded.push('a'),
            'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => folded.push('c'),
            'ď' | 'đ' => folded.push('d'),
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => folded.push('e'),
            'ğ' => folded.push('g'),
            'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => folded.push('i'),
            'ľ' | 'ĺ' | 'ļ' | 'ł' => folded.push('l'),
            'ñ' | 'ń' | 'ņ' | 'ň' => folded.push('n'),
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => folded.push('o'),
            'ŕ' | 'ŗ' | 'ř' => folded.push('r'),
            'ś' | 'ŝ' | 'ş' | 'š' => folded.push('s'),
            'ß' => folded.push_str("ss"),
            'ť' | 'ţ' => folded.push('t'),
            'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => folded.push('u'),
            'ý' | 'ÿ' | 'ŷ' => folded.push('y'),
            'ź' | 'ż' | 'ž' => folded.push('z'),
            'æ' => folded.push_str("ae"),
            'œ' => folded.push_str("oe"),
            'þ' => folded.push_str("th"),
            other => folded.push(other),
        }
    }
    folded
}

/// Parses an Imgflip meme list answer: the `data.memes` items with an ID and usable image.
fn parse_imgflip(body: &Value) -> Result<Vec<Gif>, ExtrasError> {
    if body.get("success").and_then(Value::as_bool) == Some(false) {
        let message = body
            .get("error_message")
            .and_then(Value::as_str)
            .unwrap_or("request refused");
        return Err(ExtrasError::Provider(message.to_owned()));
    }
    let memes = body
        .get("data")
        .and_then(|data| data.get("memes"))
        .and_then(Value::as_array)
        .ok_or_else(|| ExtrasError::Provider("no `data.memes` list in the answer".to_owned()))?;
    Ok(memes.iter().filter_map(imgflip_meme).collect())
}

/// One Imgflip meme, `None` when it has no ID or no usable image.
fn imgflip_meme(item: &Value) -> Option<Gif> {
    let id = item.get("id").and_then(value_id)?;
    let url = item.get("url")?.as_str()?;
    let image = image(
        url,
        number(item.get("width")),
        number(item.get("height")),
        None,
    )?;
    Some(Gif {
        provider: GifProvider::Imgflip,
        id,
        title: text(item, "name"),
        preview: image.clone(),
        full: image,
    })
}

/// Parses a urGIF search answer: the `data` items that have an ID and usable image, without the
/// NSFW ones. The inline `data:` preview is not fetched: the full GIF (also an `https://` image
/// on the provider host) is used as the preview.
fn parse_urgif(body: &Value) -> Result<Vec<Gif>, ExtrasError> {
    Ok(list(body, "data")?.iter().filter_map(urgif_gif).collect())
}

/// One urGIF item, `None` when it is NSFW, has no ID or no usable image.
fn urgif_gif(item: &Value) -> Option<Gif> {
    if item
        .get("is_nsfw")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return None;
    }
    let id = item.get("id")?.as_str()?;
    let url = item.get("url")?.as_str()?;
    let image = image(
        url,
        number(item.get("width")),
        number(item.get("height")),
        None,
    )?;
    Some(Gif {
        provider: GifProvider::UrGif,
        id: id.to_owned(),
        title: tags_text(item.get("tags")),
        preview: image.clone(),
        full: image,
    })
}

/// The tags of a urGIF item as its title, joined with commas. Empty when there are none.
fn tags_text(tags: Option<&Value>) -> String {
    tags.and_then(Value::as_array)
        .map(|tags| {
            tags.iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default()
}

/// Parses a Wikimedia Commons search answer: the pages of `query.pages` in search rank order
/// (`index`), keeping the ones with a usable image info. A CirrusSearch busy answer is reported
/// as [`ExtrasError::ProviderBusy`]; any other API error is a provider error. A search with no
/// page is an empty list.
fn parse_wikimedia(body: &Value) -> Result<Vec<Gif>, ExtrasError> {
    if let Some(error) = body.get("error") {
        let code = error.get("code").and_then(Value::as_str).unwrap_or("");
        if code == "cirrussearch-too-busy-error" {
            return Err(ExtrasError::ProviderBusy);
        }
        let info = error.get("info").and_then(Value::as_str).unwrap_or(code);
        return Err(ExtrasError::Provider(format!(
            "Wikimedia Commons error: {info}"
        )));
    }
    let Some(pages) = body
        .get("query")
        .and_then(|query| query.get("pages"))
        .and_then(Value::as_object)
    else {
        return Ok(Vec::new());
    };
    let mut entries: Vec<(u64, &str, &Value)> = pages
        .iter()
        .map(|(key, page)| {
            let index = page
                .get("index")
                .and_then(Value::as_u64)
                .unwrap_or(u64::MAX);
            (index, key.as_str(), page)
        })
        .collect();
    entries.sort_by_key(|(index, ..)| *index);
    Ok(entries
        .into_iter()
        .filter_map(|(_, key, page)| wikimedia_gif(key, page))
        .collect())
}

/// One Wikimedia Commons page as a GIF or image, `None` when it has no usable image info.
fn wikimedia_gif(key: &str, page: &Value) -> Option<Gif> {
    let info = page.get("imageinfo")?.as_array()?.first()?;
    let url = info.get("url")?.as_str()?;
    let mime = info.get("mime").and_then(Value::as_str);
    let width = number(info.get("width"));
    let height = number(info.get("height"));
    let full = image_typed(url, width, height, bytes(info.get("size")), mime)?;
    let preview = info
        .get("thumburl")
        .and_then(Value::as_str)
        .and_then(|thumb| {
            image_typed(
                thumb,
                number(info.get("thumbwidth")),
                number(info.get("thumbheight")),
                None,
                None,
            )
        })
        .unwrap_or_else(|| full.clone());
    let id = page
        .get("pageid")
        .and_then(value_id)
        .unwrap_or_else(|| key.to_owned());
    let raw_title = text(page, "title");
    let title = raw_title
        .strip_prefix("File:")
        .unwrap_or(&raw_title)
        .trim()
        .to_owned();
    Some(Gif {
        provider: GifProvider::Wikimedia,
        id,
        title,
        preview,
        full,
    })
}

/// An image at `url`, `None` when the URL is not `https://` on an allowed host or the file is a
/// video. The MIME type comes from the extension: `image/webp` for `.webp`, `image/png` for
/// `.png`, `image/jpeg` for `.jpg`/`.jpeg`, `image/gif` otherwise.
fn image(url: &str, width: u32, height: u32, size_bytes: Option<u64>) -> Option<GifImage> {
    image_typed(url, width, height, size_bytes, None)
}

/// [`image`] with an optional MIME type from the provider's metadata; when `mime` is `None` or
/// empty the type comes from the URL extension.
fn image_typed(
    url: &str,
    width: u32,
    height: u32,
    size_bytes: Option<u64>,
    mime: Option<&str>,
) -> Option<GifImage> {
    if !Url::parse(url).is_ok_and(|parsed| allowed_host(&parsed)) {
        return None;
    }
    let path = url.split(['?', '#']).next()?.to_ascii_lowercase();
    if path.ends_with(".mp4") || path.ends_with(".webm") {
        return None;
    }
    let derived = if path.ends_with(".webp") {
        "image/webp"
    } else if path.ends_with(".png") {
        "image/png"
    } else if path.ends_with(".jpg") || path.ends_with(".jpeg") {
        "image/jpeg"
    } else {
        "image/gif"
    };
    let mime = match mime.map(str::trim).filter(|mime| !mime.is_empty()) {
        Some(mime) if mime.starts_with("image/") => mime,
        Some(_) => return None,
        None => derived,
    };
    Some(GifImage {
        url: url.to_owned(),
        width,
        height,
        mime: mime.to_owned(),
        size_bytes,
    })
}

/// An ID field written as a JSON string or number, `None` when it is neither.
fn value_id(value: &Value) -> Option<String> {
    match value {
        Value::String(id) if !id.trim().is_empty() => Some(id.clone()),
        Value::Number(id) => Some(id.to_string()),
        _ => None,
    }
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

/// A file size in bytes, written as a string (Giphy) or a number (Klipy); `None` when missing,
/// not a number or zero.
fn bytes(value: Option<&Value>) -> Option<u64> {
    let parsed = match value {
        Some(Value::String(text)) => text.trim().parse::<u64>().ok(),
        Some(Value::Number(number)) => number.as_u64(),
        _ => None,
    };
    parsed.filter(|bytes| *bytes > 0)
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
    let user_agent = format!(
        "{}/{} ({})",
        brand::APP_NAME,
        env!("CARGO_PKG_VERSION"),
        brand::APP_URL
    );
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
mod tests;
