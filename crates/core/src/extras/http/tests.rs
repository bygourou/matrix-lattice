use super::mock::MockApi;
use super::*;
use crate::test_util::MemorySecrets;

const TIMEOUT: Duration = Duration::from_secs(15);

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
async fn build_client_sends_requests_through_a_valid_proxy() {
    // The host does not resolve, so the GIF can only come through the proxy, a mock server
    // that receives the absolute URL.
    let proxy = wiremock::MockServer::start().await;
    wiremock::Mock::given(wiremock::matchers::path("/preview.gif"))
        .respond_with(wiremock::ResponseTemplate::new(200).set_body_bytes(b"GIF89a".to_vec()))
        .expect(1)
        .mount(&proxy)
        .await;
    let client = super::client(
        reqwest::redirect::Policy::none(),
        TIMEOUT,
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
        let client =
            super::client(reqwest::redirect::Policy::none(), TIMEOUT, None, proxy).unwrap();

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

#[tokio::test]
async fn fetch_reads_the_answer_and_reports_an_error_status_without_the_url() {
    let api = MockApi::for_host("api.example.org").await;
    wiremock::Mock::given(wiremock::matchers::path("/ok"))
        .respond_with(wiremock::ResponseTemplate::new(200).set_body_string("hello"))
        .mount(&api)
        .await;
    let client = reqwest::Client::new();

    let ok = fetch(client.get("https://api.example.org/ok?key=secret"), 10).await;
    assert_eq!(ok.unwrap(), b"hello");

    // No mock is mounted there: wiremock answers 404.
    let missing = fetch(client.get("https://api.example.org/no?key=secret"), 10).await;
    let err = missing.unwrap_err();
    assert!(matches!(err, ExtrasError::Http(404)), "{err:?}");
    assert!(!format!("{err:?}").contains("secret"));
}

#[test]
fn hosts_allow_https_on_the_domains_and_their_subdomains() {
    let hosts = Hosts(&["example.org"]);
    let allows = |raw: &str| hosts.allows(&Url::parse(raw).unwrap());
    assert!(allows("https://example.org/a"));
    assert!(allows("https://api.example.org/a"));
    assert!(!allows("http://example.org/a"));
    assert!(!allows("https://evilexample.org/a"));
    assert!(!allows("https://example.org.evil.test/a"));
}

#[test]
fn a_key_is_stored_trimmed_per_user_and_a_blank_one_deletes_it() {
    let secrets = MemorySecrets::default();
    let key = |text: &str| Some(Secret(text.to_owned()));
    store_key(&secrets, "@a:example.org", "mod-x-key", key(" k ")).unwrap();
    let stored = |user: &str| stored_key(&secrets, user, "mod-x-key").unwrap();
    assert_eq!(stored("@a:example.org").as_deref(), Some("k"));
    assert_eq!(stored("@b:example.org"), None);

    store_key(&secrets, "@a:example.org", "mod-x-key", key("  ")).unwrap();
    assert_eq!(stored("@a:example.org"), None);
}
