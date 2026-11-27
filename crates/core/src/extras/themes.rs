//! The Themes feature (W10): the list of the account's themes, the theme files fetched from an
//! `https://` URL, and the background images of the user's themes. The store keeps the theme text
//! as it is: the UI parses it and owns the theme model. The bundled themes are rows like the user's
//! ones, with an empty text, since their content is built into the app. The store refuses to
//! rename, edit or delete them. A background image is a file in the account's `themes` directory,
//! named after the theme ID; its bytes are not decoded. The handler in `mod.rs` only dispatches
//! here.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use matrix_sdk::ruma::TransactionId;
use url::Url;

use crate::api::extras::{
    StoredTheme, THEME_IMAGE_MAX_BYTES, THEME_MAX_BYTES, THEME_NAME_MAX_CHARS, ThemeImage,
    ThemeImageFormat, ThemeText, ThemeUrl, is_bundled_theme,
};
use crate::api::{Area, Event, ExtrasEvt, RequestId};
use crate::ctx::CoreCtx;

use super::error::ExtrasError;
use super::features::{self, StoreState};
use super::gif::{self, ClientSlot};
use super::store::{ExtrasStore, themes_dir};

/// The time one theme download may take.
const FETCH_TIMEOUT: Duration = Duration::from_secs(15);
/// The number of hex characters of a new theme ID.
const ID_CHARS: usize = 16;
/// The signature every PNG file starts with.
const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
/// The signature every JPEG file starts with.
const JPEG_SIGNATURE: &[u8] = b"\xFF\xD8\xFF";
/// The formats a background can have. Their extensions come from [`extension`].
const FORMATS: [ThemeImageFormat; 2] = [ThemeImageFormat::Png, ThemeImageFormat::Jpeg];

/// The client of a theme download. A redirect is not followed: the file comes from the host of the
/// URL the user gave, or not at all.
static FETCH_CLIENT: ClientSlot = ClientSlot::new(fetch_client);

/// The client of a theme download, with the device proxy.
fn fetch_client(proxy: Option<&str>) -> Result<reqwest::Client, String> {
    gif::build_client(
        reqwest::redirect::Policy::none(),
        FETCH_TIMEOUT,
        None,
        proxy,
    )
}

/// Handles `ExtrasCmd::GetThemes`.
pub(super) async fn get(state: &Arc<StoreState>, request: RequestId, ctx: &CoreCtx) {
    let _order = state.themes_order.lock().await;
    let result = for_account(state, ctx, listed).await;
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::AddTheme`: the name and the text are checked first, and nothing is stored
/// when one is refused.
pub(super) async fn add(
    state: &Arc<StoreState>,
    request: RequestId,
    name: String,
    json: ThemeText,
    ctx: &CoreCtx,
) {
    let _order = state.themes_order.lock().await;
    let result = match checked_theme(&name, json) {
        Ok((name, json)) => {
            for_account(state, ctx, move |store, dir| {
                add_with_new_id(store, dir, &name, &json)
            })
            .await
        }
        Err(err) => Err(err),
    };
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::SetThemeEnabled`. A bundled theme can be turned on and off.
pub(super) async fn set_enabled(
    state: &Arc<StoreState>,
    request: RequestId,
    id: String,
    enabled: bool,
    ctx: &CoreCtx,
) {
    let _order = state.themes_order.lock().await;
    let result = for_account(state, ctx, move |store, dir| {
        store.set_theme_enabled(&id, enabled)?;
        listed(store, dir)
    })
    .await;
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::MoveTheme`. A bundled theme can be moved.
pub(super) async fn move_to(
    state: &Arc<StoreState>,
    request: RequestId,
    id: String,
    position: u32,
    ctx: &CoreCtx,
) {
    let _order = state.themes_order.lock().await;
    let result = for_account(state, ctx, move |store, dir| {
        store.move_theme(&id, position)?;
        listed(store, dir)
    })
    .await;
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::RenameTheme`. The store refuses a bundled theme.
pub(super) async fn rename(
    state: &Arc<StoreState>,
    request: RequestId,
    id: String,
    name: String,
    ctx: &CoreCtx,
) {
    let _order = state.themes_order.lock().await;
    let result = match checked_name(&name) {
        Ok(name) => {
            for_account(state, ctx, move |store, dir| {
                store.rename_theme(&id, &name)?;
                listed(store, dir)
            })
            .await
        }
        Err(err) => Err(err),
    };
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::UpdateThemeJson`. The store refuses a bundled theme.
pub(super) async fn update(
    state: &Arc<StoreState>,
    request: RequestId,
    id: String,
    json: ThemeText,
    ctx: &CoreCtx,
) {
    let _order = state.themes_order.lock().await;
    let result = match checked_text(json) {
        Ok(json) => {
            for_account(state, ctx, move |store, dir| {
                store.update_theme_json(&id, &json)?;
                listed(store, dir)
            })
            .await
        }
        Err(err) => Err(err),
    };
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::DeleteTheme`. The store refuses a bundled theme. The background file of the
/// theme is removed with it.
pub(super) async fn delete(state: &Arc<StoreState>, request: RequestId, id: String, ctx: &CoreCtx) {
    let _order = state.themes_order.lock().await;
    let result = for_account(state, ctx, move |store, dir| {
        // The files go first: when they cannot be removed, the row stays and the theme is still listed.
        remove_background(dir, &id)?;
        store.delete_theme(&id)?;
        listed(store, dir)
    })
    .await;
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::SetThemeBackground`: stores the image as the background of a user theme, or
/// removes it. The bundled themes are refused before anything is read or written.
pub(super) async fn set_background(
    state: &Arc<StoreState>,
    request: RequestId,
    id: String,
    image: Option<ThemeImage>,
    ctx: &CoreCtx,
) {
    let _order = state.themes_order.lock().await;
    let result = match checked_background(&id, image) {
        Ok(image) => {
            for_account(state, ctx, move |store, dir| {
                require_theme(store, &id)?;
                match &image {
                    Some(image) => write_background(dir, &id, image)?,
                    None => remove_background(dir, &id)?,
                }
                listed(store, dir)
            })
            .await
        }
        Err(err) => Err(err),
    };
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::FetchThemeUrl`: downloads the theme file and answers with its text. Nothing
/// is stored, and no request is sent while the Themes feature is off.
pub(super) async fn fetch(
    state: &Arc<StoreState>,
    request: RequestId,
    url: ThemeUrl,
    ctx: &CoreCtx,
) {
    match fetch_theme(state, &url.0, ctx).await {
        Ok(json) => ctx.emit(Event::Extras(ExtrasEvt::ThemeText {
            request,
            json: ThemeText(json),
        })),
        Err(err) => ctx.error(Area::Extras, Some(request), err.kind()),
    }
}

/// The text of the theme file at `raw`: the URL is checked, then the account and the feature.
async fn fetch_theme(
    state: &Arc<StoreState>,
    raw: &str,
    ctx: &CoreCtx,
) -> Result<String, ExtrasError> {
    let url = checked_url(raw)?;
    let client = FETCH_CLIENT.get(ctx.config().proxy.as_deref())?;
    fetch_checked(state, url, ctx, client, THEME_MAX_BYTES).await
}

/// The text of the file at `url`, for the logged-in account with the Themes feature on. The answer
/// is dropped when the account changed during the download.
async fn fetch_checked(
    state: &Arc<StoreState>,
    url: Url,
    ctx: &CoreCtx,
    client: &reqwest::Client,
    cap: usize,
) -> Result<String, ExtrasError> {
    let owner = features::logged_in_user(ctx).ok_or(ExtrasError::NoAccount)?;
    let store = features::open_for(state, owner.clone(), ctx).await?;
    features::blocking(move || require_feature(&store)).await?;
    let text = download(client, url, cap).await?;
    still_owner(ctx, &owner)?;
    Ok(text)
}

/// Fails with `FeatureOff` when the Themes feature is off for the account of `store`.
fn require_feature(store: &ExtrasStore) -> Result<(), ExtrasError> {
    if store
        .enabled_features()?
        .contains(&crate::api::extras::FeatureId::Themes)
    {
        Ok(())
    } else {
        Err(ExtrasError::FeatureOff)
    }
}

/// The body of a GET of `url`, at most `cap` bytes, as UTF-8 text. A redirect is not followed, so
/// it is an error status. The URL stays out of the errors.
async fn download(client: &reqwest::Client, url: Url, cap: usize) -> Result<String, ExtrasError> {
    let response = client.get(url).send().await.map_err(gif::network)?;
    gif::check_status(response.status())?;
    let bytes = gif::read_capped(response, cap).await?;
    String::from_utf8(bytes).map_err(|_| ExtrasError::InvalidTheme("the file is not UTF-8 text"))
}

/// The URL as a parsed `https://` URL with a host and no credentials. The URL is never in the
/// error.
fn checked_url(raw: &str) -> Result<Url, ExtrasError> {
    let url =
        Url::parse(raw.trim()).map_err(|_| ExtrasError::InvalidThemeUrl("the URL is not valid"))?;
    if url.scheme() != "https" {
        return Err(ExtrasError::InvalidThemeUrl("the URL is not https"));
    }
    if url.host_str().is_none() {
        return Err(ExtrasError::InvalidThemeUrl("the URL has no host"));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(ExtrasError::InvalidThemeUrl("the URL has credentials"));
    }
    Ok(url)
}

/// The trimmed name, 1 to [`THEME_NAME_MAX_CHARS`] characters, with no control character (a
/// newline included).
fn checked_name(name: &str) -> Result<String, ExtrasError> {
    let name = name.trim();
    if name.is_empty() {
        Err(ExtrasError::InvalidTheme("the name is empty"))
    } else if name.chars().count() > THEME_NAME_MAX_CHARS {
        Err(ExtrasError::InvalidTheme("the name is too long"))
    } else if name.chars().any(char::is_control) {
        Err(ExtrasError::InvalidTheme(
            "the name has a control character",
        ))
    } else {
        Ok(name.to_owned())
    }
}

/// The theme text: not blank, at most [`THEME_MAX_BYTES`] bytes. Its content is not checked: the
/// UI parses it.
fn checked_text(json: ThemeText) -> Result<String, ExtrasError> {
    if json.0.trim().is_empty() {
        Err(ExtrasError::InvalidTheme("the theme is empty"))
    } else if json.0.len() > THEME_MAX_BYTES {
        Err(ExtrasError::TooLarge)
    } else {
        Ok(json.0)
    }
}

/// The checked name and text of a new theme.
fn checked_theme(name: &str, json: ThemeText) -> Result<(String, String), ExtrasError> {
    Ok((checked_name(name)?, checked_text(json)?))
}

/// Adds a theme after the others, disabled, and returns the themes. A clash of the random ID is
/// rare (about 60 random bits): the add is tried once more with a new ID.
fn add_with_new_id(
    store: &ExtrasStore,
    dir: &Path,
    name: &str,
    json: &str,
) -> Result<Vec<StoredTheme>, ExtrasError> {
    let added = match store.add_theme(&new_id(), name, json) {
        Err(ExtrasError::Db(rusqlite::Error::SqliteFailure(err, _)))
            if err.code == rusqlite::ErrorCode::ConstraintViolation =>
        {
            store.add_theme(&new_id(), name, json)
        }
        other => other,
    };
    added?;
    listed(store, dir)
}

/// A new theme ID: the first 16 hex characters of a UUIDv4 from the OS CSPRNG (the same source as
/// the store passphrase). The version nibble is fixed, so about 60 bits are random. ruma gives a
/// simple UUID (32 hex characters) today, without a guarantee of its format.
fn new_id() -> String {
    TransactionId::new().as_str()[..ID_CHARS].to_owned()
}

/// Runs `f` on a blocking thread with the store of the logged-in account and the directory of its
/// theme backgrounds. Fails with `NoAccount` when nobody is logged in, and with `AccountChanged`
/// when the account changed during the work: the answer must not go to another account.
async fn for_account<T, F>(state: &Arc<StoreState>, ctx: &CoreCtx, f: F) -> Result<T, ExtrasError>
where
    F: FnOnce(&ExtrasStore, &Path) -> Result<T, ExtrasError> + Send + 'static,
    T: Send + 'static,
{
    let owner = features::logged_in_user(ctx).ok_or(ExtrasError::NoAccount)?;
    let store = features::open_for(state, owner.clone(), ctx).await?;
    let dir = themes_dir(&ctx.config().data_dir, &owner);
    let value = features::blocking(move || f(&store, &dir)).await?;
    still_owner(ctx, &owner)?;
    Ok(value)
}

/// The themes of the store, in list order, with the path of each background file that exists.
/// The bundled themes have none.
pub(super) fn listed(store: &ExtrasStore, dir: &Path) -> Result<Vec<StoredTheme>, ExtrasError> {
    let mut themes = store.themes()?;
    for theme in themes.iter_mut().filter(|theme| !theme.bundled) {
        theme.background = background_file(dir, &theme.id);
    }
    Ok(themes)
}

/// Fails with `ThemeNotFound` when the store has no theme `id`.
fn require_theme(store: &ExtrasStore, id: &str) -> Result<(), ExtrasError> {
    if store.has_theme(id)? {
        Ok(())
    } else {
        Err(ExtrasError::ThemeNotFound)
    }
}

/// The checked background of a theme: `None` removes it. A bundled theme is refused, and so is an
/// image that is too big or not in its format.
fn checked_background(
    id: &str,
    image: Option<ThemeImage>,
) -> Result<Option<ThemeImage>, ExtrasError> {
    if is_bundled_theme(id) {
        return Err(ExtrasError::InvalidTheme(
            "a bundled theme cannot take a background",
        ));
    }
    image.map(checked_image).transpose()
}

/// The image if it is at most [`THEME_IMAGE_MAX_BYTES`] bytes and starts with the signature of its
/// format. The image is not decoded.
fn checked_image(image: ThemeImage) -> Result<ThemeImage, ExtrasError> {
    if image.bytes.len() > THEME_IMAGE_MAX_BYTES {
        return Err(ExtrasError::TooLarge);
    }
    if image.bytes.starts_with(signature(image.format)) {
        Ok(image)
    } else {
        Err(ExtrasError::InvalidTheme(
            "the background is not an image in its format",
        ))
    }
}

/// The signature the files of `format` start with.
fn signature(format: ThemeImageFormat) -> &'static [u8] {
    match format {
        ThemeImageFormat::Png => PNG_SIGNATURE,
        ThemeImageFormat::Jpeg => JPEG_SIGNATURE,
    }
}

/// The extension of the background files of `format`.
fn extension(format: ThemeImageFormat) -> &'static str {
    match format {
        ThemeImageFormat::Png => "png",
        ThemeImageFormat::Jpeg => "jpg",
    }
}

/// The extensions of all the background files, in [`FORMATS`] order.
fn extensions() -> [&'static str; 2] {
    FORMATS.map(extension)
}

/// The file stem of theme `id`: the ID with only ASCII letters, digits, `-` and `_` kept, and `:`
/// written as `_`, so that no path separator or dot is ever kept. `None` when nothing is left.
/// This is only safe for the IDs the store generates (hex) and the bundled ones, which never get a
/// file: the mapping is not injective, so `a:b` and `a_b` would share a stem.
fn file_stem(id: &str) -> Option<String> {
    let stem: String = id
        .chars()
        .filter_map(|c| match c {
            ':' => Some('_'),
            c if c.is_ascii_alphanumeric() || c == '-' || c == '_' => Some(c),
            _ => None,
        })
        .collect();
    (!stem.is_empty()).then_some(stem)
}

/// The background file of theme `id` in `dir`, when one exists. Only regular files count: a symlink
/// or a directory with the name is not listed. When both formats exist, the newer file wins.
fn background_file(dir: &Path, id: &str) -> Option<PathBuf> {
    let stem = file_stem(id)?;
    extensions()
        .into_iter()
        .filter_map(|extension| {
            let path = dir.join(format!("{stem}.{extension}"));
            let meta = fs::symlink_metadata(&path).ok()?;
            meta.file_type()
                .is_file()
                .then(|| (meta.modified().ok(), path))
        })
        .max_by_key(|(modified, _)| *modified)
        .map(|(_, path)| path)
}

/// Writes `image` as the background of theme `id` in `dir`, and removes the background of the
/// other format. The bytes go to a temporary file first. The other format is removed, then the
/// temporary file is renamed over the target and the directory is flushed, so a reader never sees
/// half of an image. A failure before the rename leaves no new file. The directory is private to
/// the user, and so is the file. The path is never in an error.
fn write_background(dir: &Path, id: &str, image: &ThemeImage) -> Result<(), ExtrasError> {
    let stem = file_stem(id).ok_or(ExtrasError::ThemeNotFound)?;
    create_private_dir(dir)?;
    let extension = extension(image.format);
    let target = dir.join(format!("{stem}.{extension}"));
    let tmp = dir.join(format!("{stem}.{extension}.tmp"));
    let written = write_synced(&tmp, &image.bytes).and_then(|()| {
        for other in extensions().into_iter().filter(|other| *other != extension) {
            remove_if_exists(&dir.join(format!("{stem}.{other}")))?;
        }
        fs::rename(&tmp, &target)?;
        sync_dir(dir)
    });
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written?;
    Ok(())
}

/// Removes the background files of theme `id` in `dir`, and the temporary files left by a failed
/// write. Nothing is removed when the ID has no file stem.
fn remove_background(dir: &Path, id: &str) -> Result<(), ExtrasError> {
    let Some(stem) = file_stem(id) else {
        return Ok(());
    };
    for extension in extensions() {
        remove_if_exists(&dir.join(format!("{stem}.{extension}")))?;
        remove_if_exists(&dir.join(format!("{stem}.{extension}.tmp")))?;
    }
    Ok(())
}

/// Removes `path`, unless it does not exist.
fn remove_if_exists(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Creates `dir` and its missing parents. On unix the directory is readable and writable by the
/// owner only, even when it existed before with wider rights. A symlink in its place is refused.
#[cfg(unix)]
fn create_private_dir(dir: &Path) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    if !fs::symlink_metadata(dir)?.file_type().is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the theme directory is not a real directory",
        ));
    }
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
}

/// Creates `dir` and its missing parents.
#[cfg(not(unix))]
fn create_private_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)
}

/// Flushes the directory `dir`, so that a rename in it is on disk.
#[cfg(unix)]
fn sync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}

/// Does nothing: directories cannot be flushed on this platform.
#[cfg(not(unix))]
fn sync_dir(_dir: &Path) -> io::Result<()> {
    Ok(())
}

/// Creates a new file at `path` (any old file there is removed first), writes `bytes` and flushes
/// them to disk. Only the owner can read or write it on unix.
fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    remove_if_exists(path)?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file: File = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Fails with `AccountChanged` when the logged-in account is no longer `owner`.
fn still_owner(ctx: &CoreCtx, owner: &str) -> Result<(), ExtrasError> {
    if features::logged_in_user(ctx).as_deref() == Some(owner) {
        Ok(())
    } else {
        Err(ExtrasError::AccountChanged)
    }
}

/// Emits the themes after a change or a read, or the error the UI can show.
fn answer(request: RequestId, result: Result<Vec<StoredTheme>, ExtrasError>, ctx: &CoreCtx) {
    match result {
        Ok(themes) => ctx.emit(Event::Extras(ExtrasEvt::Themes {
            request: Some(request),
            themes,
        })),
        Err(err) => ctx.error(Area::Extras, Some(request), err.kind()),
    }
}

#[cfg(test)]
mod tests;
