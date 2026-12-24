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

/// Turns the GIF picker off for the logged-in account.
async fn disable_picker(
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
                enabled: false,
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
    assert!(answer.is_some(), "the feature was not turned off");
}

/// A GIF of Giphy with the ID `id`.
fn sample(id: &str) -> Gif {
    let image = |name: &str| GifImage {
        url: format!("https://media.giphy.com/{id}/{name}.gif"),
        width: 200,
        height: 100,
        mime: "image/gif".to_owned(),
        size_bytes: None,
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
    let handler = ExtrasHandler::default();
    disable_picker(&handler, &ctx, &mut rx).await;
    let search = RequestId::next();

    // No mock is mounted: a request would fail with a network error, not with FeatureOff.
    let answer = send(
        &handler,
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
    let handler = ExtrasHandler::default();
    disable_picker(&handler, &ctx, &mut rx).await;
    let fetch = RequestId::next();

    let answer = send(
        &handler,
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
    crate::extras::features::warm_account_store(&handler.state, &ctx).await;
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
    crate::extras::features::warm_account_store(&handler.state, &ctx).await;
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
    assert_eq!(query_for(GifProvider::Imgflip, "   ").unwrap(), "");
    assert_eq!(query_for(GifProvider::Imgflip, " drake ").unwrap(), "drake");
    assert!(matches!(
        query_for(GifProvider::Giphy, "   "),
        Err(ExtrasError::EmptyQuery)
    ));
    assert!(matches!(
        query_for(GifProvider::UrGif, "   "),
        Err(ExtrasError::EmptyQuery)
    ));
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
    assert!(allowed("https://api.urgif.com/v1/search"));
    assert!(allowed("https://share.urgif.com/a.gif"));
    assert!(allowed("https://i.imgflip.com/a.jpg"));
    assert!(allowed("https://api.imgflip.com/get_memes"));
    assert!(allowed("https://commons.wikimedia.org/w/api.php"));
    assert!(allowed("https://upload.wikimedia.org/a.gif"));
    assert!(allowed("https://thumb.wikimedia.org/a.jpg"));
    for host in ["urgif.com", "imgflip.com", "wikimedia.org"] {
        assert!(!allowed(&format!("https://{host}.evil.example/a.gif")));
        assert!(!allowed(&format!("https://evil{host}/a.gif")));
    }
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
        .respond_with(
            wiremock::ResponseTemplate::new(200).set_body_bytes(vec![7u8; MAX_GIF_BYTES + 1]),
        )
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
    assert_eq!(file_name("abc", "image/jpeg").unwrap(), "abc.jpg");
    assert_eq!(file_name("abc", "image/png").unwrap(), "abc.png");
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
    for mime in ["image/svg+xml", "video/mp4", "image/gif; charset=x", ""] {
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
    gif.full.mime = "video/mp4".to_owned();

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
    let handler = ExtrasHandler::default();
    disable_picker(&handler, &ctx, &mut rx).await;
    let download = RequestId::next();

    let answer = send(
        &handler,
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
                    "fixed_width": { "url": "https://media.giphy.com/abc/200w.gif", "width": "200", "height": "150", "size": "123456" },
                    "original": { "url": "https://media.giphy.com/abc/giphy.gif", "width": "480", "height": "360", "size": "654321" }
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
                size_bytes: Some(123_456),
            },
            full: GifImage {
                url: "https://media.giphy.com/abc/giphy.gif".to_owned(),
                width: 480,
                height: 360,
                mime: "image/gif".to_owned(),
                size_bytes: Some(654_321),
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
                    "tinygif": { "url": "https://cdn.klipy.com/42/tiny.webp", "dims": [160, 90], "size": 23456 },
                    "gif": { "url": "https://cdn.klipy.com/42/full.gif", "dims": [480, 270], "size": 345678 }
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
                size_bytes: Some(23_456),
            },
            full: GifImage {
                url: "https://cdn.klipy.com/42/full.gif".to_owned(),
                width: 480,
                height: 270,
                mime: "image/gif".to_owned(),
                size_bytes: Some(345_678),
            },
        }]
    );
}

#[test]
fn gif_size_is_read_from_string_or_number_and_ignored_when_missing_or_zero() {
    let body = json!({
        "data": [
            {
                "id": "missing",
                "images": {
                    "fixed_width": { "url": "https://media.giphy.com/m/200w.gif", "width": "200", "height": "150" },
                    "original": { "url": "https://media.giphy.com/m/giphy.gif", "width": "480", "height": "360", "size": "0" }
                }
            }
        ]
    });
    let gifs = parse_giphy(&body).unwrap();
    assert_eq!(gifs[0].preview.size_bytes, None);
    assert_eq!(gifs[0].full.size_bytes, None);

    let number = json!({
        "results": [
            {
                "id": "n",
                "media_formats": {
                    "tinygif": { "url": "https://cdn.klipy.com/n/tiny.webp", "dims": [160, 90], "size": 1000 },
                    "gif": { "url": "https://cdn.klipy.com/n/full.gif", "dims": [480, 270], "size": 2000 }
                }
            }
        ]
    });
    let gifs = parse_klipy(&number).unwrap();
    assert_eq!(gifs[0].preview.size_bytes, Some(1000));
    assert_eq!(gifs[0].full.size_bytes, Some(2000));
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
    assert!(image("http://media.giphy.com/a.gif", 1, 1, None).is_none());
    assert!(image("https://media.giphy.com/a.mp4", 1, 1, None).is_none());
    assert!(image("https://evil.example/a.gif", 1, 1, None).is_none());
    assert!(image("https://giphy.com.evil.example/a.gif", 1, 1, None).is_none());
    assert!(image("https://media.giphy.com/a.gif?x=1.mp4", 1, 1, None).is_some());
    assert_eq!(
        image("https://i.giphy.com/a.webp", 2, 3, None).map(|image| image.mime),
        Some("image/webp".to_owned())
    );
    assert_eq!(
        image("https://i.imgflip.com/a.jpg", 2, 3, None).map(|image| image.mime),
        Some("image/jpeg".to_owned())
    );
    assert_eq!(
        image("https://i.imgflip.com/a.PNG?x=1", 2, 3, None).map(|image| image.mime),
        Some("image/png".to_owned())
    );
}

#[test]
fn urgif_answer_keeps_usable_items_and_skips_nsfw_and_foreign_hosts() {
    let body = json!({
        "data": [
            {
                "id": "ScOt3K5S",
                "url": "https://share.urgif.com/ScOt3K5S.gif",
                "page": "https://urgif.com/gif/ScOt3K5S",
                "tags": ["cat", "typing"],
                "width": 498,
                "height": 381,
                "preview": "data:image/png;base64,iVBORw0KGgo=",
                "is_nsfw": false,
                "is_ai": false
            },
            {
                "id": "adult",
                "url": "https://share.urgif.com/adult.gif",
                "tags": ["nsfw"],
                "width": 100,
                "height": 100,
                "is_nsfw": true
            },
            {
                "id": "foreign",
                "url": "https://evil.example/foreign.gif",
                "width": 100,
                "height": 100,
                "is_nsfw": false
            },
            {
                "id": "no-url",
                "width": 100,
                "height": 100,
                "is_nsfw": false
            }
        ]
    });

    let gifs = parse_urgif(&body).unwrap();

    assert_eq!(
        gifs,
        vec![Gif {
            provider: GifProvider::UrGif,
            id: "ScOt3K5S".to_owned(),
            title: "cat, typing".to_owned(),
            preview: GifImage {
                url: "https://share.urgif.com/ScOt3K5S.gif".to_owned(),
                width: 498,
                height: 381,
                mime: "image/gif".to_owned(),
                size_bytes: None,
            },
            full: GifImage {
                url: "https://share.urgif.com/ScOt3K5S.gif".to_owned(),
                width: 498,
                height: 381,
                mime: "image/gif".to_owned(),
                size_bytes: None,
            },
        }]
    );
}

#[test]
fn imgflip_answer_keeps_static_memes_with_their_mimetypes() {
    let body = json!({
        "success": true,
        "data": {
            "memes": [
                {
                    "id": "181913649",
                    "name": "Drake Hotline Bling",
                    "url": "https://i.imgflip.com/30b1gx.jpg",
                    "width": 1200,
                    "height": 1200,
                    "box_count": 2,
                    "captions": 1596250
                },
                {
                    "id": "252600902",
                    "name": "Always Has Been",
                    "url": "https://i.imgflip.com/46e43q.png",
                    "width": 960,
                    "height": 540,
                    "box_count": 2,
                    "captions": 257250
                },
                {
                    "id": "foreign",
                    "name": "Foreign",
                    "url": "https://evil.example/foreign.jpg",
                    "width": 100,
                    "height": 100
                },
                {
                    "name": "No id",
                    "url": "https://i.imgflip.com/no-id.jpg",
                    "width": 100,
                    "height": 100
                }
            ]
        }
    });

    let gifs = parse_imgflip(&body).unwrap();

    assert_eq!(
        gifs,
        vec![
            Gif {
                provider: GifProvider::Imgflip,
                id: "181913649".to_owned(),
                title: "Drake Hotline Bling".to_owned(),
                preview: GifImage {
                    url: "https://i.imgflip.com/30b1gx.jpg".to_owned(),
                    width: 1200,
                    height: 1200,
                    mime: "image/jpeg".to_owned(),
                    size_bytes: None,
                },
                full: GifImage {
                    url: "https://i.imgflip.com/30b1gx.jpg".to_owned(),
                    width: 1200,
                    height: 1200,
                    mime: "image/jpeg".to_owned(),
                    size_bytes: None,
                },
            },
            Gif {
                provider: GifProvider::Imgflip,
                id: "252600902".to_owned(),
                title: "Always Has Been".to_owned(),
                preview: GifImage {
                    url: "https://i.imgflip.com/46e43q.png".to_owned(),
                    width: 960,
                    height: 540,
                    mime: "image/png".to_owned(),
                    size_bytes: None,
                },
                full: GifImage {
                    url: "https://i.imgflip.com/46e43q.png".to_owned(),
                    width: 960,
                    height: 540,
                    mime: "image/png".to_owned(),
                    size_bytes: None,
                },
            },
        ]
    );
}

#[test]
fn imgflip_refusal_and_missing_memes_are_provider_errors() {
    let refused = json!({ "success": false, "error_message": "Invalid request" });
    assert!(matches!(
        parse_imgflip(&refused),
        Err(ExtrasError::Provider(message)) if message == "Invalid request"
    ));
    let empty = json!({ "success": true, "data": {} });
    assert!(matches!(
        parse_imgflip(&empty),
        Err(ExtrasError::Provider(_))
    ));
}

#[test]
fn imgflip_filter_ignores_case_and_diacritics() {
    let meme = |id: &str, name: &str| Gif {
        provider: GifProvider::Imgflip,
        id: id.to_owned(),
        title: name.to_owned(),
        preview: GifImage {
            url: format!("https://i.imgflip.com/{id}.jpg"),
            width: 100,
            height: 100,
            mime: "image/jpeg".to_owned(),
            size_bytes: None,
        },
        full: GifImage {
            url: format!("https://i.imgflip.com/{id}.jpg"),
            width: 100,
            height: 100,
            mime: "image/jpeg".to_owned(),
            size_bytes: None,
        },
    };
    let memes = vec![
        meme("1", "Drake Hotline Bling"),
        meme("2", "Café Cat"),
        meme("3", "Naïve Dog"),
        meme("4", "Cafe\u{301} Latte"),
    ];
    let ids = |query: &str| -> Vec<String> {
        filter_imgflip(memes.clone(), query)
            .into_iter()
            .map(|meme| meme.id)
            .collect()
    };

    assert_eq!(ids("drake"), ["1"]);
    assert_eq!(ids("DRAKE"), ["1"]);
    assert_eq!(ids("cafe"), ["2", "4"]);
    assert_eq!(ids("naive"), ["3"]);
    assert_eq!(ids("cat"), ["2"]);
    assert!(ids("zzz").is_empty());
    assert_eq!(ids(""), ["1", "2", "3", "4"]);
}

#[test]
fn wikimedia_answer_parses_pages_in_rank_order_with_thumbnails() {
    let body = json!({
        "batchcomplete": true,
        "query": {
            "pages": {
                "20": {
                    "pageid": 20,
                    "ns": 6,
                    "title": "File:Second.gif",
                    "index": 2,
                    "imageinfo": [{
                        "size": 4096,
                        "width": 320,
                        "height": 180,
                        "mime": "image/gif",
                        "url": "https://upload.wikimedia.org/wikipedia/commons/2/Second.gif",
                        "thumburl": "https://upload.wikimedia.org/wikipedia/commons/thumb/2/Second.gif/320px-Second.gif",
                        "thumbwidth": 320,
                        "thumbheight": 180
                    }]
                },
                "10": {
                    "pageid": 10,
                    "ns": 6,
                    "title": "File:First.jpg",
                    "index": 1,
                    "imageinfo": [{
                        "size": 123456,
                        "width": 1200,
                        "height": 800,
                        "mime": "image/jpeg",
                        "url": "https://upload.wikimedia.org/wikipedia/commons/1/First.jpg",
                        "thumburl": "https://thumb.wikimedia.org/wikipedia/commons/thumb/1/First.jpg/320px-First.jpg?x=1",
                        "thumbwidth": 320,
                        "thumbheight": 213
                    }]
                },
                "30": {
                    "pageid": 30,
                    "ns": 6,
                    "title": "File:No info.gif",
                    "index": 3
                }
            }
        }
    });

    let gifs = parse_wikimedia(&body).unwrap();

    assert_eq!(
        gifs,
        vec![
            Gif {
                provider: GifProvider::Wikimedia,
                id: "10".to_owned(),
                title: "First.jpg".to_owned(),
                preview: GifImage {
                    url: "https://thumb.wikimedia.org/wikipedia/commons/thumb/1/First.jpg/320px-First.jpg?x=1".to_owned(),
                    width: 320,
                    height: 213,
                    mime: "image/jpeg".to_owned(),
                    size_bytes: None,
                },
                full: GifImage {
                    url: "https://upload.wikimedia.org/wikipedia/commons/1/First.jpg".to_owned(),
                    width: 1200,
                    height: 800,
                    mime: "image/jpeg".to_owned(),
                    size_bytes: Some(123_456),
                },
            },
            Gif {
                provider: GifProvider::Wikimedia,
                id: "20".to_owned(),
                title: "Second.gif".to_owned(),
                preview: GifImage {
                    url: "https://upload.wikimedia.org/wikipedia/commons/thumb/2/Second.gif/320px-Second.gif".to_owned(),
                    width: 320,
                    height: 180,
                    mime: "image/gif".to_owned(),
                    size_bytes: None,
                },
                full: GifImage {
                    url: "https://upload.wikimedia.org/wikipedia/commons/2/Second.gif".to_owned(),
                    width: 320,
                    height: 180,
                    mime: "image/gif".to_owned(),
                    size_bytes: Some(4096),
                },
            },
        ]
    );
}

#[test]
fn wikimedia_search_without_pages_is_empty() {
    let body = json!({ "batchcomplete": true });
    assert_eq!(parse_wikimedia(&body).unwrap(), Vec::new());
}

#[test]
fn wikimedia_busy_error_is_a_clear_provider_busy_error() {
    let body = json!({
        "error": {
            "code": "cirrussearch-too-busy-error",
            "info": "Search is currently too busy. Please try again later."
        }
    });

    let err = parse_wikimedia(&body).unwrap_err();

    assert!(matches!(err, ExtrasError::ProviderBusy), "{err:?}");
    assert_eq!(
        err.kind(),
        ErrorKind::Other("the provider is busy, try again".to_owned())
    );
}

#[test]
fn wikimedia_other_error_is_a_provider_error() {
    let body = json!({
        "error": { "code": "badtitle", "info": "Bad title" }
    });

    assert!(
        matches!(parse_wikimedia(&body), Err(ExtrasError::Provider(message)) if message.contains("Bad title"))
    );
}

#[test]
fn search_urls_for_the_keyless_providers_carry_the_query() {
    let urgif = search_url(GifProvider::UrGif, "", "cat dog").unwrap();
    assert_eq!(urgif.host_str(), Some("api.urgif.com"));
    let pairs: Vec<(String, String)> = urgif.query_pairs().into_owned().collect();
    assert!(pairs.contains(&("q".to_owned(), "cat dog".to_owned())));
    assert!(pairs.contains(&("limit".to_owned(), SEARCH_LIMIT.to_string())));

    let imgflip = search_url(GifProvider::Imgflip, "", "cat").unwrap();
    assert_eq!(imgflip.host_str(), Some("api.imgflip.com"));
    assert_eq!(imgflip.path(), "/get_memes");

    let wikimedia = search_url(GifProvider::Wikimedia, "", "cat & dog").unwrap();
    assert_eq!(wikimedia.host_str(), Some("commons.wikimedia.org"));
    let pairs: Vec<(String, String)> = wikimedia.query_pairs().into_owned().collect();
    assert!(pairs.contains(&(
        "gsrsearch".to_owned(),
        "cat & dog filemime:image.gif".to_owned()
    )));
    assert!(pairs.contains(&("gsrnamespace".to_owned(), "6".to_owned())));
    assert!(pairs.contains(&("prop".to_owned(), "imageinfo".to_owned())));
    assert!(pairs.contains(&("iiprop".to_owned(), "url|size|mime".to_owned())));
    assert!(pairs.contains(&("iiurlwidth".to_owned(), "320".to_owned())));
    assert!(pairs.contains(&("gsrlimit".to_owned(), SEARCH_LIMIT.to_string())));
}

#[test]
fn static_image_favourites_are_valid() {
    let mut meme = sample("meme");
    meme.provider = GifProvider::Imgflip;
    meme.preview = GifImage {
        url: "https://i.imgflip.com/meme.jpg".to_owned(),
        width: 1200,
        height: 800,
        mime: "image/jpeg".to_owned(),
        size_bytes: None,
    };
    meme.full = meme.preview.clone();
    assert!(valid_gif(&meme).is_ok());

    meme.full.mime = "image/png".to_owned();
    meme.full.url = "https://upload.wikimedia.org/a.png".to_owned();
    assert!(valid_gif(&meme).is_ok());
}
