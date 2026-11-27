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
    let result = for_account(&state, &ctx, move |store, dir| {
        during.set_client(Some(other));
        listed(store, dir)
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

/// A PNG image: its signature, then `body`.
fn png(body: &[u8]) -> ThemeImage {
    let mut bytes = PNG_SIGNATURE.to_vec();
    bytes.extend_from_slice(body);
    ThemeImage {
        bytes: Arc::new(bytes),
        format: ThemeImageFormat::Png,
    }
}

/// A JPEG image: its signature, then `body`.
fn jpeg(body: &[u8]) -> ThemeImage {
    let mut bytes = JPEG_SIGNATURE.to_vec();
    bytes.extend_from_slice(body);
    ThemeImage {
        bytes: Arc::new(bytes),
        format: ThemeImageFormat::Jpeg,
    }
}

/// The directory of the background files of the logged-in account.
fn background_dir(ctx: &CoreCtx) -> PathBuf {
    let owner = features::logged_in_user(ctx).unwrap();
    themes_dir(&ctx.config().data_dir, &owner)
}

/// Adds a user theme and returns its ID.
async fn add_one(
    handler: &ExtrasHandler,
    ctx: &CoreCtx,
    rx: &mut broadcast::Receiver<Event>,
) -> String {
    add_theme(handler, ctx, rx, "A", "a")
        .await
        .last()
        .unwrap()
        .id
        .clone()
}

/// Sets (or removes, with `None`) the background of theme `id`, and returns the answer.
async fn set_image(
    handler: &ExtrasHandler,
    ctx: &CoreCtx,
    rx: &mut broadcast::Receiver<Event>,
    id: &str,
    image: Option<ThemeImage>,
) -> Option<Event> {
    let request = RequestId::next();
    let cmd = ExtrasCmd::SetThemeBackground {
        request,
        id: id.to_owned(),
        image,
    };
    send(handler, ctx, rx, cmd, request).await
}

/// The background path of theme `id` in `themes`.
fn background_of(themes: &[StoredTheme], id: &str) -> Option<PathBuf> {
    themes
        .iter()
        .find(|theme| theme.id == id)
        .and_then(|theme| theme.background.clone())
}

#[tokio::test]
async fn set_background_writes_the_file_and_lists_its_path() {
    let (handler, ctx, mut rx, _dir) = account().await;
    let id = add_one(&handler, &ctx, &mut rx).await;
    let image = png(b"picture");
    let expected = image.bytes.as_slice().to_vec();

    let themes = themes_of(set_image(&handler, &ctx, &mut rx, &id, Some(image)).await);

    let path = background_dir(&ctx).join(format!("{id}.png"));
    assert_eq!(background_of(&themes, &id), Some(path.clone()));
    assert_eq!(fs::read(&path).unwrap(), expected);
}

#[tokio::test]
async fn set_background_with_the_other_format_removes_the_first_file() {
    let (handler, ctx, mut rx, _dir) = account().await;
    let id = add_one(&handler, &ctx, &mut rx).await;
    set_image(&handler, &ctx, &mut rx, &id, Some(png(b"one"))).await;
    let jpeg_image = jpeg(b"two");
    let expected = jpeg_image.bytes.as_slice().to_vec();

    let themes = themes_of(set_image(&handler, &ctx, &mut rx, &id, Some(jpeg_image)).await);

    let dir = background_dir(&ctx);
    assert!(!dir.join(format!("{id}.png")).exists());
    assert_eq!(fs::read(dir.join(format!("{id}.jpg"))).unwrap(), expected);
    assert_eq!(
        background_of(&themes, &id),
        Some(dir.join(format!("{id}.jpg")))
    );
}

#[tokio::test]
async fn set_background_none_removes_the_file_and_is_fine_without_one() {
    let (handler, ctx, mut rx, _dir) = account().await;
    let id = add_one(&handler, &ctx, &mut rx).await;

    let none_first = themes_of(set_image(&handler, &ctx, &mut rx, &id, None).await);
    assert_eq!(background_of(&none_first, &id), None);

    set_image(&handler, &ctx, &mut rx, &id, Some(png(b"one"))).await;
    let themes = themes_of(set_image(&handler, &ctx, &mut rx, &id, None).await);

    assert_eq!(background_of(&themes, &id), None);
    assert!(!background_dir(&ctx).join(format!("{id}.png")).exists());
}

#[tokio::test]
async fn delete_theme_removes_its_background_file() {
    let (handler, ctx, mut rx, _dir) = account().await;
    let id = add_one(&handler, &ctx, &mut rx).await;
    set_image(&handler, &ctx, &mut rx, &id, Some(png(b"one"))).await;
    let path = background_dir(&ctx).join(format!("{id}.png"));
    assert!(path.is_file());

    let request = RequestId::next();
    let themes = themes_of(
        send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::DeleteTheme {
                request,
                id: id.clone(),
            },
            request,
        )
        .await,
    );

    assert!(!path.exists());
    assert_eq!(background_of(&themes, &id), None);
}

#[tokio::test]
async fn bundled_theme_refuses_a_background_and_writes_nothing() {
    let (handler, ctx, mut rx, _dir) = account().await;
    add_one(&handler, &ctx, &mut rx).await;

    let set = set_image(&handler, &ctx, &mut rx, "bundled:oled", Some(png(b"one"))).await;
    let removed = set_image(&handler, &ctx, &mut rx, "bundled:oled", None).await;

    for answer in [set, removed] {
        assert_eq!(
            error_of(answer),
            ErrorKind::Other("invalid theme: a bundled theme cannot take a background".into())
        );
    }
    assert!(!background_dir(&ctx).exists());
}

#[tokio::test]
async fn unknown_theme_refuses_a_background_and_writes_nothing() {
    let (handler, ctx, mut rx, _dir) = account().await;

    let answer = set_image(
        &handler,
        &ctx,
        &mut rx,
        "0123456789abcdef",
        Some(png(b"one")),
    )
    .await;

    assert_eq!(error_of(answer), ErrorKind::NotFound);
    assert!(!background_dir(&ctx).exists());
}

#[tokio::test]
async fn background_refuses_bytes_that_are_not_the_format() {
    let (handler, ctx, mut rx, _dir) = account().await;
    let id = add_one(&handler, &ctx, &mut rx).await;
    let wrong = [
        ThemeImage {
            bytes: Arc::new(JPEG_SIGNATURE.to_vec()),
            format: ThemeImageFormat::Png,
        },
        ThemeImage {
            bytes: Arc::new(PNG_SIGNATURE.to_vec()),
            format: ThemeImageFormat::Jpeg,
        },
        ThemeImage {
            bytes: Arc::new(b"GIF89a".to_vec()),
            format: ThemeImageFormat::Png,
        },
        ThemeImage {
            bytes: Arc::new(Vec::new()),
            format: ThemeImageFormat::Jpeg,
        },
    ];

    for image in wrong {
        let answer = set_image(&handler, &ctx, &mut rx, &id, Some(image)).await;
        assert_eq!(
            error_of(answer),
            ErrorKind::Other("invalid theme: the background is not an image in its format".into())
        );
    }
    assert!(!background_dir(&ctx).exists());
}

#[tokio::test]
async fn background_refuses_a_file_over_the_cap() {
    let (handler, ctx, mut rx, _dir) = account().await;
    let id = add_one(&handler, &ctx, &mut rx).await;
    let too_big = png(&vec![0u8; THEME_IMAGE_MAX_BYTES]);

    let answer = set_image(&handler, &ctx, &mut rx, &id, Some(too_big)).await;

    assert_eq!(
        error_of(answer),
        ErrorKind::Other("the content is larger than the limit".into())
    );
    assert!(!background_dir(&ctx).exists());
}

#[tokio::test]
async fn background_accepts_a_file_of_exactly_the_cap() {
    let (handler, ctx, mut rx, _dir) = account().await;
    let id = add_one(&handler, &ctx, &mut rx).await;
    let at_cap = png(&vec![0u8; THEME_IMAGE_MAX_BYTES - PNG_SIGNATURE.len()]);

    let themes = themes_of(set_image(&handler, &ctx, &mut rx, &id, Some(at_cap)).await);

    assert!(background_of(&themes, &id).is_some());
}

#[tokio::test]
async fn background_is_written_in_the_owner_directory_when_the_account_changes() {
    let (handler, ctx, mut rx, _dir) = account().await;
    let id = add_one(&handler, &ctx, &mut rx).await;
    let server = MatrixMockServer::new().await;
    let other = server
        .client_builder()
        .logged_in_with_token(
            "token".to_owned(),
            matrix_sdk::ruma::OwnedUserId::try_from("@bob:localhost").unwrap(),
            matrix_sdk::ruma::OwnedDeviceId::from("BOBDEVICE"),
        )
        .build()
        .await;
    let owner_dir = background_dir(&ctx);
    let bob_dir = themes_dir(&ctx.config().data_dir, "@bob:localhost");
    let (during, image_id, state) = (ctx.clone(), id.clone(), Arc::clone(&handler.state));
    // The work switches to another account after the write: the answer must not go out.
    let result = for_account(&state, &ctx, move |store, dir| {
        require_theme(store, &image_id)?;
        write_background(dir, &image_id, &png(b"one"))?;
        during.set_client(Some(other));
        listed(store, dir)
    })
    .await;

    assert!(
        matches!(result, Err(ExtrasError::AccountChanged)),
        "{result:?}"
    );
    assert!(owner_dir.join(format!("{id}.png")).is_file());
    assert!(!bob_dir.exists());
}

#[cfg(unix)]
#[tokio::test]
async fn background_directory_and_file_are_private_to_the_owner() {
    use std::os::unix::fs::PermissionsExt;
    let (handler, ctx, mut rx, _dir) = account().await;
    let id = add_one(&handler, &ctx, &mut rx).await;
    set_image(&handler, &ctx, &mut rx, &id, Some(png(b"one"))).await;

    let dir = background_dir(&ctx);
    let dir_mode = fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
    let file_mode = fs::metadata(dir.join(format!("{id}.png")))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;

    assert_eq!(dir_mode, 0o700);
    assert_eq!(file_mode, 0o600);
}

#[test]
fn file_stem_keeps_only_safe_characters() {
    assert_eq!(file_stem("user:abc-1_2").as_deref(), Some("user_abc-1_2"));
    assert_eq!(file_stem("../../etc/passwd").as_deref(), Some("etcpasswd"));
    assert_eq!(file_stem("a\\b c").as_deref(), Some("abc"));
    assert_eq!(file_stem(".."), None);
    assert_eq!(file_stem(""), None);
}

#[test]
fn write_background_never_writes_outside_the_directory() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("themes");

    write_background(&dir, "../../x", &png(b"one")).unwrap();

    assert!(dir.join("x.png").is_file());
    assert!(!root.path().join("x.png").exists());
}

#[tokio::test]
async fn set_background_with_the_same_format_replaces_the_file() {
    let (handler, ctx, mut rx, _dir) = account().await;
    let id = add_one(&handler, &ctx, &mut rx).await;
    set_image(&handler, &ctx, &mut rx, &id, Some(png(b"one"))).await;
    let second = png(b"two");
    let expected = second.bytes.as_slice().to_vec();

    let themes = themes_of(set_image(&handler, &ctx, &mut rx, &id, Some(second)).await);

    let dir = background_dir(&ctx);
    let path = dir.join(format!("{id}.png"));
    assert_eq!(background_of(&themes, &id), Some(path.clone()));
    assert_eq!(fs::read(&path).unwrap(), expected);
    assert!(!dir.join(format!("{id}.png.tmp")).exists());
}

#[tokio::test]
async fn delete_theme_keeps_the_row_when_its_background_cannot_be_removed() {
    let (handler, ctx, mut rx, _dir) = account().await;
    let id = add_one(&handler, &ctx, &mut rx).await;
    set_image(&handler, &ctx, &mut rx, &id, Some(png(b"one"))).await;
    // A directory where the file is: it cannot be removed as a file.
    let dir = background_dir(&ctx);
    fs::remove_file(dir.join(format!("{id}.png"))).unwrap();
    fs::create_dir(dir.join(format!("{id}.png"))).unwrap();

    let request = RequestId::next();
    let answer = send(
        &handler,
        &ctx,
        &mut rx,
        ExtrasCmd::DeleteTheme {
            request,
            id: id.clone(),
        },
        request,
    )
    .await;
    error_of(answer);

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
    assert!(themes.iter().any(|theme| theme.id == id));
}

#[test]
fn write_background_failure_removing_the_other_format_leaves_no_new_file() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("themes");
    fs::create_dir_all(&dir).unwrap();
    // A directory named like the PNG file: it cannot be removed, so the write must fail.
    fs::create_dir(dir.join("x.png")).unwrap();

    let result = write_background(&dir, "x", &jpeg(b"two"));

    assert!(result.is_err(), "{result:?}");
    assert!(!dir.join("x.jpg").exists());
    assert!(!dir.join("x.jpg.tmp").exists());
}

#[test]
fn background_file_ignores_a_directory_with_the_name() {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("x.png")).unwrap();

    assert_eq!(background_file(root.path(), "x"), None);
}

#[test]
fn background_file_prefers_the_newer_format_when_both_exist() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    fs::write(dir.join("x.png"), PNG_SIGNATURE).unwrap();
    fs::write(dir.join("x.jpg"), JPEG_SIGNATURE).unwrap();
    let set_time = |name: &str, time: std::time::SystemTime| {
        let file = OpenOptions::new().write(true).open(dir.join(name)).unwrap();
        file.set_modified(time).unwrap();
    };
    let old = std::time::UNIX_EPOCH + Duration::from_secs(1_000);

    set_time("x.png", std::time::SystemTime::now());
    set_time("x.jpg", old);
    assert_eq!(background_file(dir, "x"), Some(dir.join("x.png")));

    set_time("x.png", old);
    set_time("x.jpg", std::time::SystemTime::now());
    assert_eq!(background_file(dir, "x"), Some(dir.join("x.jpg")));
}

#[cfg(unix)]
#[test]
fn background_file_ignores_a_symlink_to_a_file() {
    use std::os::unix::fs::symlink;
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    fs::write(dir.join("real.bin"), PNG_SIGNATURE).unwrap();
    symlink(dir.join("real.bin"), dir.join("x.png")).unwrap();

    assert_eq!(background_file(dir, "x"), None);
}

#[cfg(unix)]
#[test]
fn create_private_dir_tightens_an_existing_directory() {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("themes");
    fs::create_dir(&dir).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();

    create_private_dir(&dir).unwrap();

    let mode = fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o700);
}

#[cfg(unix)]
#[test]
fn create_private_dir_refuses_a_symlink_and_leaves_its_target_alone() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let root = tempfile::tempdir().unwrap();
    let real = root.path().join("real");
    fs::create_dir(&real).unwrap();
    fs::set_permissions(&real, fs::Permissions::from_mode(0o755)).unwrap();
    let link = root.path().join("themes");
    symlink(&real, &link).unwrap();

    assert!(create_private_dir(&link).is_err());

    let mode = fs::metadata(&real).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o755);
}

#[cfg(unix)]
#[tokio::test]
async fn set_background_refuses_a_symlinked_directory_and_writes_nothing() {
    use std::os::unix::fs::symlink;
    let (handler, ctx, mut rx, _dir) = account().await;
    let id = add_one(&handler, &ctx, &mut rx).await;
    let real = tempfile::tempdir().unwrap();
    symlink(real.path(), background_dir(&ctx)).unwrap();

    let answer = set_image(&handler, &ctx, &mut rx, &id, Some(png(b"one"))).await;

    error_of(answer);
    assert!(fs::read_dir(real.path()).unwrap().next().is_none());
}
