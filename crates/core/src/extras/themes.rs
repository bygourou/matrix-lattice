//! The Themes feature (W10): the list of the account's themes, and the theme files fetched from an
//! `https://` URL. The store keeps the theme text as it is: the UI parses it and owns the theme
//! model. The bundled themes are rows like the user's ones, with an empty text, since their content
//! is built into the app. The store refuses to rename, edit or delete them. The handler in `mod.rs`
//! only dispatches here.

use std::sync::Arc;
use std::time::Duration;

use matrix_sdk::ruma::TransactionId;
use url::Url;

use crate::api::extras::{StoredTheme, THEME_MAX_BYTES, THEME_NAME_MAX_CHARS, ThemeText, ThemeUrl};
use crate::api::{Area, Event, ExtrasEvt, RequestId};
use crate::ctx::CoreCtx;

use super::error::ExtrasError;
use super::features::{self, StoreState};
use super::gif::{self, ClientSlot};
use super::store::ExtrasStore;

/// The time one theme download may take.
const FETCH_TIMEOUT: Duration = Duration::from_secs(15);
/// The number of hex characters of a new theme ID.
const ID_CHARS: usize = 16;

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
    let result = for_account(state, ctx, |store| store.themes()).await;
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
            for_account(state, ctx, move |store| {
                add_with_new_id(store, &name, &json)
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
    let result = for_account(state, ctx, move |store| {
        store.set_theme_enabled(&id, enabled)?;
        store.themes()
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
    let result = for_account(state, ctx, move |store| {
        store.move_theme(&id, position)?;
        store.themes()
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
            for_account(state, ctx, move |store| {
                store.rename_theme(&id, &name)?;
                store.themes()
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
            for_account(state, ctx, move |store| {
                store.update_theme_json(&id, &json)?;
                store.themes()
            })
            .await
        }
        Err(err) => Err(err),
    };
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::DeleteTheme`. The store refuses a bundled theme.
pub(super) async fn delete(state: &Arc<StoreState>, request: RequestId, id: String, ctx: &CoreCtx) {
    let _order = state.themes_order.lock().await;
    let result = for_account(state, ctx, move |store| {
        store.delete_theme(&id)?;
        store.themes()
    })
    .await;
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
    store.themes()
}

/// A new theme ID: the first 16 hex characters of a UUIDv4 from the OS CSPRNG (the same source as
/// the store passphrase). The version nibble is fixed, so about 60 bits are random. ruma gives a
/// simple UUID (32 hex characters) today, without a guarantee of its format.
fn new_id() -> String {
    TransactionId::new().as_str()[..ID_CHARS].to_owned()
}

/// Runs `f` on a blocking thread with the store of the logged-in account. Fails with `NoAccount`
/// when nobody is logged in, and with `AccountChanged` when the account changed during the work:
/// the answer must not go to another account.
async fn for_account<T, F>(state: &Arc<StoreState>, ctx: &CoreCtx, f: F) -> Result<T, ExtrasError>
where
    F: FnOnce(&ExtrasStore) -> Result<T, ExtrasError> + Send + 'static,
    T: Send + 'static,
{
    let owner = features::logged_in_user(ctx).ok_or(ExtrasError::NoAccount)?;
    let store = features::open_for(state, owner.clone(), ctx).await?;
    let value = features::blocking(move || f(&store)).await?;
    still_owner(ctx, &owner)?;
    Ok(value)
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
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::path::Path;
    use std::time::Duration;

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use tokio::sync::broadcast;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::api::extras::FeatureId;
    use crate::api::{ErrorKind, ExtrasCmd};
    use crate::ctx::AreaHandler;
    use crate::extras::ExtrasHandler;
    use crate::test_util::{self, await_event};

    /// A context in `dir` with the in-memory fakes of `test_util`.
    fn new_ctx(dir: &Path) -> (CoreCtx, broadcast::Receiver<Event>) {
        let (events, rx) = broadcast::channel(64);
        (CoreCtx::new(test_util::test_config(dir), events), rx)
    }

    /// The answer to `request`: a themes or theme text answer, or an error carrying the request.
    async fn next_answer(rx: &mut broadcast::Receiver<Event>, request: RequestId) -> Option<Event> {
        await_event(rx, Duration::from_secs(5), move |evt| match evt {
            Event::Extras(ExtrasEvt::Themes {
                request: Some(r), ..
            }) => *r == request,
            Event::Extras(ExtrasEvt::ThemeText { request: r, .. }) => *r == request,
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

    /// The themes of the answer, or a panic when the answer is not a themes list.
    fn themes_of(answer: Option<Event>) -> Vec<StoredTheme> {
        let Some(Event::Extras(ExtrasEvt::Themes { themes, .. })) = answer else {
            panic!("no themes answer: {answer:?}");
        };
        themes
    }

    /// The error kind of an answer, or a panic when the answer is not an error.
    fn error_of(answer: Option<Event>) -> ErrorKind {
        let Some(Event::Error { kind, .. }) = answer else {
            panic!("no error answer: {answer:?}");
        };
        kind
    }

    /// Turns `feature` on for the logged-in account.
    async fn enable(
        handler: &ExtrasHandler,
        ctx: &CoreCtx,
        rx: &mut broadcast::Receiver<Event>,
        feature: FeatureId,
    ) {
        let set = RequestId::next();
        handler
            .handle(
                ExtrasCmd::SetFeature {
                    request: set,
                    feature,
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

    /// Adds `name` with `text` and returns the themes of the answer.
    async fn add_theme(
        handler: &ExtrasHandler,
        ctx: &CoreCtx,
        rx: &mut broadcast::Receiver<Event>,
        name: &str,
        text: &str,
    ) -> Vec<StoredTheme> {
        let request = RequestId::next();
        let cmd = ExtrasCmd::AddTheme {
            request,
            name: name.to_owned(),
            json: ThemeText(text.to_owned()),
        };
        themes_of(send(handler, ctx, rx, cmd, request).await)
    }

    /// A handler and a context over a logged-in test account.
    async fn account() -> (
        ExtrasHandler,
        CoreCtx,
        broadcast::Receiver<Event>,
        tempfile::TempDir,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, rx) = new_ctx(dir.path());
        let server = MatrixMockServer::new().await;
        ctx.set_client(Some(server.client_builder().build().await));
        (ExtrasHandler::default(), ctx, rx, dir)
    }

    #[tokio::test]
    async fn get_themes_lists_the_bundled_ones_first() {
        let (handler, ctx, mut rx, _dir) = account().await;

        let request = RequestId::next();
        let themes = themes_of(
            send(
                &handler,
                &ctx,
                &mut rx,
                ExtrasCmd::GetThemes { request },
                request,
            )
            .await,
        );

        let ids: Vec<&str> = themes.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "bundled:oled",
                "bundled:tokyo-night",
                "bundled:vibrant-glass"
            ]
        );
    }

    #[tokio::test]
    async fn add_theme_stores_the_text_after_the_others_with_a_hex_id() {
        let (handler, ctx, mut rx, _dir) = account().await;

        let themes = add_theme(&handler, &ctx, &mut rx, "  Mine  ", "body { }").await;

        let last = themes.last().unwrap();
        assert_eq!(last.name, "Mine");
        assert_eq!(last.json.0, "body { }");
        assert!(!last.enabled);
        assert!(!last.bundled);
        assert_eq!(last.id.len(), ID_CHARS);
        assert!(
            last.id.chars().all(|c| c.is_ascii_hexdigit()),
            "{}",
            last.id
        );
    }

    #[tokio::test]
    async fn add_theme_refuses_a_blank_name_and_stores_nothing() {
        let (handler, ctx, mut rx, _dir) = account().await;

        let request = RequestId::next();
        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::AddTheme {
                request,
                name: "   ".to_owned(),
                json: ThemeText("body {}".to_owned()),
            },
            request,
        )
        .await;

        assert_eq!(
            error_of(answer),
            ErrorKind::Other("invalid theme: the name is empty".into())
        );
        let themes = add_theme(&handler, &ctx, &mut rx, "Next", "x").await;
        assert_eq!(themes.len(), 4);
    }

    #[tokio::test]
    async fn add_theme_refuses_a_name_over_the_limit() {
        let (handler, ctx, mut rx, _dir) = account().await;
        let name = "n".repeat(THEME_NAME_MAX_CHARS + 1);

        let request = RequestId::next();
        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::AddTheme {
                request,
                name,
                json: ThemeText("body {}".to_owned()),
            },
            request,
        )
        .await;

        assert_eq!(
            error_of(answer),
            ErrorKind::Other("invalid theme: the name is too long".into())
        );
    }

    #[tokio::test]
    async fn add_theme_refuses_a_text_over_the_cap() {
        let (handler, ctx, mut rx, _dir) = account().await;
        let json = "a".repeat(THEME_MAX_BYTES + 1);

        let request = RequestId::next();
        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::AddTheme {
                request,
                name: "Big".to_owned(),
                json: ThemeText(json),
            },
            request,
        )
        .await;

        assert_eq!(
            error_of(answer),
            ErrorKind::Other("the content is larger than the limit".into())
        );
        let themes = add_theme(&handler, &ctx, &mut rx, "Next", "x").await;
        assert_eq!(themes.len(), 4);
    }

    #[test]
    fn checked_name_refuses_a_control_character() {
        for raw in ["Two\nlines", "tab\there", "bell\u{7}"] {
            assert!(
                matches!(
                    checked_name(raw),
                    Err(ExtrasError::InvalidTheme(
                        "the name has a control character"
                    ))
                ),
                "{raw:?}"
            );
        }
        assert_eq!(checked_name("  Plain name ").unwrap(), "Plain name");
    }

    #[tokio::test]
    async fn bundled_theme_cannot_be_renamed_edited_or_deleted() {
        let (handler, ctx, mut rx, _dir) = account().await;

        let rename = RequestId::next();
        let renamed = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::RenameTheme {
                request: rename,
                id: "bundled:oled".to_owned(),
                name: "Other".to_owned(),
            },
            rename,
        )
        .await;
        let update = RequestId::next();
        let updated = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::UpdateThemeJson {
                request: update,
                id: "bundled:oled".to_owned(),
                json: ThemeText("body {}".to_owned()),
            },
            update,
        )
        .await;
        let delete = RequestId::next();
        let deleted = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::DeleteTheme {
                request: delete,
                id: "bundled:oled".to_owned(),
            },
            delete,
        )
        .await;

        for answer in [renamed, updated, deleted] {
            assert!(matches!(answer, Some(Event::Error { .. })), "{answer:?}");
        }
        let themes = add_theme(&handler, &ctx, &mut rx, "Next", "x").await;
        assert_eq!(themes[0].name, "OLED");
    }

    #[tokio::test]
    async fn bundled_theme_can_be_enabled_and_moved() {
        let (handler, ctx, mut rx, _dir) = account().await;

        let enable = RequestId::next();
        let enabled = themes_of(
            send(
                &handler,
                &ctx,
                &mut rx,
                ExtrasCmd::SetThemeEnabled {
                    request: enable,
                    id: "bundled:tokyo-night".to_owned(),
                    enabled: true,
                },
                enable,
            )
            .await,
        );
        let moved_request = RequestId::next();
        let moved = themes_of(
            send(
                &handler,
                &ctx,
                &mut rx,
                ExtrasCmd::MoveTheme {
                    request: moved_request,
                    id: "bundled:tokyo-night".to_owned(),
                    position: 0,
                },
                moved_request,
            )
            .await,
        );

        assert!(
            enabled
                .iter()
                .any(|t| t.id == "bundled:tokyo-night" && t.enabled)
        );
        assert_eq!(moved[0].id, "bundled:tokyo-night");
    }

    #[tokio::test]
    async fn move_to_the_same_position_keeps_the_order() {
        let (handler, ctx, mut rx, _dir) = account().await;
        let themes = add_theme(&handler, &ctx, &mut rx, "A", "a").await;
        let a = themes.last().unwrap().id.clone();
        let themes = add_theme(&handler, &ctx, &mut rx, "B", "b").await;
        let before: Vec<String> = themes.iter().map(|t| t.id.clone()).collect();

        let request = RequestId::next();
        let moved = themes_of(
            send(
                &handler,
                &ctx,
                &mut rx,
                ExtrasCmd::MoveTheme {
                    request,
                    id: a,
                    position: 3,
                },
                request,
            )
            .await,
        );

        let after: Vec<String> = moved.iter().map(|t| t.id.clone()).collect();
        assert_eq!(after, before);
    }

    #[tokio::test]
    async fn delete_the_first_and_the_last_user_theme_keeps_the_others() {
        let (handler, ctx, mut rx, _dir) = account().await;
        let first = add_theme(&handler, &ctx, &mut rx, "A", "a")
            .await
            .last()
            .unwrap()
            .id
            .clone();
        add_theme(&handler, &ctx, &mut rx, "B", "b").await;
        let last = add_theme(&handler, &ctx, &mut rx, "C", "c")
            .await
            .last()
            .unwrap()
            .id
            .clone();

        let request = RequestId::next();
        send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::DeleteTheme { request, id: first },
            request,
        )
        .await;
        let request = RequestId::next();
        let themes = themes_of(
            send(
                &handler,
                &ctx,
                &mut rx,
                ExtrasCmd::DeleteTheme { request, id: last },
                request,
            )
            .await,
        );

        let names: Vec<&str> = themes.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["OLED", "Tokyo Night", "Vibrant Glass", "B"]);
    }

    #[tokio::test]
    async fn update_theme_json_replaces_the_text_of_a_user_theme() {
        let (handler, ctx, mut rx, _dir) = account().await;
        let id = add_theme(&handler, &ctx, &mut rx, "A", "old")
            .await
            .last()
            .unwrap()
            .id
            .clone();

        let request = RequestId::next();
        let themes = themes_of(
            send(
                &handler,
                &ctx,
                &mut rx,
                ExtrasCmd::UpdateThemeJson {
                    request,
                    id,
                    json: ThemeText("new".to_owned()),
                },
                request,
            )
            .await,
        );

        assert_eq!(themes.last().unwrap().json.0, "new");
    }

    #[tokio::test]
    async fn unknown_theme_answers_not_found() {
        let (handler, ctx, mut rx, _dir) = account().await;

        let request = RequestId::next();
        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::DeleteTheme {
                request,
                id: "0123456789abcdef".to_owned(),
            },
            request,
        )
        .await;

        assert_eq!(error_of(answer), ErrorKind::NotFound);
    }

    #[tokio::test]
    async fn fetch_is_refused_while_the_feature_is_off_and_sends_nothing() {
        let (handler, ctx, mut rx, _dir) = account().await;

        let request = RequestId::next();
        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::FetchThemeUrl {
                request,
                url: ThemeUrl("https://themes.example.org/oled.json".to_owned()),
            },
            request,
        )
        .await;

        assert_eq!(
            error_of(answer),
            ErrorKind::Other("the feature is off for this account".into())
        );
    }

    #[tokio::test]
    async fn fetch_refuses_an_http_url_when_the_feature_is_on() {
        let (handler, ctx, mut rx, _dir) = account().await;
        enable(&handler, &ctx, &mut rx, FeatureId::Themes).await;

        let request = RequestId::next();
        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::FetchThemeUrl {
                request,
                url: ThemeUrl("http://themes.example.org/oled.json".to_owned()),
            },
            request,
        )
        .await;

        assert_eq!(
            error_of(answer),
            ErrorKind::Other("invalid theme URL: the URL is not https".into())
        );
    }

    #[tokio::test]
    async fn fetch_checked_returns_the_text_when_the_feature_is_on() {
        let (handler, ctx, mut rx, _dir) = account().await;
        enable(&handler, &ctx, &mut rx, FeatureId::Themes).await;
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/oled.json"))
            .respond_with(ResponseTemplate::new(200).set_body_string("body {}"))
            .mount(&server)
            .await;
        let url = Url::parse(&format!("{}/oled.json", server.uri())).unwrap();

        let text = fetch_checked(
            &handler.state,
            url,
            &ctx,
            &fetch_client(None).unwrap(),
            THEME_MAX_BYTES,
        )
        .await
        .unwrap();

        assert_eq!(text, "body {}");
    }

    #[tokio::test]
    async fn fetch_checked_refuses_while_the_feature_is_off() {
        let (handler, ctx, _rx, _dir) = account().await;
        let url = Url::parse("http://127.0.0.1:9/oled.json").unwrap();

        let err = fetch_checked(
            &handler.state,
            url,
            &ctx,
            &fetch_client(None).unwrap(),
            THEME_MAX_BYTES,
        )
        .await
        .unwrap_err();

        assert!(matches!(err, ExtrasError::FeatureOff), "{err:?}");
    }

    #[tokio::test]
    async fn for_account_answers_account_changed_when_the_account_switches() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, _rx) = new_ctx(dir.path());
        ctx.set_client(Some(server.client_builder().build().await));
        let other = server
            .client_builder()
            .logged_in_with_token(
                "token".to_owned(),
                matrix_sdk::ruma::OwnedUserId::try_from("@bob:localhost").unwrap(),
                matrix_sdk::ruma::OwnedDeviceId::from("BOBDEVICE"),
            )
            .build()
            .await;
        let state = Arc::new(StoreState::default());
        // The work switches to another account, then reads: the answer must not go out.
        let during = ctx.clone();
        let result = for_account(&state, &ctx, move |store| {
            during.set_client(Some(other));
            store.themes()
        })
        .await;

        assert!(
            matches!(result, Err(ExtrasError::AccountChanged)),
            "{result:?}"
        );
    }

    #[test]
    fn checked_url_accepts_an_https_url_with_a_host() {
        let url = checked_url("  https://themes.example.org/oled.json  ").unwrap();
        assert_eq!(url.host_str(), Some("themes.example.org"));
    }

    #[test]
    fn checked_url_refuses_http_credentials_and_garbage() {
        for raw in [
            "http://themes.example.org/x.json",
            "https://user:pw@themes.example.org/x.json",
            "not a url",
            "file:///etc/passwd",
        ] {
            let err = checked_url(raw).unwrap_err();
            assert!(matches!(err, ExtrasError::InvalidThemeUrl(_)), "{raw}");
            assert!(!err.to_string().contains("example.org"), "{err}");
        }
    }

    #[test]
    fn checked_text_refuses_a_blank_or_oversized_text() {
        assert!(checked_text(ThemeText("  \n".to_owned())).is_err());
        let big = "a".repeat(THEME_MAX_BYTES + 1);
        assert!(matches!(
            checked_text(ThemeText(big)),
            Err(ExtrasError::TooLarge)
        ));
    }

    #[test]
    fn new_id_is_sixteen_hex_characters_and_changes() {
        let (first, second) = (new_id(), new_id());
        assert_eq!(first.len(), ID_CHARS);
        assert!(first.chars().all(|c| c.is_ascii_hexdigit()), "{first}");
        assert_ne!(first, second);
    }

    /// A server on localhost that answers one GET with a chunked body of `chunks`: no
    /// Content-Length, so the size is only known as the body arrives.
    fn chunked_url(chunks: Vec<Vec<u8>>) -> Url {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let mut request = [0u8; 2048];
            let _ = stream.read(&mut request);
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
            );
            for chunk in chunks {
                let _ = write!(stream, "{:x}\r\n", chunk.len());
                let _ = stream.write_all(&chunk);
                let _ = stream.write_all(b"\r\n");
            }
            let _ = stream.write_all(b"0\r\n\r\n");
        });
        Url::parse(&format!("http://{addr}/oled.json")).unwrap()
    }

    #[tokio::test]
    async fn download_returns_the_text_of_the_file() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/oled.json"))
            .respond_with(ResponseTemplate::new(200).set_body_string("body {}"))
            .mount(&server)
            .await;
        let url = Url::parse(&format!("{}/oled.json", server.uri())).unwrap();

        let text = download(&fetch_client(None).unwrap(), url, THEME_MAX_BYTES)
            .await
            .unwrap();

        assert_eq!(text, "body {}");
    }

    #[tokio::test]
    async fn download_does_not_follow_a_redirect() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/oled.json"))
            .respond_with(
                ResponseTemplate::new(302)
                    .insert_header("location", "https://elsewhere.example.org/x.json"),
            )
            .mount(&server)
            .await;
        let url = Url::parse(&format!("{}/oled.json", server.uri())).unwrap();

        let err = download(&fetch_client(None).unwrap(), url, THEME_MAX_BYTES)
            .await
            .unwrap_err();

        assert!(matches!(err, ExtrasError::Http(302)), "{err:?}");
    }

    #[tokio::test]
    async fn download_refuses_a_file_over_the_cap() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/oled.json"))
            .respond_with(ResponseTemplate::new(200).set_body_string("0123456789"))
            .mount(&server)
            .await;
        let url = Url::parse(&format!("{}/oled.json", server.uri())).unwrap();

        let err = download(&fetch_client(None).unwrap(), url, 4)
            .await
            .unwrap_err();

        assert!(matches!(err, ExtrasError::TooLarge), "{err:?}");
    }

    #[tokio::test]
    async fn download_refuses_a_chunked_body_over_the_cap_without_content_length() {
        let url = chunked_url(vec![b"0123456789".to_vec(), b"0123456789".to_vec()]);

        let err = download(&fetch_client(None).unwrap(), url, 19)
            .await
            .unwrap_err();

        assert!(matches!(err, ExtrasError::TooLarge), "{err:?}");
    }

    #[tokio::test]
    async fn download_accepts_a_chunked_body_within_the_cap() {
        let url = chunked_url(vec![b"0123456789".to_vec(), b"0123456789".to_vec()]);

        let text = download(&fetch_client(None).unwrap(), url, 20)
            .await
            .unwrap();

        assert_eq!(text.len(), 20);
    }

    #[tokio::test]
    async fn download_refuses_a_file_that_is_not_utf8() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/oled.json"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![0xff, 0xfe, 0x00]))
            .mount(&server)
            .await;
        let url = Url::parse(&format!("{}/oled.json", server.uri())).unwrap();

        let err = download(&fetch_client(None).unwrap(), url, THEME_MAX_BYTES)
            .await
            .unwrap_err();

        assert!(matches!(err, ExtrasError::InvalidTheme(_)), "{err:?}");
    }
}
